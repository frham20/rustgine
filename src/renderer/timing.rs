//! The zones of the GPU: timestamps around what a frame records, read back once the
//! frame's fence has passed, which is some frames later unless someone waits for it.
//!
//! A frame's list has named zones, which may hold one another, and for each view a run
//! of **sections** that cover it end to end: `start` opens the first, `split` closes one
//! and opens the next, and `stop` closes the last. While the profiler records, the
//! sections also count the work of the pipeline.

use super::layout::BUFFER_COUNT;
use crate::{
    gpu::{buffer, draws, label},
    profiler::{self, memory::Category, Span, Work},
};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    mem::size_of,
    ptr,
    rc::Rc,
};
use windows::{
    core::Result,
    Win32::{
        Graphics::Direct3D12::*,
        System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
    },
};

/// The zones of a frame, at most. What comes after is not measured.
const ZONES: u32 = 192;
const STAMP_BYTES: usize = ZONES as usize * 2 * size_of::<u64>();
const COUNT_BYTES: usize = ZONES as usize * size_of::<D3D12_QUERY_DATA_PIPELINE_STATISTICS>();

/// The sections of a view, in the order in which they are recorded.
#[derive(Clone, Copy)]
pub(super) enum Section {
    Forest,
    Terrain,
    GrassGeneration,
    Shadows,
    Objects,
    Grass,
    Ground,
    Clouds,
    Lighting,
    Picture,
}

impl Section {
    const ALL: [Self; 10] = [
        Self::Forest,
        Self::Terrain,
        Self::GrassGeneration,
        Self::Shadows,
        Self::Objects,
        Self::Grass,
        Self::Ground,
        Self::Clouds,
        Self::Lighting,
        Self::Picture,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Forest => "Forest culling",
            Self::Terrain => "Terrain preparation",
            Self::GrassGeneration => "Grass generation",
            Self::Shadows => "Shadows and sky",
            Self::Objects => "Models and trees",
            Self::Grass => "Grass",
            Self::Ground => "Ground",
            Self::Clouds => "Clouds and water surface",
            Self::Lighting => "Lighting",
            Self::Picture => "Picture",
        }
    }
}

/// The time of each section of the view that the zone `view` holds, in the order of
/// `Section`; zeros if the frame has no such view.
pub(super) fn section_milliseconds(spans: &[Span], view: &str) -> [f64; 10] {
    let Some(view) = spans.iter().find(|span| span.name == view) else {
        return [0.0; 10];
    };
    let held = |span: &&Span| span.start >= view.start && span.end <= view.end;
    Section::ALL.map(|section| {
        let named = spans.iter().filter(|span| span.name == section.name());
        named.filter(held).map(Span::ms).sum()
    })
}

#[derive(Clone, Copy)]
struct Pending {
    name: &'static str,
    /// The index of its two timestamps, halved.
    zone: u32,
    counts: Option<u32>,
    draws: u32,
}

#[derive(Default)]
struct Record {
    /// The frame of the profiler that the list belongs to.
    frame: u64,
    open: bool,
    /// The sections count the work of the pipeline. Only the profiler reads the counts,
    /// whose queries take GPU time that a measurement is better without.
    counting: bool,
    zones: Vec<Pending>,
    /// The next pair of timestamps.
    next: u32,
    /// The section that is open, and the next of the queries of the counts.
    /// Its pair of timestamps, and the draws that had been recorded when it opened.
    section: Option<(u32, u32)>,
    counts: u32,
    /// The list has been resolved: what it measured can be read.
    ready: bool,
}

struct Slot {
    stamps: ID3D12QueryHeap,
    counts: ID3D12QueryHeap,
    readback: ID3D12Resource,
    record: RefCell<Record>,
}

impl Slot {
    /// Writes the first or the second timestamp of a pair.
    unsafe fn stamp(&self, list: &ID3D12GraphicsCommandList, pair: u32, end: bool) {
        list.EndQuery(
            &self.stamps,
            D3D12_QUERY_TYPE_TIMESTAMP,
            pair * 2 + u32::from(end),
        );
    }

