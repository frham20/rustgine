//! What the worlds of the renderer have in common: the device, the frames in flight, the
//! pipelines, the pictures of the ground, and the settings.

use super::{
    cloud_noise,
    layout::{BUFFER_COUNT, CLOUD_NOISE_SRV, DETAIL_SLOPES_SRV, TERRAIN_TEXTURES_SRV},
    map_sync::Growth,
    terrain_textures,
    upscaler::Upscaler,
    DEFAULT_SHADOW_SIZE,
};
use crate::{
    clouds::CloudSettings,
    dof::DofSettings,
    gpu::{Descriptors, Timeline},
    pipeline::{Pipelines, ScenePipelines},
    scene::{CloudQuality, Effects, GodRaySettings, LookSettings, SceneOptions, WaterSettings},
    terrain::quadtree::Lod,
    upscale::{UpscaleMode, UpscaleSettings},
};
use windows::{
    core::{Interface, Result},
    Win32::{Foundation::RECT, Graphics::Direct3D12::*},
};

/// What one frame in flight uses, whatever it draws.
pub(super) struct FrameSlot {
    pub(super) allocator: ID3D12CommandAllocator,
    pub(super) fence_value: u64,
    /// The triangles over the views, one buffer for each window.
    pub(super) meshes: [Option<ID3D12Resource>; 2],
    pub(super) staging: Vec<ID3D12Resource>,
}

struct GroundTextures {
    terrain: ID3D12Resource,
    detail_slopes: ID3D12Resource,
    cloud_noise: ID3D12Resource,
}

pub(super) struct Shared {
    pub(super) device: ID3D12Device,
    pub(super) queue: ID3D12CommandQueue,
    pub(super) list: ID3D12GraphicsCommandList,
    pub(super) timeline: Timeline,
    pub(super) slots: Vec<FrameSlot>,
    pub(super) pipes: Pipelines,
    pub(super) scene_pipes: ScenePipelines,
    pub(super) options: SceneOptions,
    /// The trees that were grown for the biomes of the worlds.
    pub(super) growth: Growth,
    pub(super) cloud_quality: CloudQuality,
    pub(super) god_rays: GodRaySettings,
    pub(super) effects: Effects,
    pub(super) clouds: CloudSettings,
    pub(super) water: WaterSettings,
    pub(super) look: LookSettings,
    pub(super) dof: DofSettings,
    pub(super) shadow_size: u32,
    /// How many of its own quads a level of the ground reaches from the camera.
    pub(super) terrain_detail: u32,
    pub(super) upscale: UpscaleSettings,
    /// FSR, unless it could not be had: `upscaler_missing` then says why.
    pub(super) upscaler: Option<Upscaler>,
    pub(super) upscaler_missing: String,
    textures: GroundTextures,
}

