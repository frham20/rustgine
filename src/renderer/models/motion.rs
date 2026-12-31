//! The motion of the models, for the upscaling: the copies that moved since the last
//! frame are drawn again with their places of both frames.

use super::{batches::Placement, Models};
use crate::{
    ecs::id::ModelId,
    gpu::{buffer, drew, upload},
    pipeline::ModelFaces,
    renderer::{
        layout::BUFFER_COUNT,
        upscaler::{MOVER_ROOT, PLACES_ROOT},
    },
    scene::ModelInstance,
};
use glam::{Mat4, Vec3};
use std::mem::size_of_val;
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R32_UINT},
};

/// A copy that goes farther than this from one frame to the next is another one that took
/// its place in the list.
const JUMP_M: f32 = 10.0;

#[derive(Default)]
pub(super) struct History {
    before: Vec<ModelInstance>,
    places: [Option<ID3D12Resource>; BUFFER_COUNT],
    /// Scratch of `draw_motion`, kept from one frame to the next for its room.
    frame: Scratch,
}

#[derive(Default)]
struct Scratch {
    /// The instances of this frame and of the last, by model, then in their order.
    now: Vec<(ModelId, u32)>,
    before: Vec<(ModelId, u32)>,
    places: Vec<Placement>,
    movers: Vec<Mover>,
}

/// Lists `instances` by model, then in their order.
fn by_model(instances: &[ModelInstance], order: &mut Vec<(ModelId, u32)>) {
    order.clear();
    let models = instances.iter().map(|instance| instance.model);
    order.extend(models.zip(0..));
    // An unstable sort asks the heap for nothing.
    order.sort_unstable();
}

/// A copy that moved: where its places are in the buffer, and what to draw.
struct Mover {
    model: ModelId,
    level: usize,
    /// The first of its places of this frame; those of the last one follow, `count` later.
    first: u32,
    count: u32,
    posed: bool,
}

fn rows(place: Mat4) -> Placement {
    [0, 1, 2].map(|row| place.row(row).to_array())
}

/// The pose of a copy, if it has one that fits the `bones` of its model.
fn pose(instance: &ModelInstance, bones: usize) -> Option<&[Mat4]> {
    let pose = instance.pose.as_deref();
    pose.filter(|pose| bones > 0 && pose.len() == bones + 1)
}

/// Adds what places a copy: its matrix, or one for itself and one for each bone.
fn place(instance: &ModelInstance, bones: usize, places: &mut Vec<Placement>) {
    match pose(instance, bones) {
        Some(pose) => places.extend(pose.iter().map(|&moved| rows(instance.world * moved))),
        None => places.push(rows(instance.world)),
    }
}