    /// Takes a pair of timestamps and writes its first one.
    unsafe fn begin(&self, list: &ID3D12GraphicsCommandList) -> Option<u32> {
        let mut record = self.record.borrow_mut();
        if !record.open || record.next == ZONES {
            return None;
        }
        let pair = record.next;
        record.next += 1;
        self.stamp(list, pair, false);
        Some(pair)
    }
}

/// A zone that ends when it goes.
pub(super) struct GpuZone(Option<(Rc<Slot>, ID3D12GraphicsCommandList, u32)>);

impl Drop for GpuZone {
    fn drop(&mut self) {
        if let Some((slot, list, pair)) = &self.0 {
            unsafe { slot.stamp(list, *pair, true) };
        }
    }
}

pub(super) struct Timing {
    slots: Vec<Rc<Slot>>,
    current: Cell<usize>,
}

unsafe fn query_heap(
    device: &ID3D12Device,
    kind: D3D12_QUERY_HEAP_TYPE,
    count: u32,
) -> Result<ID3D12QueryHeap> {
    let mut heap = None;
    device.CreateQueryHeap(
        &D3D12_QUERY_HEAP_DESC {
            Type: kind,
            Count: count,
            NodeMask: 0,
        },
        &mut heap,
    )?;
    Ok(heap.unwrap())
}

impl Timing {
    pub unsafe fn new(device: &ID3D12Device) -> Result<Self> {
        let mut slots = Vec::new();
        for _ in 0..BUFFER_COUNT {
            let readback = buffer(
                device,
                (STAMP_BYTES + COUNT_BYTES) as u64,
                D3D12_HEAP_TYPE_READBACK,
                D3D12_RESOURCE_STATE_COPY_DEST,
            )?;
            label(&readback, "Timestamps of a frame", Category::System);
            slots.push(Rc::new(Slot {
                stamps: query_heap(device, D3D12_QUERY_HEAP_TYPE_TIMESTAMP, ZONES * 2)?,
                counts: query_heap(device, D3D12_QUERY_HEAP_TYPE_PIPELINE_STATISTICS, ZONES)?,
                readback,
                record: RefCell::default(),
            }));
        }
        Ok(Self {
            slots,
            current: Cell::new(0),
        })
    }

    fn slot(&self) -> &Rc<Slot> {
        &self.slots[self.current.get()]
    }

    /// Starts the list of the frame in slot `i`, which is measured if `measured` is set.
    pub fn open(&self, i: usize, measured: bool) {
        self.current.set(i);
        let mut record = self.slot().record.borrow_mut();
        // The list of the zones keeps its room.
        let mut zones = std::mem::take(&mut record.zones);
        zones.clear();
        *record = Record {
            frame: profiler::frame_number(),
            open: measured,
            counting: profiler::recording(),
            zones,
            ..Default::default()
        };
    }

    /// A zone around what is recorded until the returned value goes.
    pub unsafe fn zone(&self, list: &ID3D12GraphicsCommandList, name: &'static str) -> GpuZone {
        let slot = self.slot();
        GpuZone(slot.begin(list).map(|pair| {
            slot.record.borrow_mut().zones.push(Pending {
                name,
                zone: pair,
                counts: None,
                draws: 0,
            });
            (slot.clone(), list.clone(), pair)
        }))
    }

    /// Opens the first of the sections of a view.
    pub unsafe fn start(&self, list: &ID3D12GraphicsCommandList) {
        let slot = self.slot();
        let Some(pair) = slot.begin(list) else {
            return;
        };
        let mut record = slot.record.borrow_mut();
        record.section = Some((pair, draws()));
        if record.counting {
            list.BeginQuery(
                &slot.counts,
                D3D12_QUERY_TYPE_PIPELINE_STATISTICS,
                record.counts,
            );
        }
    }

    /// Ends the open section as `section`, and opens the next one.
    pub unsafe fn split(&self, list: &ID3D12GraphicsCommandList, section: Section) {
        if self.close(list, section) {
            self.start(list);
        }
    }

    /// Ends the last section of a view.
    pub unsafe fn stop(&self, list: &ID3D12GraphicsCommandList, section: Section) {
        self.close(list, section);
    }

