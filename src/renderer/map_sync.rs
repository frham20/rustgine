//! Sends the editor's map to the GPU. An edit only uploads what it changed; what
//! derives from the relief, the landform maps, the water, the forest and the
//! surroundings, follows after a pause.

use super::{
    scene::{LandformMaps, RenderScene},
    Renderer,
};
use crate::{
    gpu::{buffer, transition, upload},
    terrain::{
        alpine::{LandformPatch, Surroundings},
        map::{DirtyRect, TerrainMap},
        Changes,
    },
};
use std::{
    mem::ManuallyDrop,
    time::{Duration, Instant},
};
use windows::{
    core::{Interface, Result},
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM},
};

/// How long the map has to stay unchanged before the scenery follows it.
const PAUSE: Duration = Duration::from_millis(250);

// One update outside the frames, with what its commands read.
struct Upload {
    allocator: ID3D12CommandAllocator,
    fence_value: u64,
    staging: Vec<ID3D12Resource>,
}

pub(super) struct MapSync {
    // Two, so that an update does not wait for the one just before it.
    uploads: [Upload; 2],
    next: usize,
    /// The areas that the scenery does not follow yet.
    changes: Changes,
    edited: Instant,
}

impl MapSync {
    pub(super) unsafe fn new(device: &ID3D12Device) -> Result<Self> {
        let new = || -> Result<Upload> {
            Ok(Upload {
                allocator: device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?,
                fence_value: 0,
                staging: Vec::new(),
            })
        };
        Ok(Self {
            uploads: [new()?, new()?],
            next: 0,
            changes: Changes::default(),
            edited: Instant::now(),
        })
    }
}

impl Renderer {
    /// Shows another map, which may have another size.
    pub unsafe fn load_map(&mut self, map: &TerrainMap) -> Result<()> {
        // The editor's first map is usually the one that was built at startup.
        if self.scene.terrain.shows(map) {
            return Ok(());
        }
        self.map_sync.changes = Changes::default();
        self.record_now(|device, list, staging, scene| scene.load_map(device, list, staging, map))
    }

    /// Refreshes the edited area of the map that is on screen.
    pub unsafe fn update_map_region(&mut self, map: &TerrainMap, rect: DirtyRect) -> Result<()> {
        if rect.is_empty() {
            return Ok(());
        }
        let shown = self.scene.terrain.map();
        if (shown.cells, shown.step_m, shown.water_level)
            != (map.cells, map.step_m, map.water_level)
        {
            return self.load_map(map);
        }
        let mut changes = std::mem::take(&mut self.map_sync.changes);
        let mut changed = false;
        self.submit(|device, list, staging, scene| {
            changed =
                scene
                    .terrain
                    .update_region(device, list, staging, map, rect, &mut changes)?;
            Ok(())
        })?;
        self.map_sync.changes = changes;
        if changed {
            self.map_sync.edited = Instant::now();
        }
        Ok(())
    }

    /// Brings the scenery up to date once the edits have paused. Returns whether
    /// it was still behind.
    pub unsafe fn settle_map(&mut self) -> Result<bool> {
        if self.map_sync.changes.is_empty() {
            return Ok(false);
        }
        if self.map_sync.edited.elapsed() >= PAUSE {
            let changes = std::mem::take(&mut self.map_sync.changes);
            self.submit(|device, list, staging, scene| {
                scene.update_scenery(device, list, staging, &changes)
            })?;
        }
        Ok(true)
    }

    /// Submits commands between frames without waiting for them. The queue runs
    /// them after the frames before and ahead of the frames after. What they
    /// read or replace goes into the staging list, which lives until they end.
    unsafe fn submit(
        &mut self,
        record: impl FnOnce(
            &ID3D12Device,
            &ID3D12GraphicsCommandList,
            &mut Vec<ID3D12Resource>,
            &mut RenderScene,
        ) -> Result<()>,
    ) -> Result<()> {
        let slot = &mut self.map_sync.uploads[self.map_sync.next];
        self.map_sync.next ^= 1;
        self.timeline.wait(slot.fence_value)?;
        slot.staging.clear();
        slot.allocator.Reset()?;
        self.list.Reset(&slot.allocator, None)?;
        let result = record(&self.device, &self.list, &mut slot.staging, &mut self.scene);
        self.list.Close()?;
        result?;
        self.queue.ExecuteCommandLists(&[Some(self.list.cast()?)]);
        slot.fence_value = self.timeline.signal(&self.queue)?;
        self.alpine_shadows_valid = false;
        Ok(())
    }

    /// Records commands outside a frame, then submits them and waits for the GPU,
    /// so that `record` may replace resources and drop its staging buffers.
    unsafe fn record_now(
        &mut self,
        record: impl FnOnce(
            &ID3D12Device,
            &ID3D12GraphicsCommandList,
            &mut Vec<ID3D12Resource>,
            &mut RenderScene,
        ) -> Result<()>,
    ) -> Result<()> {
        self.idle()?;
        let allocator = &self.slots[0].allocator;
        allocator.Reset()?;
        self.list.Reset(allocator, None)?;
        let mut staging = Vec::new();
        let result = record(&self.device, &self.list, &mut staging, &mut self.scene);
        self.list.Close()?;
        result?;
        self.queue.ExecuteCommandLists(&[Some(self.list.cast()?)]);
        let done = self.timeline.signal(&self.queue)?;
        self.timeline.wait(done)?;
        self.alpine_shadows_valid = false;
        Ok(())
    }
}

