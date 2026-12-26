//! The depth of field: passes over the lit scene, or over what the upscaling made of
//! it, before the bloom, as `dof.hlsl` draws them.

use super::{layout::SAMPLE_STATE, shared::Shared, targets::create_depth_view, world::World};
use crate::{dof::DofSettings, gpu::*, pipeline::DOF_CONSTANTS};
use std::time::Instant;
use windows::{
    core::Result,
    Win32::Graphics::{
        Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D12::*, Dxgi::Common::*,
    },
};

const FOCUS_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R32_FLOAT;
/// How fast the autofocus goes to what it finds, per second.
const FOCUS_SPEED: f32 = 8.0;
/// One over the distance that the autofocus starts from, should it find the sky first.
const FIRST_FOCUS: [f32; 4] = [0.01, 0.0, 0.0, 0.0];

// The views that the shaders read, in the order of their registers. The last two are
// the halves of the picture, one of which is bound at a time.
const COLOR: usize = 0;
const DEPTH: usize = 1;
const WATER: usize = 2;
const FOCUS: usize = 3;
const HALF: usize = 4;
const VIEWS: u32 = 6;
// The targets: the focus, the halves, then the picture.
const FOCUS_TARGET: usize = 0;
const HALF_TARGET: usize = 1;
const PICTURE_TARGET: usize = 3;

/// What the effect draws into, at the size of one picture, and the views that it reads.
pub(super) struct DofTargets {
    views: Descriptors,
    targets: Descriptors,
    /// One over the distance that the autofocus is at.
    focus: ID3D12Resource,
    half: [ID3D12Resource; 2],
    half_size: [u32; 2],
    /// When the autofocus last moved, none before it first did.
    focused: Option<Instant>,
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
        let targets = Descriptors::new(device, D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 4)?;
        let target = |width, height, format, clear: Option<&D3D12_CLEAR_VALUE>| {
            resource(
                device,
                D3D12_HEAP_TYPE_DEFAULT,
                &texture(
                    width,
                    height,
                    format,
                    D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                ),
                SAMPLE_STATE,
                clear,
            )
        };
        let focus = target(
            1,
            1,
            FOCUS_FORMAT,
            Some(&D3D12_CLEAR_VALUE {
                Format: FOCUS_FORMAT,
                Anonymous: D3D12_CLEAR_VALUE_0 { Color: FIRST_FOCUS },
            }),
        )?;
        let half_size = size.map(|side| side.div_ceil(2));
        let [width, height] = half_size;
        let half = [
            target(width, height, SCENE_FORMAT, None)?,
            target(width, height, SCENE_FORMAT, None)?,
        ];
        device.CreateShaderResourceView(picture, None, views.cpu(COLOR));
        device.CreateRenderTargetView(picture, None, targets.cpu(PICTURE_TARGET));
        create_depth_view(device, depth, views.cpu(DEPTH));
        device.CreateShaderResourceView(water, None, views.cpu(WATER));
        device.CreateShaderResourceView(&focus, None, views.cpu(FOCUS));
        device.CreateRenderTargetView(&focus, None, targets.cpu(FOCUS_TARGET));
        for (i, half) in half.iter().enumerate() {
            device.CreateShaderResourceView(half, None, views.cpu(HALF + i));
            device.CreateRenderTargetView(half, None, targets.cpu(HALF_TARGET + i));
        }
        Ok(Self {
            views,
            targets,
            focus,
            half,
            half_size,
            focused: None,
        })
    }
}

/// The constants of `dof.hlsl`, in its order.
#[repr(C)]
struct Constants {
    scene_size: [f32; 2],
    depth_size: [f32; 2],
    near_plane: f32,
    focus: f32,
    sharp_zone: f32,
    max_radius: f32,
    blades: f32,
    rotation: f32,
    rings: u32,
    water: u32,
    adapt: f32,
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
            focus: if settings.autofocus {
                -1.0
            } else {
                1.0 / settings.focus_distance
            },
            sharp_zone: settings.sharp_zone / 100.0,
            max_radius: settings.blur / 100.0 * size[1],
            blades: settings.aperture.blades() as f32,
            rotation: settings.rotation.to_radians(),
            rings: settings.quality.rings(),
            water: 0,
            adapt: 1.0,
            jitter: [0.0; 2],
        }
    }
}

impl World {
    /// Blurs the picture that was just drawn, or upscaled, by its distance from the
    /// focus. Leaves the root signature and the heap of the effect bound.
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
        // A first focus is taken at once, and the next ones are moved to.
        let first = settings.autofocus && dof.focused.is_none();
        if settings.autofocus {
            let now = Instant::now();
            if let Some(before) = dof.focused.replace(now) {
                let passed = now.duration_since(before).as_secs_f32();
                constants.adapt = 1.0 - (-FOCUS_SPEED * passed).exp();
            }
        }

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
            list.DrawInstanced(3, 1, 0, 0);
            transition(list, resource, drawn, SAMPLE_STATE);
        };
        if settings.autofocus {
            let target = dof.targets.cpu(FOCUS_TARGET);
            if first {
                let drawn = D3D12_RESOURCE_STATE_RENDER_TARGET;
                transition(list, &dof.focus, SAMPLE_STATE, drawn);
                list.ClearRenderTargetView(target, &FIRST_FOCUS, None);
                transition(list, &dof.focus, drawn, SAMPLE_STATE);
            }
            draw(&dof.focus, target, [1, 1], &pipes.focus);
        }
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
