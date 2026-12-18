//! The guides of the editor: lines that show what a component does, such as how
//! far a light reaches. They are drawn into the picture of the view, tested
//! against the depth of the scene, so that the land and the trees hide them.

use super::{layout::DEPTH_DSV, targets::Targets, Renderer};
use crate::{
    gpu::{buffer, upload},
    pipeline::PASS_CONSTANT_ROOT,
};
use glam::Vec3;
use std::mem::size_of;
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D12::*},
};

/// The most lines that a frame draws; those beyond it are left out.
pub const MAX_GUIDES: usize = 1024;
const CORNERS: [[f32; 2]; 6] = [
    [-1.0, 0.0],
    [1.0, 0.0],
    [1.0, 1.0],
    [-1.0, 0.0],
    [1.0, 1.0],
    [-1.0, 1.0],
];

/// A line between two points of the world, `width` pixels wide, in sRGB with an
/// alpha. A pixel of dark halo runs along each side of it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Guide {
    pub from: Vec3,
    pub to: Vec3,
    pub color: [f32; 4],
    pub width: f32,
}

/// One corner of the quad that a line is drawn as, as `guides.hlsl` reads it.
#[repr(C)]
#[derive(Clone, Copy)]
struct Corner {
    from: [f32; 3],
    to: [f32; 3],
    shape: [f32; 3],
    color: [f32; 4],
}

/// The vertex buffer of one frame in flight.
pub(super) unsafe fn vertex_buffer(device: &ID3D12Device) -> Result<ID3D12Resource> {
    buffer(
        device,
        (MAX_GUIDES * CORNERS.len() * size_of::<Corner>()) as u64,
        D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )
}

/// The layout of `Corner`, as the input assembler reads it.
pub fn layout() -> [D3D12_INPUT_ELEMENT_DESC; 4] {
    use windows::{core::s, Win32::Graphics::Dxgi::Common::*};
    [
        (s!("POSITION"), 0, 0, DXGI_FORMAT_R32G32B32_FLOAT),
        (s!("POSITION"), 1, 12, DXGI_FORMAT_R32G32B32_FLOAT),
        (s!("TEXCOORD"), 0, 24, DXGI_FORMAT_R32G32B32_FLOAT),
        (s!("COLOR"), 0, 36, DXGI_FORMAT_R32G32B32A32_FLOAT),
    ]
    .map(|(name, index, offset, format)| D3D12_INPUT_ELEMENT_DESC {
        SemanticName: name,
        SemanticIndex: index,
        Format: format,
        AlignedByteOffset: offset,
        InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
        ..Default::default()
    })
}

impl Renderer {
    /// Draws `guides` over the picture of the view, which the output has just
    /// written, with the depth of the scene that the picture shows. Their depth
    /// is written too, so that the nearer of two lines hides the other.
    pub(super) unsafe fn record_guides(
        &self,
        i: usize,
        targets: &Targets,
        view: [u32; 2],
        guides: &[Guide],
    ) -> Result<()> {
        if guides.is_empty() {
            return Ok(());
        }
        let corners: Vec<Corner> = guides
            .iter()
            .take(MAX_GUIDES)
            .flat_map(|guide| {
                CORNERS.map(|[side, end]| Corner {
                    from: guide.from.to_array(),
                    to: guide.to.to_array(),
                    shape: [side, end, guide.width],
                    color: guide.color,
                })
            })
            .collect();
        let vertices = &self.slots[i].guides;
        upload(vertices, &corners)?;
        let list = &self.list;
        let (levels, _) = self.hdr_levels();
        let gain = if self.output.hdr {
            levels.interface_gain()
        } else {
            0.0
        };
        // The view is as large as the scene targets: the depth fits it.
        debug_assert_eq!(targets.size, view);
        list.OMSetRenderTargets(
            1,
            Some(&self.rtv.cpu(super::layout::VIEW_RTV)),
            false,
            Some(&self.dsv.cpu(DEPTH_DSV)),
        );
        self.viewport(view[0], view[1]);
        list.SetPipelineState(if self.output.hdr {
            &self.pipes.guides_hdr
        } else {
            &self.pipes.guides_sdr
        });
        list.SetGraphicsRoot32BitConstant(PASS_CONSTANT_ROOT, gain.to_bits(), 0);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        list.IASetVertexBuffers(
            0,
            Some(&[D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: vertices.GetGPUVirtualAddress(),
                SizeInBytes: (corners.len() * size_of::<Corner>()) as u32,
                StrideInBytes: size_of::<Corner>() as u32,
            }]),
        );
        list.DrawInstanced(corners.len() as u32, 1, 0, 0);
        Ok(())
    }
}