impl RenderScene {
    /// Records the refresh of what derives from the areas of `changes`.
    unsafe fn update_scenery(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        changes: &Changes,
    ) -> Result<()> {
        let map = self.terrain.map();
        let around = Surroundings::new(
            map,
            self.terrain.constants().water_level,
            self.terrain.own_ranges(),
        );
        self.alpine
            .update(device, list, staging, &self.terrain, &around, changes)?;
        let rects: Vec<DirtyRect> = changes.iter().map(|change| change.rect).collect();
        let edge = rects
            .iter()
            .any(|rect| rect.min.min_element() == 0 || rect.max.max_element() == map.samples());
        let clearing = self.terrain.clearing();
        let patches = self
            .landforms
            .source
            .update(map, &around, clearing, &rects, edge);
        patch_landforms(device, list, staging, &mut self.landforms, &patches)?;
        // Anchors the trees again and redraws the shadows.
        self.terrain.restart();
        Ok(())
    }
}

// Halves a rectangle of texels for the next mip.
fn halve(rect: DirtyRect) -> DirtyRect {
    DirtyRect {
        min: rect.min / 2,
        max: (rect.max + 1) / 2,
    }
}

// Writes `patches` into the landform maps and every mip above them.
unsafe fn patch_landforms(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    staging: &mut Vec<ID3D12Resource>,
    maps: &mut LandformMaps,
    patches: &[LandformPatch],
) -> Result<()> {
    let side = maps.source.side as usize;
    let mip_count = maps.source.side.ilog2() as usize + 1;
    // Where each mip starts in the data of its map.
    let starts: Vec<usize> = (0..mip_count)
        .scan(0, |start, mip| {
            let this = *start;
            *start += 4 * (side >> mip).pow(2);
            Some(this)
        })
        .collect();
    // The changed rectangles as (map, mip, texels). The data is brought up to
    // date first, so that overlapping copies agree.
    let mut dirty = Vec::new();
    for patch in patches {
        let rect = patch.texels;
        if rect.is_empty() {
            continue;
        }
        let width = 4 * (rect.max.x - rect.min.x) as usize;
        for (z, row) in (rect.min.y..).zip(patch.rgba.chunks_exact(width)) {
            let start = 4 * (z as usize * side + rect.min.x as usize);
            maps.mips[patch.layer][start..start + width].copy_from_slice(row);
        }
        dirty.push((patch.layer, 0, rect));
    }
    for i in 0..dirty.len() {
        let (layer, _, mut rect) = dirty[i];
        let data = &mut maps.mips[layer];
        // The box filter of `sampled_texture::rgba_mips`.
        for mip in 1..mip_count {
            rect = halve(rect);
            let (below, size) = (side >> (mip - 1), side >> mip);
            for z in rect.min.y as usize..rect.max.y as usize {
                for x in rect.min.x as usize..rect.max.x as usize {
                    let from = starts[mip - 1] + 4 * (2 * z * below + 2 * x);
                    for c in 0..4 {
                        let sum: u16 = [0, 4, 4 * below, 4 * below + 4]
                            .map(|offset| u16::from(data[from + offset + c]))
                            .iter()
                            .sum();
                        data[starts[mip] + 4 * (z * size + x) + c] = ((sum + 2) / 4) as u8;
                    }
                }
            }
            dirty.push((layer, mip, rect));
        }
    }
    if dirty.is_empty() {
        return Ok(());
    }

    // Pack every rectangle into one buffer with the alignment that copies need.
    let mut bytes = Vec::new();
    let mut footprints = Vec::with_capacity(dirty.len());
    for &(layer, mip, rect) in &dirty {
        let offset = bytes
            .len()
            .next_multiple_of(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT as usize);
        let (width, height) = (rect.max.x - rect.min.x, rect.max.y - rect.min.y);
        let row_pitch = (4 * width).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
        bytes.resize(offset + (row_pitch * height) as usize, 0);
        for (row, z) in (rect.min.y..rect.max.y).enumerate() {
            let from = starts[mip] + 4 * (z as usize * (side >> mip) + rect.min.x as usize);
            let to = offset + row * row_pitch as usize;
            bytes[to..to + 4 * width as usize]
                .copy_from_slice(&maps.mips[layer][from..from + 4 * width as usize]);
        }
        footprints.push(D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: offset as u64,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                Width: width,
                Height: height,
                Depth: 1,
                RowPitch: row_pitch,
            },
        });
    }
    let source = buffer(
        device,
        bytes.len() as u64,
        D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )?;
    upload(&source, &bytes)?;

    let read =
        D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    transition(list, &maps.texture, read, D3D12_RESOURCE_STATE_COPY_DEST);
    for (&(layer, mip, rect), footprint) in dirty.iter().zip(footprints) {
        let mut from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(source.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: footprint,
            },
        };
        let mut to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(maps.texture.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                SubresourceIndex: (layer * mip_count + mip) as u32,
            },
        };
        list.CopyTextureRegion(&to, rect.min.x, rect.min.y, 0, &from, None);
        ManuallyDrop::drop(&mut from.pResource);
        ManuallyDrop::drop(&mut to.pResource);
    }
    transition(list, &maps.texture, D3D12_RESOURCE_STATE_COPY_DEST, read);
    staging.push(source);
    Ok(())
}
