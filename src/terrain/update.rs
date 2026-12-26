//! Refreshes part of the terrain after an edit: the heights of the area, on the CPU
//! and on the GPU, and what is worked out from them.

use super::{
    map::{DirtyRect, TerrainMap},
    surface::row_pitch,
    Terrain,
};
use crate::gpu::buffer;
use glam::UVec2;
use rayon::prelude::*;
use std::collections::BTreeMap;
use windows::{core::Result, Win32::Graphics::Direct3D12::*};

/// Side of the blocks that report what an update changed, in samples.
const BLOCK: u32 = 64;

/// The samples that changed within one block.
#[derive(Clone, Copy)]
pub struct Change {
    pub rect: DirtyRect,
    /// The lowest elevation that one of them had or has.
    pub low: f32,
}

/// What changed, by the row and column of the block.
#[derive(Default, Clone)]
pub struct Changes(BTreeMap<(u32, u32), Change>);

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Change> {
        self.0.values()
    }

    /// Adds the blocks of `map` that `changed` picks, for scenery that changed
    /// over ground that did not.
    pub fn mark_blocks(&mut self, map: &TerrainMap, changed: impl Fn(DirtyRect) -> bool + Sync) {
        let samples = map.samples();
        let blocks = samples.div_ceil(BLOCK);
        let found: Vec<(u32, u32)> = (0..blocks * blocks)
            .into_par_iter()
            .map(|i| (i / blocks, i % blocks))
            .filter(|&(z, x)| {
                let min = UVec2::new(x, z) * BLOCK;
                changed(DirtyRect {
                    min,
                    max: (min + BLOCK).min(UVec2::splat(samples)),
                })
            })
            .collect();
        // Most of the map is as cheap to refresh as that many blocks.
        if found.len() * 4 > (blocks * blocks) as usize {
            let (rect, low) = (DirtyRect::all(map), f32::MAX);
            self.add((0, 0), Change { rect, low });
            return;
        }
        for (z, x) in found {
            let min = UVec2::new(x, z) * BLOCK;
            let rect = DirtyRect {
                min,
                max: (min + BLOCK).min(UVec2::splat(samples)),
            };
            self.add(
                (z, x),
                Change {
                    rect,
                    low: f32::MAX,
                },
            );
        }
    }

    fn add(&mut self, block: (u32, u32), change: Change) {
        self.0
            .entry(block)
            .and_modify(|known| {
                known.rect = known.rect.union(change.rect);
                known.low = known.low.min(change.low);
            })
            .or_insert(change);
    }
}

impl Terrain {
    /// An upload buffer of at least `bytes` for the update that is recorded now.
    /// Each of the two slots of the submissions between frames keeps one, which
    /// is idle when the slot is used again, as the slot waits for its fence
    /// first. A buffer too small is replaced, and one too big is not kept.
    pub unsafe fn upload_buffer(
        &mut self,
        device: &ID3D12Device,
        staging: &mut Vec<ID3D12Resource>,
        bytes: u64,
    ) -> Result<ID3D12Resource> {
        /// The least size of a kept buffer, and the most.
        const KEPT: std::ops::RangeInclusive<u64> = (1 << 20)..=(64 << 20);
        let kept = &mut self.uploads[self.upload_slot];
        if let Some(buffer) = kept.as_ref().filter(|b| b.GetDesc().Width >= bytes) {
            return Ok(buffer.clone());
        }
        if let Some(old) = kept.take() {
            staging.push(old);
        }
        let size = bytes.next_power_of_two().max(*KEPT.start());
        let source = buffer(
            device,
            if KEPT.contains(&size) { size } else { bytes },
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )?;
        if KEPT.contains(&size) {
            *kept = Some(source.clone());
        } else {
            staging.push(source.clone());
        }
        Ok(source)
    }

    /// Brings the copy of the map up to date within `rect` and returns the
    /// rectangle around what changed.
    fn take_heights(
        &mut self,
        map: &TerrainMap,
        rect: DirtyRect,
        changes: &mut Changes,
    ) -> DirtyRect {
        let columns = rect.min.x / BLOCK..=(rect.max.x - 1) / BLOCK;
        let row = |z: u32, row: &mut [f32]| {
            let mut found = Vec::new();
            for column in columns.clone() {
                let x0 = rect.min.x.max(column * BLOCK);
                let x1 = rect.max.x.min((column + 1) * BLOCK);
                let new = &map.heights[map.index(x0, z)..map.index(x1, z)];
                let old = &mut row[x0 as usize..x1 as usize];
                let differs = |i: &usize| old[*i] != new[*i];
                let Some(first) = (0..new.len()).find(differs) else {
                    continue;
                };
                let end = (0..new.len()).rfind(differs).unwrap_or(first) + 1;
                let low = old[first..end]
                    .iter()
                    .chain(&new[first..end])
                    .fold(f32::MAX, |low, &h| low.min(h));
                old[first..end].copy_from_slice(&new[first..end]);
                let (first, end) = (x0 + first as u32, x0 + end as u32);
                let rect = DirtyRect {
                    min: UVec2::new(first, z),
                    max: UVec2::new(end, z + 1),
                };
                found.push(((z / BLOCK, column), Change { rect, low }));
            }
            found
        };
        let rows = map.index(0, rect.min.y)..map.index(0, rect.max.y);
        let found: Vec<_> = std::sync::Arc::make_mut(&mut self.map.heights)[rows]
            .par_chunks_mut(map.samples() as usize)
            .enumerate()
            .flat_map_iter(|(i, heights)| row(rect.min.y + i as u32, heights))
            .collect();
        let mut dirty = DirtyRect::EMPTY;
        for (block, change) in found {
            changes.add(block, change);
            dirty = dirty.union(change.rect);
        }
        dirty
    }

    /// Records the refresh of the samples of `rect` that differ from what is on
    /// screen, for a map of the same size as the current one, and adds them to
    /// `changes`. Returns whether there were any. `staging` must live until the
    /// commands finish.
    pub unsafe fn update_region(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        map: &TerrainMap,
        rect: DirtyRect,
        changes: &mut Changes,
    ) -> Result<bool> {
        let samples = map.samples();
        let rect = DirtyRect {
            min: rect.min,
            max: rect.max.min(UVec2::splat(samples)),
        };
        if rect.is_empty() {
            return Ok(false);
        }
        let rect = self.take_heights(map, rect, changes);
        if rect.is_empty() {
            return Ok(false);
        }
        self.pyramid.update(map, rect);
        let size = rect.max - rect.min;
        let bytes = u64::from(row_pitch(size.x)) * u64::from(size.y);
        let source = self.upload_buffer(device, staging, bytes)?;
        self.surface.write(list, &source, map, rect)?;
        self.restart();
        Ok(true)
    }
}