impl Shared {
    /// Uploads the pictures through a list of its own, and waits for them. `heap` receives
    /// their views, as `show_textures` would write them.
    pub(super) unsafe fn new(
        device: ID3D12Device,
        queue: ID3D12CommandQueue,
        (pipes, scene_pipes): (Pipelines, ScenePipelines),
        options: SceneOptions,
        heap: &Descriptors,
    ) -> Result<Self> {
        let mut slots = Vec::new();
        for _ in 0..BUFFER_COUNT {
            slots.push(FrameSlot {
                allocator: device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?,
                fence_value: 0,
                meshes: [None, None],
                staging: Vec::new(),
            });
        }
        let list: ID3D12GraphicsCommandList = device.CreateCommandList(
            0,
            D3D12_COMMAND_LIST_TYPE_DIRECT,
            &slots[0].allocator,
            None,
        )?;
        let mut staging = Vec::new();
        let textures = GroundTextures {
            cloud_noise: cloud_noise::load(
                &device,
                &list,
                heap.cpu(CLOUD_NOISE_SRV),
                &mut staging,
            )?,
            terrain: terrain_textures::load(
                &device,
                &list,
                heap.cpu(TERRAIN_TEXTURES_SRV),
                &mut staging,
                terrain_textures::ALBEDO,
            )?,
            detail_slopes: terrain_textures::load(
                &device,
                &list,
                heap.cpu(DETAIL_SLOPES_SRV),
                &mut staging,
                terrain_textures::DETAIL_SLOPES,
            )?,
        };
        list.Close()?;
        let mut timeline = Timeline::new(&device)?;
        queue.ExecuteCommandLists(&[Some(list.cast()?)]);
        let uploaded = timeline.signal(&queue)?;
        timeline.wait(uploaded)?;
        let (upscaler, upscaler_missing) = match Upscaler::new(&device) {
            Ok(upscaler) => (Some(upscaler), String::new()),
            Err(error) => (None, error),
        };
        let upscale = UpscaleSettings::from_env();
        if upscale.mode != UpscaleMode::Off && upscaler.is_none() {
            eprintln!("No upscaling: {upscaler_missing}.");
        }
        Ok(Self {
            upscale,
            upscaler,
            upscaler_missing,
            device,
            queue,
            list,
            timeline,
            slots,
            pipes,
            scene_pipes,
            options,
            growth: Growth::default(),
            cloud_quality: CloudQuality::default(),
            god_rays: GodRaySettings::default(),
            effects: Effects::default(),
            clouds: CloudSettings::default(),
            water: WaterSettings::default(),
            look: LookSettings::default(),
            dof: DofSettings::from_env(),
            shadow_size: DEFAULT_SHADOW_SIZE,
            terrain_detail: Lod::DEFAULT_DETAIL,
            textures,
        })
    }

    /// Writes the views of the pictures of the ground and of the clouds into the heap of a
    /// world.
    pub(super) unsafe fn show_textures(&self, heap: &Descriptors) {
        for (texture, slot) in [
            (&self.textures.cloud_noise, CLOUD_NOISE_SRV),
            (&self.textures.terrain, TERRAIN_TEXTURES_SRV),
            (&self.textures.detail_slopes, DETAIL_SLOPES_SRV),
        ] {
            self.device
                .CreateShaderResourceView(texture, None, heap.cpu(slot));
        }
    }

    /// The size at which the scene of a picture of `picture` pixels is drawn, if it is
    /// upscaled.
    pub(super) fn upscaled_from(&self, picture: [u32; 2]) -> Option<[u32; 2]> {
        (self.upscaler.is_some() && self.upscale.mode != UpscaleMode::Off)
            .then(|| self.upscale.mode.render_size(picture))
    }

    /// Goes on without FSR, which failed.
    pub(super) fn drop_upscaler(&mut self, error: String) {
        eprintln!("No upscaling: {error}.");
        self.upscaler = None;
        self.upscaler_missing = error;
    }

    /// Waits until the GPU has nothing left to do.
    pub(super) unsafe fn idle(&mut self) -> Result<()> {
        let value = self.timeline.signal(&self.queue)?;
        self.timeline.wait(value)
    }

    /// Records commands outside a frame, then submits them and waits for the GPU.
    pub(super) unsafe fn run_now<T>(
        &mut self,
        record: impl FnOnce(&Self, &mut Vec<ID3D12Resource>) -> Result<T>,
    ) -> Result<T> {
        self.idle()?;
        let allocator = &self.slots[0].allocator;
        allocator.Reset()?;
        self.list.Reset(allocator, None)?;
        let mut staging = Vec::new();
        let result = record(self, &mut staging);
        self.list.Close()?;
        let result = result?;
        self.queue.ExecuteCommandLists(&[Some(self.list.cast()?)]);
        self.idle()?;
        Ok(result)
    }

    pub(super) unsafe fn viewport(&self, width: u32, height: u32) {
        self.list.RSSetViewports(&[D3D12_VIEWPORT {
            Width: width as f32,
            Height: height as f32,
            MaxDepth: 1.0,
            ..Default::default()
        }]);
        self.list.RSSetScissorRects(&[RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        }]);
    }
}
