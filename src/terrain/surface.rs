//! The relief on the GPU: its heights, its normals and the patches of each frame.

use super::{
    map::{DirtyRect, TerrainMap},
    quadtree::PATCH_CELLS,
};
use crate::{
    gpu::{
        buffer, bytes_of, drew, label, resource, texture, transition, transition_level,
        upload_runs, upload_to_gpu, Descriptors, SRV, UAV,
    },
    pipeline::{serialize_signature, shader},
    profiler::memory::Category,
};
use glam::UVec2;
use rayon::prelude::*;
use std::{mem::ManuallyDrop, ptr, slice};
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
};

/// The state of both textures between the commands that write them.
const READ: D3D12_RESOURCE_STATES =
    D3D12_RESOURCE_STATES(SRV.0 | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0);
const COPY: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_COPY_DEST;
const HEIGHT_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R32_FLOAT;
const NORMAL_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16_SNORM;
/// Threads along each side of a group of `terrain_normals.hlsl`.
const GROUP: u32 = 8;
/// The most levels of the normals, for the size of the heap.
const MAX_MIPS: usize = 15;

/// Where the views of the heights and of the normals are in the heap of a world, which
/// has them next to each other: `t3` and `t4` of `terrain_surface.hlsli`.
#[derive(Clone, Copy)]
pub struct SurfaceViews {
    pub heights: D3D12_CPU_DESCRIPTOR_HANDLE,
    pub normals: D3D12_CPU_DESCRIPTOR_HANDLE,
    pub table: D3D12_GPU_DESCRIPTOR_HANDLE,
}

/// The shaders that turn heights into normals, and the views that they take. The heap
/// has the heights, then two views of each level of the normals: to read and to write.
struct NormalPass {
    root: ID3D12RootSignature,
    finest: ID3D12PipelineState,
    mip: ID3D12PipelineState,
    heap: Descriptors,
}

impl NormalPass {
    unsafe fn new(device: &ID3D12Device) -> Result<Self> {
        let range = |kind| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: 1,
            ..Default::default()
        };
        let ranges = [
            range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV),
            range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV),
        ];
        let table = |i: usize| D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                    NumDescriptorRanges: 1,
                    pDescriptorRanges: &ranges[i],
                },
            },
            ..Default::default()
        };
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        Num32BitValues: 5,
                        ..Default::default()
                    },
                },
                ..Default::default()
            },
            table(0),
            table(1),
        ];
        let root = serialize_signature(
            device,
            &D3D12_ROOT_SIGNATURE_DESC {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                ..Default::default()
            },
        )?;
        let pipeline = |shader| {
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: ManuallyDrop::new(Some(root.clone())),
                CS: shader,
                ..Default::default()
            };
            let result = device.CreateComputePipelineState(&desc);
            ManuallyDrop::drop(&mut desc.pRootSignature);
            result
        };
        Ok(Self {
            finest: pipeline(shader!("terrain_normals"))?,
            mip: pipeline(shader!("terrain_normal_mip"))?,
            heap: Descriptors::new(
                device,
                D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                1 + 2 * MAX_MIPS as u32,
            )?,
            root,
        })
    }
}

/// The view of one level of the normals.
fn level_view(level: u32) -> D3D12_SHADER_RESOURCE_VIEW_DESC {
    D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: NORMAL_FORMAT,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MostDetailedMip: level,
                MipLevels: 1,
                ..Default::default()
            },
        },
    }
}

/// The two textures of a map.
struct Relief {
    cells: u32,
    /// One texel for each sample.
    heights: ID3D12Resource,
    /// One texel for each cell.
    normals: ID3D12Resource,
    mips: u32,
}

impl Relief {
    /// Creates them and writes their views. The GPU must be idle.
    unsafe fn new(
        device: &ID3D12Device,
        cells: u32,
        pass: &NormalPass,
        views: SurfaceViews,
    ) -> Result<Self> {
        // The levels whose texels are whole blocks of cells, the side being even.
        let mips = cells.trailing_zeros() + 1;
        let create = |desc| resource(device, D3D12_HEAP_TYPE_DEFAULT, &desc, READ, None);
        let samples = cells + 1;
        let heights = create(texture(
            samples,
            samples,
            HEIGHT_FORMAT,
            D3D12_RESOURCE_FLAG_NONE,
        ))?;
        let mut desc = texture(
            cells,
            cells,
            NORMAL_FORMAT,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        );
        desc.MipLevels = mips as u16;
        let normals = create(desc)?;
        label(&heights, "Terrain heights", Category::Terrain);
        label(&normals, "Terrain normals", Category::Terrain);
        device.CreateShaderResourceView(&heights, None, views.heights);
        device.CreateShaderResourceView(&normals, None, views.normals);
        device.CreateShaderResourceView(&heights, None, pass.heap.cpu(0));
        for level in 0..mips {
            let slot = 1 + 2 * level as usize;
            device.CreateShaderResourceView(
                &normals,
                Some(&level_view(level)),
                pass.heap.cpu(slot),
            );
            device.CreateUnorderedAccessView(
                &normals,
                None,
                Some(&D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: NORMAL_FORMAT,
                    ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                        Texture2D: D3D12_TEX2D_UAV {
                            MipSlice: level,
                            PlaneSlice: 0,
                        },
                    },
                }),
                pass.heap.cpu(slot + 1),
            );
        }
        Ok(Self {
            cells,
            heights,
            normals,
            mips,
        })
    }
}

