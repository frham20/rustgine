//! Refreshes part of the terrain after an edit: the samples and node errors of
//! the area, a partial upload, and a restart of the refinement.

use super::{
    heightfield::{vertex, write_root_errors, ERRORS_PER_ROOT, ROOT_CELLS},
    map::{DirtyRect, TerrainMap},
    Terrain, SRV,
};
use crate::gpu::{buffer, transition};
use glam::UVec2;
use rayon::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    ptr, slice,
};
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

// The first and one past the last column of a row.
type Span = Option<(u32, u32)>;

fn join(a: Span, b: Span) -> Span {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
        _ => a.or(b),
    }
}

impl Terrain {
    /// An upload buffer of at least `bytes` for the update that is recorded now.
    /// Each of the two slots of the submissions between frames keeps one, which
    /// is idle when the slot is used again, as the slot waits for its fence
    /// first. A buffer too small is replaced, and one too big is not kept.
    unsafe fn upload_buffer(
        &mut self,
        device: &ID3D12Device,
        staging: &mut Vec<ID3D12Resource>,
        bytes: u64,
    ) -> Result<ID3D12Resource> {
        /// The least size of a kept buffer, and the most.
        const KEPT: std::ops::RangeInclusive<u64> = (1 << 20)..=(32 << 20);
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

    /// Brings the copy of the map up to date within `rect` and returns the span
    /// of each row from `rect.min.y` that changed.
    fn take_heights(
        &mut self,
        map: &TerrainMap,
        rect: DirtyRect,
        changes: &mut Changes,
    ) -> Vec<Span> {
        (rect.min.y..rect.max.y)
            .map(|z| {
                let mut span = None;
                for column in rect.min.x / BLOCK..=(rect.max.x - 1) / BLOCK {
                    let x0 = rect.min.x.max(column * BLOCK);
                    let x1 = rect.max.x.min((column + 1) * BLOCK);
                    let range = map.index(x0, z)..map.index(x1, z);
                    let new = &map.heights[range.clone()];
                    let old = &mut self.map.heights[range];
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
                    changes.add((z / BLOCK, column), Change { rect, low });
                    span = join(span, Some((first, end)));
                }
                span
            })
            .collect()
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
        let spans = self.take_heights(map, rect, changes);

        // The tiles whose samples changed, borders included.
        let last_tile = map.cells / ROOT_CELLS - 1;
        let tiles_of = |first: u32, last: u32| {
            first.saturating_sub(1) / ROOT_CELLS..=(last / ROOT_CELLS).min(last_tile)
        };
        let mut tiles = BTreeSet::new();
        for (z, span) in (rect.min.y..).zip(&spans) {
            if let Some((first, end)) = *span {
                for tz in tiles_of(z, z) {
                    tiles.extend(tiles_of(first, end - 1).map(|tx| (tz, tx)));
                }
            }
        }
        if tiles.is_empty() {
            return Ok(false);
        }
        let tiles: Vec<u32> = tiles
            .into_iter()
            .map(|(tz, tx)| tz * (last_tile + 1) + tx)
            .collect();

        // A normal also depends on the neighbouring samples.
        let span_at = |z: u32| {
            z.checked_sub(rect.min.y)
                .and_then(|i| spans.get(i as usize).copied().flatten())
        };
        let rows: Vec<(u32, u32, u32)> = (rect.min.y.saturating_sub(1)
            ..(rect.max.y + 1).min(samples))
            .filter_map(|z| {
                let near = z.saturating_sub(1)..=z + 1;
                let (first, end) = near.map(span_at).fold(None, join)?;
                Some((z, first.saturating_sub(1), (end + 1).min(samples)))
            })
            .collect();

        // One staging buffer: the errors of both roots of each tile, then the
        // rows of vertices.
        let tile_errors = 2 * ERRORS_PER_ROOT as usize;
        let tile_bytes = (tile_errors * size_of::<f32>()) as u64;
        let error_bytes = tiles.len() as u64 * tile_bytes;
        let vertex_count: usize = rows.iter().map(|&(_, x0, x1)| (x1 - x0) as usize).sum();
        let source = self.upload_buffer(device, staging, error_bytes + vertex_count as u64 * 16)?;
        let mut mapped = ptr::null_mut();
        source.Map(0, Some(&D3D12_RANGE::default()), Some(&mut mapped))?;
        // The buffer may hold what the last update left in it, and every element
        // that the GPU reads is written below.
        let errors = slice::from_raw_parts_mut(mapped.cast::<f32>(), tiles.len() * tile_errors);
        let vertices = slice::from_raw_parts_mut(
            mapped
                .cast::<u8>()
                .add(error_bytes as usize)
                .cast::<[f32; 4]>(),
            vertex_count,
        );
        errors
            .par_chunks_mut(tile_errors)
            .zip(&tiles)
            .for_each(|(errors, &tile)| {
                for (side, errors) in errors.chunks_mut(ERRORS_PER_ROOT as usize).enumerate() {
                    // Entry 0 belongs to no node and is never read.
                    errors[0] = 0.0;
                    write_root_errors(map, 2 * tile + side as u32, errors);
                }
            });
        let mut rest = vertices;
        let outputs: Vec<_> = rows
            .iter()
            .map(|&(z, x0, x1)| {
                let (row, tail) = std::mem::take(&mut rest).split_at_mut((x1 - x0) as usize);
                rest = tail;
                (z, x0, row)
            })
            .collect();
        outputs.into_par_iter().for_each(|(z, x0, row)| {
            for (x, out) in (x0..).zip(row) {
                *out = vertex(map, x, z);
            }
        });
        source.Unmap(0, None);

        // Both targets are in the common state again, after their last use.
        let relief = &self.relief;
        for (i, &tile) in tiles.iter().enumerate() {
            list.CopyBufferRegion(
                &relief.node_errors,
                u64::from(tile) * tile_bytes,
                &source,
                i as u64 * tile_bytes,
                tile_bytes,
            );
        }
        let mut offset = error_bytes;
        for &(z, x0, x1) in &rows {
            let bytes = u64::from(x1 - x0) * 16;
            list.CopyBufferRegion(
                &relief.base_vertices,
                map.index(x0, z) as u64 * 16,
                &source,
                offset,
                bytes,
            );
            offset += bytes;
        }
        for target in [&relief.node_errors, &relief.base_vertices] {
            transition(list, target, D3D12_RESOURCE_STATE_COPY_DEST, SRV);
        }
        self.catch_up = true;
        self.restart();
        Ok(true)
    }
}
