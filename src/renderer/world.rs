//! A map on the GPU, with all that it takes to draw it: its terrain and what grows on it,
//! its shadows and the targets of its picture. The renderer has one for the map of the
//! scene, and another for the test patch while the biome editor shows it.

use super::{
    guides,
    layout::{
        BUFFER_COUNT, CLOUD_SHADOW_RTV, CLOUD_SHADOW_SIZE, CLOUD_SHADOW_SRV, DEPTH_READ_DSV,
        HORIZON_RTV, HORIZON_SIZE, HORIZON_SRV, MOVING_SHADOW_DSV, MOVING_SHADOW_SRV, OVERLAY_SRV,
        PARTICLE_SHADOW_CLEAR, PARTICLE_SHADOW_FORMAT, PARTICLE_SHADOW_RTV, PARTICLE_SHADOW_SRV,
        REACTIVE_RTV, SAMPLE_STATE, VIEW_RTV,
    },
    map_sync::MapSync,
    models::MovingShadow,
    overlay,
    ocean::Ocean,
    particles::Particles,
    presenter::Display,
    road_marks::MarkBuffer,
    scene::RenderScene,
    shadow_cache,
    shared::Shared,
    targets::{create_cloud_targets, create_depth_views, create_shadow, Targets},
    upscaler::Upscaling,
};
use crate::{
    clouds::Drift,
    gpu::*,
    profiler::memory::Category,
    scene::{CloudPast, Frame, MOVING_SHADOW_SIZE, PARTICLE_SHADOW_SIZE, SHADOW_CASCADES},
    terrain::map::TerrainMap,
};
use std::mem::size_of;
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
};

/// What one frame in flight writes for a world.
pub(super) struct WorldSlot {
    pub(super) constants: ID3D12Resource,
    /// The same for what goes over the picture when the scene is upscaled.
    pub(super) over_constants: ID3D12Resource,
    /// The lines of the editor's guides, as the view draws them.
    pub(super) guides: ID3D12Resource,
    pub(super) marks: MarkBuffer,
}

/// The tone mapped image of a world, in the encoding of the window that shows it.
pub(super) struct ViewTarget {
    pub(super) color: ID3D12Resource,
    size: [u32; 2],
    hdr: bool,
}

pub(super) struct World {
    pub(super) rtv: Descriptors,
    pub(super) dsv: Descriptors,
    pub(super) srv: Descriptors,
    pub(super) slots: Vec<WorldSlot>,
    pub(super) targets: Option<Targets>,
    /// The upscaling of the scene, while it is on.
    pub(super) upscaling: Option<Upscaling>,
    pub(super) shadow: ID3D12Resource,
    /// The shadow map of what moves, and the box that it was last drawn with.
    pub(super) moving_shadow: ID3D12Resource,
    pub(super) moving_drawn: Option<MovingShadow>,
    pub(super) cloud_shadow: ID3D12Resource,
    /// The shadows of the particles, drawn by the frames that have casters of them.
    pub(super) particle_shadow: ID3D12Resource,
    /// The air at the horizon, which the lighting reads.
    pub(super) horizon: ID3D12Resource,
    pub(super) cloud_drift: Drift,
    /// What the last frame drew of the clouds, while the targets still hold it.
    pub(super) cloud_past: Option<CloudPast>,
    /// The view projection of the last frame that drew the depth of the targets, none
    /// while they hold nothing.
    pub(super) seen_depth: Option<[f32; 16]>,
    /// How many lights that mattered the last frame left out.
    pub(super) lights_skipped: usize,
    /// Whether the scene keeps the depth of its ground, for the marks of the roads.
    pub(super) keeps_ground: bool,
    /// The layer of the ground that the view lights up: the grass, which would hide it,
    /// is not drawn then.
    pub(super) ground_highlight: Option<u8>,
    /// Whether the depth of field applies to it: to the map, not to the test patch.
    pub(super) depth_of_field: bool,
    pub(super) shadows: shadow_cache::ShadowCache,
    pub(super) map_sync: MapSync,
    pub(super) scene: RenderScene,
    /// The image that the editor shows in a panel.
    pub(super) view: Option<ViewTarget>,
    /// The particles of the effects, made when a scene first has one.
    pub(super) particles: Option<Particles>,
    /// The waves of the open sea, made when a map first has them.
    pub(super) ocean: Option<Ocean>,
}