/// The bytes of a row of `width` heights in a staging buffer.
pub(super) fn row_pitch(width: u32) -> u32 {
    (4 * width).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT)
}

/// The patches that one frame in flight draws, for the camera and each shadow cascade.
#[derive(Default)]
struct PatchSlot {
    buffer: Option<ID3D12Resource>,
    /// For each view, where its patches start and how many it has.
    ranges: Vec<(u64, u32)>,
}

pub(super) struct Surface {
    pass: NormalPass,
    relief: Relief,
    views: SurfaceViews,
    /// The triangles of a patch, over a grid of vertices that the shader makes.
    indices: ID3D12Resource,
    slots: Vec<PatchSlot>,
    current: usize,
}

const INDEX_COUNT: u32 = 6 * PATCH_CELLS * PATCH_CELLS;

/// Two triangles for each quad, cut from its first corner to the opposite one as those
/// of every level, so that the triangles of a level lie on those of the next one.
fn patch_indices() -> Vec<u16> {
    let row = PATCH_CELLS as u16 + 1;
    (0..PATCH_CELLS as u16)
        .flat_map(|z| (0..PATCH_CELLS as u16).map(move |x| z * row + x))
        .flat_map(|a| [a, a + row, a + row + 1, a + row + 1, a + 1, a])
        .collect()
}

impl Surface {
    pub unsafe fn new(
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        cells: u32,
        views: SurfaceViews,
    ) -> Result<Self> {
        let pass = NormalPass::new(device)?;
        Ok(Self {
            relief: Relief::new(device, cells, &pass, views)?,
            pass,
            views,
            indices: upload_to_gpu(
                device,
                list,
                &patch_indices(),
                D3D12_RESOURCE_STATE_INDEX_BUFFER,
                staging,
            )?,
            slots: Vec::new(),
            current: 0,
        })
    }

    /// Makes room for a map of `cells` cells per side. The GPU must be idle.
    pub unsafe fn fit(&mut self, device: &ID3D12Device, cells: u32) -> Result<()> {
        if self.relief.cells != cells {
            self.relief = Relief::new(device, cells, &self.pass, self.views)?;
        }
        Ok(())
    }

