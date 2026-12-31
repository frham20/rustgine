//! The lakes and the rivers on the GPU: the vertices of the squares of the
//! quadtree that hold water, and the patches of them that each frame draws.

use crate::{
    gpu::{buffer, label, upload, upload_to_gpu},
    pipeline::{TERRAIN_PATCHES_ROOT, WATER_VERTICES_ROOT},
    profiler::memory::Category,
    terrain::{
        quadtree::{select_within, square_of, Lod, View},
        water::patches::{Patches, Square},
        Terrain,
    },
};
use std::collections::HashMap;
use windows::{core::Result, Win32::Graphics::Direct3D12::*};

/// The water of the map.
pub(super) struct Inland {
    squares: HashMap<u32, Square>,
    pub(super) vertices: ID3D12Resource,
}

impl Inland {
    /// None for a map whose water covers no sample.
    pub(super) unsafe fn upload(
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        patches: Patches,
    ) -> Result<Option<Self>> {
        if patches.vertices.is_empty() {
            return Ok(None);
        }
        let vertices = upload_to_gpu(
            device,
            list,
            &patches.vertices,
            D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            staging,
        )?;
        label(&vertices, "Rivers and lakes: surface", Category::Water);
        Ok(Some(Self {
            vertices,
            squares: patches.squares,
        }))
    }
}

/// The patches of water that a frame draws, in a buffer for each frame in flight.
#[derive(Default)]
pub(super) struct InlandPatches {
    buffers: Vec<Option<ID3D12Resource>>,
    /// Those of the frame, kept from one to the next for their room.
    patches: Vec<[u32; 2]>,
    current: usize,
    count: u32,
}

impl InlandPatches {
    /// Chooses those that the camera sees, with the levels of the ground, for the
    /// frame of a slot whose last frame the GPU has done with.
    pub(super) unsafe fn show(
        &mut self,
        device: &ID3D12Device,
        slot: usize,
        inland: Option<&Inland>,
        lod: &Lod,
        view: &View,
    ) -> Result<()> {
        let patches = &mut self.patches;
        patches.clear();
        if let Some(inland) = inland {
            let square = |key: u32| inland.squares.get(&key);
            select_within(
                lod,
                view,
                &|key| square(key).map(|square| square.range),
                &mut |patch| {
                    if let Some(first) = square(square_of(patch)).and_then(|square| square.first) {
                        patches.push([patch, first]);
                    }
                },
            );
        }
        if self.buffers.len() <= slot {
            self.buffers.resize_with(slot + 1, || None);
        }
        self.current = slot;
        self.count = patches.len() as u32;
        if patches.is_empty() {
            return Ok(());
        }
        let bytes = size_of_val(patches.as_slice()) as u64;
        let held = &mut self.buffers[slot];
        if held.as_ref().is_none_or(|b| b.GetDesc().Width < bytes) {
            *held = Some(buffer(
                device,
                bytes.next_power_of_two().max(1 << 12),
                D3D12_HEAP_TYPE_UPLOAD,
                D3D12_RESOURCE_STATE_GENERIC_READ,
            )?);
        }
        upload(held.as_ref().unwrap(), patches)
    }

    /// Whether the frame has any water to draw.
    pub(super) fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Draws them with the pipeline that is set.
    pub(super) unsafe fn draw(
        &self,
        list: &ID3D12GraphicsCommandList,
        inland: &Inland,
        terrain: &Terrain,
    ) {
        let Some(Some(patches)) = self.buffers.get(self.current) else {
            return;
        };
        if self.count == 0 {
            return;
        }
        list.SetGraphicsRootShaderResourceView(
            WATER_VERTICES_ROOT,
            inland.vertices.GetGPUVirtualAddress(),
        );
        list.SetGraphicsRootShaderResourceView(
            TERRAIN_PATCHES_ROOT,
            patches.GetGPUVirtualAddress(),
        );
        terrain.draw_instances(list, self.count);
    }
}