/// The heap of a world, which its shaders and those of the interface read.
pub(super) unsafe fn texture_heap(device: &ID3D12Device) -> Result<Descriptors> {
    Descriptors::new(
        device,
        D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
        (OVERLAY_SRV + overlay::TEXTURE_SLOTS) as u32,
    )
}

impl World {
    /// Shows `map`, with the views of its textures in `srv`. Waits for the GPU.
    pub(super) unsafe fn new(gpu: &mut Shared, srv: Descriptors, map: &TerrainMap) -> Result<Self> {
        gpu.show_textures(&srv);
        Ocean::clear_views(&gpu.device, &srv);
        let scene = gpu.run_now(|gpu, staging| {
            RenderScene::new(
                &gpu.device,
                &gpu.list,
                &gpu.pipes.root,
                gpu.scene_pipes.clone(),
                BUFFER_COUNT,
                gpu.options,
                &srv,
                staging,
                map,
            )
        })?;
        let device = &gpu.device;
        let rtv = Descriptors::new(
            device,
            D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
            REACTIVE_RTV as u32 + 1,
        )?;
        let dsv = Descriptors::new(
            device,
            D3D12_DESCRIPTOR_HEAP_TYPE_DSV,
            DEPTH_READ_DSV as u32 + 1,
        )?;
        let bytes = size_of::<Frame>()
            .next_multiple_of(D3D12_CONSTANT_BUFFER_DATA_PLACEMENT_ALIGNMENT as usize);
        let mut slots = Vec::new();
        for _ in 0..BUFFER_COUNT {
            let constants = || {
                buffer(
                    device,
                    bytes as u64,
                    D3D12_HEAP_TYPE_UPLOAD,
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                )
            };
            slots.push(WorldSlot {
                constants: constants()?,
                over_constants: constants()?,
                guides: guides::vertex_buffer(device)?,
                marks: MarkBuffer::default(),
            });
        }
        let shadow = create_shadow(device, &dsv, &srv, gpu.shadow_size, SHADOW_CASCADES)?;
        let moving_shadow = resource(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                MOVING_SHADOW_SIZE,
                MOVING_SHADOW_SIZE,
                DXGI_FORMAT_R32_TYPELESS,
                D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
            ),
            SAMPLE_STATE,
            Some(&depth_clear(SHADOW_DEPTH_CLEAR)),
        )?;
        label(&moving_shadow, "Shadows of what moves", Category::Shadows);
        create_depth_views(
            device,
            &moving_shadow,
            dsv.cpu(MOVING_SHADOW_DSV),
            srv.cpu(MOVING_SHADOW_SRV),
        );
        let cloud_shadow = resource(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                CLOUD_SHADOW_SIZE,
                CLOUD_SHADOW_SIZE,
                DXGI_FORMAT_R8_UNORM,
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ),
            SAMPLE_STATE,
            None,
        )?;
        label(&cloud_shadow, "Cloud shadows", Category::Sky);
        device.CreateRenderTargetView(&cloud_shadow, None, rtv.cpu(CLOUD_SHADOW_RTV));
        device.CreateShaderResourceView(&cloud_shadow, None, srv.cpu(CLOUD_SHADOW_SRV));
        let particle_shadow = resource(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                PARTICLE_SHADOW_SIZE,
                PARTICLE_SHADOW_SIZE,
                PARTICLE_SHADOW_FORMAT,
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ),
            SAMPLE_STATE,
            Some(&D3D12_CLEAR_VALUE {
                Format: PARTICLE_SHADOW_FORMAT,
                Anonymous: D3D12_CLEAR_VALUE_0 {
                    Color: PARTICLE_SHADOW_CLEAR,
                },
            }),
        )?;
        label(
            &particle_shadow,
            "Shadows of the particles",
            Category::Shadows,
        );
        device.CreateRenderTargetView(&particle_shadow, None, rtv.cpu(PARTICLE_SHADOW_RTV));
        device.CreateShaderResourceView(&particle_shadow, None, srv.cpu(PARTICLE_SHADOW_SRV));
        let [width, height] = HORIZON_SIZE;
        let horizon = resource(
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
        )?;
        label(&horizon, "Air at the horizon", Category::Sky);
        device.CreateRenderTargetView(&horizon, None, rtv.cpu(HORIZON_RTV));
        device.CreateShaderResourceView(&horizon, None, srv.cpu(HORIZON_SRV));
        Ok(Self {
            slots,
            targets: None,
            upscaling: None,
            shadow,
            moving_shadow,
            moving_drawn: None,
            cloud_shadow,
            particle_shadow,
            horizon,
            cloud_drift: Drift::default(),
            cloud_past: None,
            seen_depth: None,
            lights_skipped: 0,
            keeps_ground: false,
            ground_highlight: None,
            depth_of_field: false,
            shadows: shadow_cache::ShadowCache::new(),
            map_sync: MapSync::new(device)?,
            scene,
            view: None,
            particles: None,
            ocean: None,
            rtv,
            dsv,
            srv,
        })
    }

    /// Makes the targets of the scene, and its upscaling, match a picture of `size`.
    pub(super) unsafe fn fit_targets(&mut self, gpu: &mut Shared, size: [u32; 2]) -> Result<()> {
        let upscaled = gpu.upscaled_from(size);
        let render = upscaled.unwrap_or(size);
        let upscaling = (self.upscaling.as_ref()).map(|upscaling| upscaling.render);
        if self
            .targets
            .as_ref()
            .is_some_and(|targets| targets.size == render && targets.picture == size)
            && upscaling == upscaled
        {
            return Ok(());
        }
        // The old ones may still be in use by the GPU.
        gpu.idle()?;
        self.upscaling = None;
        self.targets = None;
        self.cloud_past = None;
        self.seen_depth = None;
        self.targets = Some(Targets::new(
            &gpu.device,
            &self.rtv,
            &self.dsv,
            &self.srv,
            render,
            size,
            gpu.cloud_quality.resolution_divisor,
        )?);
        if let (Some(render), Some(upscaler)) = (upscaled, &gpu.upscaler) {
            match Upscaling::new(
                upscaler,
                &self.rtv,
                &self.dsv,
                &self.srv,
                &gpu.device,
                render,
                size,
            ) {
                Ok(upscaling) => {
                    println!(
                        "FSR {}: {} x {} into {} x {}.",
                        upscaling.version(),
                        render[0],
                        render[1],
                        size[0],
                        size[1]
                    );
                    self.upscaling = Some(upscaling);
                }
                Err(error) => {
                    // Without it, the scene is drawn at the size of the picture.
                    gpu.drop_upscaler(error);
                    return self.fit_targets(gpu, size);
                }
            }
        }
        Ok(())
    }

    /// Makes the image and the targets of the scene match `size` and the window that shows
    /// them. Returns the image if it is another one.
    pub(super) unsafe fn fit_view(
        &mut self,
        gpu: &mut Shared,
        size: [u32; 2],
        display: Display,
    ) -> Result<Option<&ID3D12Resource>> {
        self.fit_targets(gpu, size)?;
        if self
            .view
            .as_ref()
            .is_some_and(|view| view.size == size && view.hdr == display.hdr)
        {
            return Ok(None);
        }
        gpu.idle()?;
        let color = resource(
            &gpu.device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                size[0],
                size[1],
                display.format(),
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ),
            SAMPLE_STATE,
            None,
        )?;
        label(&color, "Picture of the view", Category::Targets);
        gpu.device
            .CreateRenderTargetView(&color, None, self.rtv.cpu(VIEW_RTV));
        let view = self.view.insert(ViewTarget {
            color,
            size,
            hdr: display.hdr,
        });
        Ok(Some(&view.color))
    }

    /// Takes the resolution of the clouds. The GPU must be idle.
    pub(super) unsafe fn resize_clouds(&mut self, gpu: &Shared, divisor: u32) -> Result<()> {
        self.cloud_past = None;
        if let Some(targets) = &mut self.targets {
            targets.clouds =
                create_cloud_targets(&gpu.device, &self.rtv, &self.srv, targets.size, divisor)?;
        }
        Ok(())
    }

    /// Takes the size of the shadow map. The GPU must be idle.
    pub(super) unsafe fn resize_shadow(&mut self, gpu: &Shared, size: u32) -> Result<()> {
        self.shadow = create_shadow(&gpu.device, &self.dsv, &self.srv, size, SHADOW_CASCADES)?;
        self.shadows.redraw();
        Ok(())
    }
}

/// A world, for what changes the map that it shows.
pub struct Stage<'a> {
    pub(super) gpu: &'a mut Shared,
    pub(super) world: &'a mut World,
}
