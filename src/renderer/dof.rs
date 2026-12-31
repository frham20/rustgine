//! The depth of field: passes over the lit scene, or over what the upscaling made of
//! it, before the bloom, as `dof.hlsl` draws them.

use super::{layout::SAMPLE_STATE, shared::Shared, targets::create_depth_view, world::World};
use crate::profiler::memory::Category;
use crate::{dof::DofSettings, gpu::*, pipeline::DOF_CONSTANTS};
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D12::*},
};

// The views that the shaders read, in the order of their registers. The last two are
// the halves of the picture, one of which is bound at a time.
const COLOR: usize = 0;
const DEPTH: usize = 1;
const WATER: usize = 2;
const HALF: usize = 3;
const VIEWS: u32 = 5;
// The targets: the halves, then the picture.
const HALF_TARGET: usize = 0;
const PICTURE_TARGET: usize = 2;

/// What the effect draws into, at the size of one picture, and the views that it reads.
pub(super) struct DofTargets {
    views: Descriptors,
    targets: Descriptors,
    half: [ID3D12Resource; 2],
    half_size: [u32; 2],
}

impl DofTargets {
    /// Over a picture of `size` pixels, with the depth and the water of its scene, which
    /// are smaller when it is upscaled.
    pub(super) unsafe fn new(
        device: &ID3D12Device,
        picture: &ID3D12Resource,
        depth: &ID3D12Resource,
        water: &ID3D12Resource,
        size: [u32; 2],
    ) -> Result<Self> {
        let views = Descriptors::new(device, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, VIEWS)?;
        let targets = Descriptors::new(device, D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 3)?;
        let half_size = size.map(|side| side.div_ceil(2));
        let [width, height] = half_size;
        let target = || {
            resource(
                device,
                D3D12_HEAP_TYPE_DEFAULT,
                &texture(
                    width,
                    height,
                    SCENE_FORMAT,
                    D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                ),
                SAMPLE_STATE,
                None,
            )
        };
        let half = [target()?, target()?];
        for target in &half {
            label(target, "Depth of field, at half size", Category::Targets);
        }
        device.CreateShaderResourceView(picture, None, views.cpu(COLOR));
        device.CreateRenderTargetView(picture, None, targets.cpu(PICTURE_TARGET));
        create_depth_view(device, depth, views.cpu(DEPTH));
        device.CreateShaderResourceView(water, None, views.cpu(WATER));
        for (i, half) in half.iter().enumerate() {
            device.CreateShaderResourceView(half, None, views.cpu(HALF + i));
            device.CreateRenderTargetView(half, None, targets.cpu(HALF_TARGET + i));
        }
        Ok(Self {
            views,
            targets,
            half,
            half_size,
        })
    }
}

/// The constants of `dof.hlsl`, in its order.
#[repr(C)]
struct Constants {
    scene_size: [f32; 2],
    depth_size: [f32; 2],
    near_plane: f32,
    near_limit: f32,
    far_limit: f32,
    ramp: f32,
    max_radius: f32,
    blades: f32,
    rotation: f32,
    rings: u32,
    water: u32,
    /// The shift of the depth and of the water, in their pixels.
    jitter: [f32; 2],
}

const _: () = assert!(size_of::<Constants>() == DOF_CONSTANTS as usize * 4);

impl Constants {
    fn new(settings: &DofSettings, [picture, scene]: [[u32; 2]; 2], near: f32) -> Self {
        let [size, depth_size] = [picture, scene].map(|sides| sides.map(|side| side as f32));
        Self {
            scene_size: size,
            depth_size,
            near_plane: near,
            near_limit: settings.near_distance,
            far_limit: settings.far_distance,
            ramp: 1.0 + settings.transition / 100.0,
            max_radius: settings.blur / 100.0 * size[1],
            blades: settings.aperture.blades() as f32,
            rotation: settings.rotation.to_radians(),
            rings: settings.quality.rings(),
            water: 0,
            jitter: [0.0; 2],
        }
    }
}

impl World {
    /// Blurs what is out of focus in the picture that was just drawn, or upscaled, by
    /// its distance. Leaves the root signature and the heap of the effect bound.
    pub(super) unsafe fn depth_of_field_passes(&mut self, gpu: &Shared, near: f32) -> Result<()> {
        let water = self.scene.scenery.has_water();
        let targets = self.targets.as_mut().unwrap();
        let (size, scene) = (targets.picture, targets.size);
        let (picture, jitter) = match &self.upscaling {
            Some(upscaling) => (&upscaling.output, upscaling.jitter),
            None => (&targets.color, [0.0; 2]),
        };
        if targets.dof.is_none() {
            targets.dof = Some(DofTargets::new(
                &gpu.device,
                picture,
                &targets.depth,
                &targets.water,
                size,
            )?);
        }
        let dof = targets.dof.as_mut().unwrap();
        let settings = &gpu.dof;
        let mut constants = Constants::new(settings, [size, scene], near);
        constants.water = water.into();
        constants.jitter = jitter;
        let list = &gpu.list;
        let pipes = &gpu.pipes.dof;
        let depth_written = D3D12_RESOURCE_STATE_DEPTH_WRITE;
        transition(list, &targets.depth, depth_written, SAMPLE_STATE);
        list.SetGraphicsRootSignature(&pipes.root);
        list.SetDescriptorHeaps(&[Some(dof.views.heap.clone())]);
        list.SetGraphicsRoot32BitConstants(
            0,
            DOF_CONSTANTS,
            std::ptr::from_ref(&constants).cast(),
            0,
        );
        list.SetGraphicsRootDescriptorTable(1, dof.views.gpu(COLOR));
        list.SetGraphicsRootDescriptorTable(2, dof.views.gpu(HALF));
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        let draw = |resource: &ID3D12Resource,
                    target: D3D12_CPU_DESCRIPTOR_HANDLE,
                    [width, height]: [u32; 2],
                    pipeline: &ID3D12PipelineState| {
            let drawn = D3D12_RESOURCE_STATE_RENDER_TARGET;
            transition(list, resource, SAMPLE_STATE, drawn);
            list.OMSetRenderTargets(1, Some(&target), false, None);
            gpu.viewport(width, height);
            list.SetPipelineState(pipeline);
            drew();
            list.DrawInstanced(3, 1, 0, 0);
            transition(list, resource, drawn, SAMPLE_STATE);
        };
        let [half_a, half_b] = &dof.half;
        let [target_a, target_b] = [0, 1].map(|i| dof.targets.cpu(HALF_TARGET + i));
        draw(half_a, target_a, dof.half_size, &pipes.prefilter);
        list.SetGraphicsRootDescriptorTable(2, dof.views.gpu(HALF));
        draw(half_b, target_b, dof.half_size, &pipes.gather);
        list.SetGraphicsRootDescriptorTable(2, dof.views.gpu(HALF + 1));
        draw(half_a, target_a, dof.half_size, &pipes.tent);
        list.SetGraphicsRootDescriptorTable(2, dof.views.gpu(HALF));
        let target = dof.targets.cpu(PICTURE_TARGET);
        draw(picture, target, size, &pipes.composite);
        transition(list, &targets.depth, SAMPLE_STATE, depth_written);
        Ok(())
    }
}