impl Models {
    /// Records the motion of the copies that moved since the last call, with `pipelines`
    /// for those that stand by a matrix and for those that bones move. The root signature
    /// of `motion.hlsl` and its targets are bound. The scene has its depth.
    pub(in crate::renderer) unsafe fn draw_motion(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        i: usize,
        eye: Vec3,
        [rigid, posed]: [&ID3D12PipelineState; 2],
    ) -> Result<()> {
        // A copy is told apart by its model and its rank among those of the same model,
        // which keeps while the scene does.
        let mut frame = std::mem::take(&mut self.motion.frame);
        by_model(&self.instances, &mut frame.now);
        by_model(&self.motion.before, &mut frame.before);
        frame.places.clear();
        frame.movers.clear();
        let (mut model, mut first_now, mut first_before) = (None, 0, 0);
        for (at, &(id, index)) in frame.now.iter().enumerate() {
            if model != Some(id) {
                model = Some(id);
                first_now = at;
                first_before = frame.before.partition_point(|&(before, _)| before < id);
            }
            let was = frame.before.get(first_before + at - first_now);
            let Some(&(_, was)) = was.filter(|&&(before, _)| before == id) else {
                continue;
            };
            let now = &self.instances[index as usize];
            let was = &self.motion.before[was as usize];
            let moved = now.world != was.world || now.pose != was.pose;
            if !moved || now.world.w_axis.distance(was.world.w_axis) > JUMP_M {
                continue;
            }
            let Some(shape) = self.shape(now.model) else {
                continue;
            };
            let center = now.world.transform_point3(shape.center);
            let Some(level) = shape.distances.level_at(center.distance(eye), shape.levels) else {
                continue;
            };
            let count = pose(now, shape.bones).map_or(1, <[Mat4]>::len);
            if count != pose(was, shape.bones).map_or(1, <[Mat4]>::len) {
                continue;
            }
            frame.movers.push(Mover {
                model: now.model,
                level,
                first: frame.places.len() as u32,
                count: count as u32,
                posed: count > 1,
            });
            place(now, shape.bones, &mut frame.places);
            place(was, shape.bones, &mut frame.places);
        }
        self.motion.before.clear();
        self.motion.before.extend_from_slice(&self.instances);
        let Scratch { places, movers, .. } = &frame;
        if movers.is_empty() {
            self.motion.frame = frame;
            return Ok(());
        }
        let bytes = size_of_val(places.as_slice()) as u64;
        let room = &mut self.motion.places[i];
        if room
            .as_ref()
            .is_none_or(|buffer| unsafe { buffer.GetDesc() }.Width < bytes)
        {
            // The GPU has done with the last frame that read it.
            *room = Some(buffer(
                device,
                bytes.next_power_of_two().max(64 * 1024),
                D3D12_HEAP_TYPE_UPLOAD,
                D3D12_RESOURCE_STATE_GENERIC_READ,
            )?);
        }
        let Some(room) = &self.motion.places[i] else {
            return Ok(());
        };
        upload(room, places)?;
        list.SetGraphicsRootShaderResourceView(PLACES_ROOT, room.GetGPUVirtualAddress());
        for mover in movers {
            let Some(ready) = self.ready(mover.model) else {
                continue;
            };
            let Some(level) = ready.gpu.levels.get(mover.level) else {
                continue;
            };
            // A billboard and voxels are drawn far away, where they move too little to tell.
            let distant = level.parts.iter().any(|part| {
                let faces = self.worn(ready, part.material as usize, None).faces;
                matches!(faces, ModelFaces::Billboard | ModelFaces::Voxels)
            });
            if distant || (mover.posed && level.skins.is_none()) {
                continue;
            }
            list.IASetVertexBuffers(
                0,
                Some(&[D3D12_VERTEX_BUFFER_VIEW {
                    BufferLocation: level.vertices.GetGPUVirtualAddress(),
                    SizeInBytes: level.vertex_bytes,
                    StrideInBytes: size_of::<crate::models::model::Vertex>() as u32,
                }]),
            );
            if let Some(skins) = level.skins.as_ref().filter(|_| mover.posed) {
                list.IASetVertexBuffers(
                    1,
                    Some(&[D3D12_VERTEX_BUFFER_VIEW {
                        BufferLocation: skins.GetGPUVirtualAddress(),
                        SizeInBytes: level.skin_bytes,
                        StrideInBytes: size_of::<crate::models::model::Skin>() as u32,
                    }]),
                );
            }
            list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
                BufferLocation: level.indices.GetGPUVirtualAddress(),
                SizeInBytes: level.index_count * 4,
                Format: DXGI_FORMAT_R32_UINT,
            }));
            list.SetPipelineState(if mover.posed { posed } else { rigid });
            list.SetGraphicsRoot32BitConstants(
                MOVER_ROOT,
                2,
                [mover.first, mover.count].as_ptr().cast(),
                0,
            );
            // What is seen through leaves the pixels to what is behind it.
            for part in &level.parts {
                let look = self.worn(ready, part.material as usize, None);
                if !(look.transparent && self.see_through) {
                    drew();
                    list.DrawIndexedInstanced(part.count, 1, part.first, 0, 0);
                }
            }
        }
        self.motion.frame = frame;
        Ok(())
    }
}