    /// Records the copy of the heights of `rect` out of `source`, a staging buffer of at
    /// least `row_pitch(width) * height` bytes that this fills, and the update of the
    /// normals around them.
    pub unsafe fn write(
        &self,
        list: &ID3D12GraphicsCommandList,
        source: &ID3D12Resource,
        map: &TerrainMap,
        rect: DirtyRect,
    ) -> Result<()> {
        let size = rect.max - rect.min;
        let pitch = row_pitch(size.x);
        let mut mapped = ptr::null_mut();
        source.Map(0, Some(&D3D12_RANGE::default()), Some(&mut mapped))?;
        let rows = slice::from_raw_parts_mut(mapped.cast::<u8>(), (pitch * size.y) as usize);
        rows.par_chunks_mut(pitch as usize)
            .zip(rect.min.y..rect.max.y)
            .for_each(|(row, z)| {
                let start = map.index(rect.min.x, z);
                let heights = &map.heights[start..start + size.x as usize];
                // SAFETY: floats have no padding, and the row is long enough.
                let bytes = slice::from_raw_parts(heights.as_ptr().cast(), size_of_val(heights));
                row[..bytes.len()].copy_from_slice(bytes);
            });
        source.Unmap(0, None);

        let relief = &self.relief;
        transition(list, &relief.heights, READ, COPY);
        let mut from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(source.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: HEIGHT_FORMAT,
                        Width: size.x,
                        Height: size.y,
                        Depth: 1,
                        RowPitch: pitch,
                    },
                },
            },
        };
        let mut to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(relief.heights.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                SubresourceIndex: 0,
            },
        };
        list.CopyTextureRegion(&to, rect.min.x, rect.min.y, 0, &from, None);
        ManuallyDrop::drop(&mut from.pResource);
        ManuallyDrop::drop(&mut to.pResource);
        transition(list, &relief.heights, COPY, READ);

        // The cells that have one of the samples at a corner.
        let min = rect.min.saturating_sub(UVec2::ONE);
        let max = rect.max.min(UVec2::splat(relief.cells));
        self.write_normals(list, map.step_m, min, max);
        Ok(())
    }

    /// Records the update of the normals of the cells from `min` to `max`, excluded, and
    /// of their mips.
    unsafe fn write_normals(
        &self,
        list: &ID3D12GraphicsCommandList,
        step_m: f32,
        mut min: UVec2,
        mut max: UVec2,
    ) {
        let (pass, relief) = (&self.pass, &self.relief);
        list.SetDescriptorHeaps(&[Some(pass.heap.heap.clone())]);
        list.SetComputeRootSignature(&pass.root);
        list.SetComputeRootDescriptorTable(1, pass.heap.gpu(0));
        list.SetPipelineState(&pass.finest);
        for level in 0..relief.mips {
            let slot = 1 + 2 * level as usize;
            if level > 0 {
                (min, max) = (min / 2, (max + 1) / 2);
                list.SetPipelineState(&pass.mip);
                // The level below, which is in the state to be read by now.
                list.SetComputeRootDescriptorTable(1, pass.heap.gpu(slot - 2));
            }
            let size = max - min;
            let constants = [min.x, min.y, size.x, size.y, step_m.to_bits()];
            transition_level(list, &relief.normals, level, READ, UAV);
            list.SetComputeRootDescriptorTable(2, pass.heap.gpu(slot + 1));
            list.SetComputeRoot32BitConstants(0, 5, constants.as_ptr().cast(), 0);
            drew();
            list.Dispatch(size.x.div_ceil(GROUP), size.y.div_ceil(GROUP), 1);
            transition_level(list, &relief.normals, level, UAV, READ);
        }
    }

    /// Sends the patches of the frame of a slot, whose last frame the GPU has done with.
    pub unsafe fn show(
        &mut self,
        device: &ID3D12Device,
        slot: usize,
        patches: &[Vec<u32>],
    ) -> Result<()> {
        if self.slots.len() <= slot {
            self.slots.resize_with(slot + 1, PatchSlot::default);
        }
        self.current = slot;
        let slot = &mut self.slots[slot];
        slot.ranges.clear();
        let mut bytes = 0;
        for patches in patches {
            slot.ranges.push((bytes, patches.len() as u32));
            bytes += 4 * patches.len() as u64;
        }
        if slot
            .buffer
            .as_ref()
            .is_none_or(|b| b.GetDesc().Width < bytes)
        {
            slot.buffer = Some(buffer(
                device,
                bytes.next_power_of_two().max(1 << 14),
                D3D12_HEAP_TYPE_UPLOAD,
                D3D12_RESOURCE_STATE_GENERIC_READ,
            )?);
        }
        let runs = patches.iter().map(|patches| bytes_of(patches));
        upload_runs(slot.buffer.as_ref().unwrap(), runs)
    }

    /// How many patches a view of the current frame has.
    pub fn patch_count(&self, view: usize) -> u32 {
        let slot = self.slots.get(self.current);
        slot.map_or(0, |slot| slot.ranges[view].1)
    }

    /// The table of the heights and the normals.
    pub fn table(&self) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        self.views.table
    }

    /// Draws the patches of a view, which the root parameter `patches` gets.
    pub unsafe fn draw(&self, list: &ID3D12GraphicsCommandList, view: usize, patches: u32) {
        let slot = &self.slots[self.current];
        let ((offset, count), Some(buffer)) = (slot.ranges[view], &slot.buffer) else {
            return;
        };
        if count == 0 {
            return;
        }
        list.SetGraphicsRootShaderResourceView(patches, buffer.GetGPUVirtualAddress() + offset);
        self.draw_instances(list, count);
    }

    /// Draws `count` instances of the triangles of a patch.
    pub unsafe fn draw_instances(&self, list: &ID3D12GraphicsCommandList, count: u32) {
        list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
            BufferLocation: self.indices.GetGPUVirtualAddress(),
            SizeInBytes: 2 * INDEX_COUNT,
            Format: DXGI_FORMAT_R16_UINT,
        }));
        drew();
        list.DrawIndexedInstanced(INDEX_COUNT, count, 0, 0, 0);
    }
}
