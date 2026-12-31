//! The marks of the road tools: the lines along the roads and the dots of their points. They
//! are drawn into the picture of the view. What is behind the land is faint; the trees, the
//! grass and the models hide nothing. The GPU decides that for each pixel, from a copy of the
//! depth that `Targets::keep_ground` takes once the land and the roads are drawn.

use super::{
    layout::{GROUND_DEPTH_SRV, VIEW_RTV},
    presenter::Display,
    shared::Shared,
    targets::Targets,
    world::World,
};
use crate::{
    gpu::{buffer, drew, upload},
    pipeline::{PASS_CONSTANT_ROOT, ROAD_SECTIONS_ROOT},
};
use glam::{Vec2, Vec3};
use std::mem::size_of;
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D12::*},
};

/// A place on a road: the middle of the deck, and from there to its edge. Away from a road,
/// `across` is zero.
#[derive(Clone, Copy)]
pub struct DeckPoint {
    pub middle: Vec3,
    pub across: Vec2,
}

impl DeckPoint {
    /// The place on the deck `side` times as far from the middle as its edge.
    pub fn at(&self, side: f32) -> Vec3 {
        self.middle + side * Vec3::new(self.across.x, 0.0, self.across.y)
    }
}

/// How a mark is drawn, in pixels, with an sRGB colour and its alpha.
#[derive(Clone, Copy)]
pub struct Stroke {
    pub color: [f32; 4],
    /// The width of a line, or the diameter of a dot.
    pub width: f32,
    /// How wide the dark outline is on each side.
    pub outline: f32,
}

/// A line or a dot, as `RoadMark` in guides.hlsl.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RoadMark {
    from: [f32; 3],
    width: f32,
    to: [f32; 3],
    outline: f32,
    across: [[f32; 2]; 2],
    color: [f32; 4],
    /// Where it is across the deck: from -1, an edge, to 1, the other one.
    side: f32,
    /// What is left of its alpha behind the land.
    behind: f32,
    /// 1 for a dot.
    round: f32,
    unused: f32,
}

impl RoadMark {
    pub fn line([from, to]: [DeckPoint; 2], side: f32, stroke: Stroke) -> Self {
        Self {
            from: from.middle.to_array(),
            width: stroke.width,
            to: to.middle.to_array(),
            outline: stroke.outline,
            across: [from.across.to_array(), to.across.to_array()],
            color: stroke.color,
            side,
            behind: 0.2,
            round: 0.0,
            unused: 0.0,
        }
    }

    pub fn dot(at: DeckPoint, stroke: Stroke) -> Self {
        Self {
            behind: 0.3,
            round: 1.0,
            ..Self::line([at; 2], 0.0, stroke)
        }
    }
}

/// The marks of one frame in flight. The buffer grows with them.
#[derive(Default)]
pub(super) struct MarkBuffer(Option<ID3D12Resource>);

impl MarkBuffer {
    /// Not while the GPU still reads the ones from before.
    unsafe fn fill(&mut self, device: &ID3D12Device, marks: &[RoadMark]) -> Result<u64> {
        let bytes = size_of_val(marks) as u64;
        if (self.0.as_ref()).is_none_or(|buffer| buffer.GetDesc().Width < bytes) {
            self.0 = Some(buffer(
                device,
                bytes.next_power_of_two().max(1 << 16),
                D3D12_HEAP_TYPE_UPLOAD,
                D3D12_RESOURCE_STATE_GENERIC_READ,
            )?);
        }
        let buffer = self.0.as_ref().expect("it was made above");
        upload(buffer, marks)?;
        Ok(buffer.GetGPUVirtualAddress())
    }
}

impl World {
    /// Draws `marks`, each over those before it, over the picture of the view, which the
    /// output has just written. The frame must have kept the depth of its ground.
    pub(super) unsafe fn record_road_marks(
        &mut self,
        gpu: &Shared,
        i: usize,
        display: Display,
        marks: &[RoadMark],
    ) -> Result<()> {
        if marks.is_empty() {
            return Ok(());
        }
        let _zone = gpu.timing.zone(&gpu.list, "Road marks");
        let address = self.slots[i].marks.fill(&gpu.device, marks)?;
        let Targets { picture, .. } = self.targets.as_ref().unwrap();
        let list = &gpu.list;
        list.OMSetRenderTargets(1, Some(&self.rtv.cpu(VIEW_RTV)), false, None);
        gpu.viewport(picture[0], picture[1]);
        list.SetPipelineState(if display.hdr {
            &gpu.pipes.road_marks_hdr
        } else {
            &gpu.pipes.road_marks_sdr
        });
        let gain = display.interface_gain();
        list.SetGraphicsRoot32BitConstant(PASS_CONSTANT_ROOT, gain.to_bits(), 0);
        list.SetGraphicsRootDescriptorTable(2, self.srv.gpu(GROUND_DEPTH_SRV));
        list.SetGraphicsRootShaderResourceView(ROAD_SECTIONS_ROOT, address);
        self.scene.terrain.bind(list);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        drew();
        list.DrawInstanced(6, marks.len() as u32, 0, 0);
        Ok(())
    }
}

const _: () = assert!(size_of::<RoadMark>() == 80);