    unsafe fn close(&self, list: &ID3D12GraphicsCommandList, section: Section) -> bool {
        let slot = self.slot();
        let mut record = slot.record.borrow_mut();
        let Some((pair, before)) = record.section.take() else {
            return false;
        };
        let counts = record.counting.then_some(record.counts);
        if let Some(at) = counts {
            list.EndQuery(&slot.counts, D3D12_QUERY_TYPE_PIPELINE_STATISTICS, at);
            record.counts += 1;
        }
        slot.stamp(list, pair, true);
        record.zones.push(Pending {
            name: section.name(),
            zone: pair,
            counts,
            draws: draws().wrapping_sub(before),
        });
        true
    }

    /// Ends the list of the frame: copies the queries where they can be read.
    pub unsafe fn finish(&self, list: &ID3D12GraphicsCommandList) {
        let slot = self.slot();
        let mut record = slot.record.borrow_mut();
        if !record.open || record.next == 0 {
            return;
        }
        record.open = false;
        record.ready = true;
        // A pair that was not ended would hold what an earlier frame left.
        list.ResolveQueryData(
            &slot.stamps,
            D3D12_QUERY_TYPE_TIMESTAMP,
            0,
            record.next * 2,
            &slot.readback,
            0,
        );
        if record.counts > 0 {
            list.ResolveQueryData(
                &slot.counts,
                D3D12_QUERY_TYPE_PIPELINE_STATISTICS,
                0,
                record.counts,
                &slot.readback,
                STAMP_BYTES as u64,
            );
        }
    }

    /// What the frame last recorded in slot `i` did, with the number of that frame, if it
    /// was measured and has not been taken. Its fence must have passed.
    pub unsafe fn take(
        &self,
        i: usize,
        queue: &ID3D12CommandQueue,
    ) -> Result<Option<(u64, Vec<Span>)>> {
        let slot = &self.slots[i];
        let mut record = slot.record.borrow_mut();
        if !std::mem::take(&mut record.ready) {
            return Ok(None);
        }
        let frequency = queue.GetTimestampFrequency()?;
        let (mut gpu_stamp, mut cpu_count) = (0, 0);
        queue.GetClockCalibration(&mut gpu_stamp, &mut cpu_count)?;
        let (mut count, mut per_second) = (0, 0);
        QueryPerformanceCounter(&mut count)?;
        QueryPerformanceFrequency(&mut per_second)?;
        // The moment of the calibration on the clock of the profiler.
        let since = (count - cpu_count as i64) as f64 / per_second as f64;
        let calibrated = profiler::now() as f64 - since * 1e9;
        let on_clock = |stamp: u64| {
            let ticks = stamp as i64 - gpu_stamp as i64;
            (calibrated + ticks as f64 * 1e9 / frequency as f64).max(0.0) as u64
        };
        let mut mapped = ptr::null_mut();
        slot.readback.Map(
            0,
            Some(&D3D12_RANGE {
                Begin: 0,
                End: STAMP_BYTES + COUNT_BYTES,
            }),
            Some(&mut mapped),
        )?;
        let stamps = mapped.cast::<u64>();
        let counts = mapped
            .cast::<u8>()
            .add(STAMP_BYTES)
            .cast::<D3D12_QUERY_DATA_PIPELINE_STATISTICS>();
        let spans = record
            .zones
            .iter()
            .map(|pending| {
                let start = stamps.add(pending.zone as usize * 2).read();
                let end = stamps.add(pending.zone as usize * 2 + 1).read();
                Span {
                    work: pending.counts.map(|at| {
                        let counted = counts.add(at as usize).read();
                        Work {
                            draws: pending.draws,
                            triangles: counted.CPrimitives,
                            pixels: counted.PSInvocations,
                            compute: counted.CSInvocations,
                        }
                    }),
                    ..Span::new(
                        Cow::Borrowed(pending.name),
                        on_clock(start),
                        on_clock(end.max(start)),
                    )
                }
            })
            .collect();
        slot.readback.Unmap(0, Some(&D3D12_RANGE::default()));
        Ok(Some((record.frame, spans)))
    }
}
