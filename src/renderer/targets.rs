//! The render targets of the scene and the views onto them.

use super::{
    dof::DofTargets,
    layout::{
        BLOOM_LEVELS, BLOOM_RTV, BLOOM_SRV, CLOUD_DISTANCE_RTV, CLOUD_FRESH_RTV, CLOUD_LIMIT_RTV,
        CLOUD_PAST_SRV, CLOUD_RTV, CLOUD_SRV, COLOR_COPY_SRV, COLOR_RTV, COLOR_SRV, DEPTH_DSV,
        DEPTH_READ_DSV, DEPTH_SRV, GBUFFER_RTV, GBUFFER_SRV, GOD_RAYS_DIVISOR, GOD_RAYS_RTV,
        GOD_RAYS_SRV, GROUND_DEPTH_SRV, REACTIVE_RTV, SAMPLE_STATE, SHADOW_DSV, SHADOW_SRV,
        SEA_DSV, SEA_RTV, WATER_RTV, WATER_SRV,
    },
    transparency::{self, GlassTargets},
    WIREFRAME_BACKGROUND,
};
use crate::{
    gpu::*,
    pipeline::REACTIVE_FORMAT, profiler::memory::Category, scene::TransparencyQuality,
};
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
};

pub(super) struct Targets {
    /// Size of the scene, which in the editor is smaller than the window.
    pub(super) size: [u32; 2],
    /// Size of the picture that is made of it: larger when the scene is upscaled.
    pub(super) picture: [u32; 2],
    pub(super) clouds: CloudTargets,
    /// The beams of sunlight, before they are laid over the scene.
    pub(super) god_rays: ID3D12Resource,
    pub(super) color: ID3D12Resource,
    pub(super) color_copy: ID3D12Resource,
    pub(super) water: ID3D12Resource,
    pub(super) gbuffer: Vec<ID3D12Resource>,
    pub(super) depth: ID3D12Resource,
    /// The depth of the land and of the roads alone. Made the first time that it is asked for.
    ground_depth: Option<ID3D12Resource>,
    /// What the sea with its waves is drawn into besides the water surface. Made the first
    /// time that it is drawn.
    pub(super) sea: Option<SeaTargets>,
    /// What the depth of field draws into. Made the first time that it is asked for.
    pub(super) dof: Option<DofTargets>,
    /// What the transparent surfaces are drawn into. Made the first time that one is seen.
    pub(super) glass: Option<GlassTargets>,
    /// What the upscaling takes from the new frame: where the transparent surfaces and
    /// the particles are, which it has no motion of. Made when one of them first needs it.
    pub(super) reactive: Option<ID3D12Resource>,
    pub(super) bloom: ID3D12Resource,
    /// The size of each level of the bloom.
    pub(super) bloom_sizes: Vec<[u32; 2]>,
}

/// A chain of ever smaller copies of the scene, for the bloom.
unsafe fn create_bloom_target(
    device: &ID3D12Device,
    rtv: &Descriptors,
    srv: &Descriptors,
    [width, height]: [u32; 2],
) -> Result<(ID3D12Resource, Vec<[u32; 2]>)> {
    let first = [(width / 2).max(1), (height / 2).max(1)];
    let levels = (first[0].min(first[1]).ilog2() as usize + 1).min(BLOOM_LEVELS);
    let sizes: Vec<[u32; 2]> = (0..levels)
        .map(|level| first.map(|side| (side >> level).max(1)))
        .collect();
    let mut desc = texture(
        first[0],
        first[1],
        SCENE_FORMAT,
        D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
    );
    desc.MipLevels = levels as u16;
    let bloom = resource(device, D3D12_HEAP_TYPE_DEFAULT, &desc, SAMPLE_STATE, None)?;
    label(&bloom, "Bloom chain", Category::Targets);
    for level in 0..levels {
        let target = D3D12_RENDER_TARGET_VIEW_DESC {
            Format: SCENE_FORMAT,
            ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2D,
            Anonymous: D3D12_RENDER_TARGET_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_RTV {
                    MipSlice: level as u32,
                    PlaneSlice: 0,
                },
            },
        };
        device.CreateRenderTargetView(&bloom, Some(&target), rtv.cpu(BLOOM_RTV + level));
        let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: SCENE_FORMAT,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MostDetailedMip: level as u32,
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        };
        device.CreateShaderResourceView(&bloom, Some(&view), srv.cpu(BLOOM_SRV + level));
    }
    Ok((bloom, sizes))
}

/// The clouds of a view, at a fraction of its size, and what lets a frame march one
/// texel of them in four.
pub(super) struct CloudTargets {
    /// What the frame shows, and how far the march of each texel went.
    pub(super) color: ID3D12Resource,
    pub(super) limits: ID3D12Resource,
    /// The same of the last frame.
    pub(super) past: ID3D12Resource,
    pub(super) past_limits: ID3D12Resource,
    /// The texels that the frame marches, at half the size, and how far what they
    /// see lies.
    pub(super) fresh: ID3D12Resource,
    pub(super) fresh_distances: ID3D12Resource,
}

/// What the sea with its waves writes besides the water surface.
pub(super) struct SeaTargets {
    /// What the waves moved since the last frame and how rough they are, as `seaMotion`.
    pub(super) moved: ID3D12Resource,
    /// The depth that the sea is drawn against: that of the scene, then its own, so that
    /// a wave hides what lies behind it.
    pub(super) depth: ID3D12Resource,
}

/// The view of what the sea wrote, after that of the water surface: empty without one.
unsafe fn sea_view(device: &ID3D12Device, srv: &Descriptors, moved: Option<&ID3D12Resource>) {
    let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: SEA_FORMAT,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MipLevels: 1,
                ..Default::default()
            },
        },
    };
    device.CreateShaderResourceView(moved, Some(&view), srv.cpu(WATER_SRV + 1));
}

pub(super) unsafe fn create_cloud_targets(
    device: &ID3D12Device,
    rtv: &Descriptors,
    srv: &Descriptors,
    [width, height]: [u32; 2],
    divisor: u32,
) -> Result<CloudTargets> {
    let size = [width, height].map(|side| side.div_ceil(divisor));
    let target = |[width, height]: [u32; 2], format| {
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
            None,
        )
    };
    let clouds = CloudTargets {
        color: target(size, SCENE_FORMAT)?,
        limits: target(size, CLOUD_LIMIT_FORMAT)?,
        past: target(size, SCENE_FORMAT)?,
        past_limits: target(size, CLOUD_LIMIT_FORMAT)?,
        fresh: target(size.map(|side| side.div_ceil(2)), SCENE_FORMAT)?,
        fresh_distances: target(size.map(|side| side.div_ceil(2)), CLOUD_DISTANCE_FORMAT)?,
    };
    device.CreateRenderTargetView(&clouds.color, None, rtv.cpu(CLOUD_RTV));
    device.CreateRenderTargetView(&clouds.limits, None, rtv.cpu(CLOUD_LIMIT_RTV));
    device.CreateRenderTargetView(&clouds.fresh, None, rtv.cpu(CLOUD_FRESH_RTV));
    device.CreateRenderTargetView(&clouds.fresh_distances, None, rtv.cpu(CLOUD_DISTANCE_RTV));
    device.CreateShaderResourceView(&clouds.color, None, srv.cpu(CLOUD_SRV));
    // The table of `CLOUD_HISTORY_ROOT`.
    let history = [
        &clouds.past,
        &clouds.past_limits,
        &clouds.fresh,
        &clouds.fresh_distances,
    ];
    for (i, texture) in history.into_iter().enumerate() {
        device.CreateShaderResourceView(texture, None, srv.cpu(CLOUD_PAST_SRV + i));
    }
    Ok(clouds)
}

impl Targets {
    pub(super) unsafe fn new(
        device: &ID3D12Device,
        rtv: &Descriptors,
        dsv: &Descriptors,
        srv: &Descriptors,
        [width, height]: [u32; 2],
        picture: [u32; 2],
        cloud_divisor: u32,
    ) -> Result<Self> {
        let clear = D3D12_CLEAR_VALUE {
            Format: SCENE_FORMAT,
            Anonymous: D3D12_CLEAR_VALUE_0 {
                Color: WIREFRAME_BACKGROUND,
            },
        };
        let color = resource(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                width,
                height,
                SCENE_FORMAT,
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ),
            SAMPLE_STATE,
            Some(&clear),
        )?;
        label(&color, "Scene colour", Category::Targets);
        device.CreateRenderTargetView(&color, None, rtv.cpu(COLOR_RTV));
        device.CreateShaderResourceView(&color, None, srv.cpu(COLOR_SRV));
        let color_copy = resource(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(width, height, SCENE_FORMAT, D3D12_RESOURCE_FLAG_NONE),
            SAMPLE_STATE,
            None,
        )?;
        label(&color_copy, "Copy of the scene colour", Category::Targets);
        device.CreateShaderResourceView(&color_copy, None, srv.cpu(COLOR_COPY_SRV));
        let water = resource(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                width,
                height,
                WATER_FORMAT,
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ),
            SAMPLE_STATE,
            Some(&D3D12_CLEAR_VALUE {
                Format: WATER_FORMAT,
                Anonymous: D3D12_CLEAR_VALUE_0 { Color: [0.0; 4] },
            }),
        )?;
        label(&water, "Water surface", Category::Targets);
        device.CreateRenderTargetView(&water, None, rtv.cpu(WATER_RTV));
        device.CreateShaderResourceView(&water, None, srv.cpu(WATER_SRV));
        sea_view(device, srv, None);
        let clouds = create_cloud_targets(device, rtv, srv, [width, height], cloud_divisor)?;
        let god_rays = resource(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                width.div_ceil(GOD_RAYS_DIVISOR),
                height.div_ceil(GOD_RAYS_DIVISOR),
                SCENE_FORMAT,
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ),
            SAMPLE_STATE,
            None,
        )?;
        label(&god_rays, "God rays", Category::Targets);
        device.CreateRenderTargetView(&god_rays, None, rtv.cpu(GOD_RAYS_RTV));
        device.CreateShaderResourceView(&god_rays, None, srv.cpu(GOD_RAYS_SRV));
        let mut gbuffer = Vec::with_capacity(GBUFFER_FORMATS.len());
        for (i, format) in GBUFFER_FORMATS.into_iter().enumerate() {
            let attachment = resource(
                device,
                D3D12_HEAP_TYPE_DEFAULT,
                &texture(
                    width,
                    height,
                    format,
                    D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                ),
                SAMPLE_STATE,
                Some(&D3D12_CLEAR_VALUE {
                    Format: format,
                    Anonymous: D3D12_CLEAR_VALUE_0 { Color: [0.0; 4] },
                }),
            )?;
            label(
                &attachment,
                ["G-buffer albedo", "G-buffer normals"][i],
                Category::Targets,
            );
            device.CreateRenderTargetView(&attachment, None, rtv.cpu(GBUFFER_RTV + i));
            device.CreateShaderResourceView(&attachment, None, srv.cpu(GBUFFER_SRV + i));
            gbuffer.push(attachment);
        }
        let depth = resource(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                width,
                height,
                DXGI_FORMAT_R32_TYPELESS,
                D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
            ),
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            Some(&depth_clear(CAMERA_DEPTH_CLEAR)),
        )?;
        label(&depth, "Scene depth", Category::Targets);
        create_depth_views(device, &depth, dsv.cpu(DEPTH_DSV), srv.cpu(DEPTH_SRV));
        let read_only = D3D12_DEPTH_STENCIL_VIEW_DESC {
            Format: DEPTH_FORMAT,
            ViewDimension: D3D12_DSV_DIMENSION_TEXTURE2D,
            Flags: D3D12_DSV_FLAG_READ_ONLY_DEPTH,
            ..Default::default()
        };
        device.CreateDepthStencilView(&depth, Some(&read_only), dsv.cpu(DEPTH_READ_DSV));
        let (bloom, bloom_sizes) = create_bloom_target(device, rtv, srv, picture)?;
        Ok(Self {
            size: [width, height],
            picture,
            clouds,
            god_rays,
            color,
            color_copy,
            water,
            gbuffer,
            depth,
            ground_depth: None,
            sea: None,
            dof: None,
            glass: None,
            reactive: None,
            bloom,
            bloom_sizes,
        })
    }

    /// Makes `glass`, if there is none yet. The settings of the transparency only change
    /// while the GPU is idle, which drops it.
    pub(super) unsafe fn need_glass(
        &mut self,
        device: &ID3D12Device,
        rtv: &Descriptors,
        srv: &Descriptors,
        quality: TransparencyQuality,
    ) -> Result<()> {
        self.need_reactive(device, rtv)?;
        if self.glass.is_none() {
            self.glass = Some(GlassTargets::new(device, rtv, srv, self.size, quality)?);
        }
        Ok(())
    }

    /// Makes `reactive`, if there is none yet.
    pub(super) unsafe fn need_reactive(
        &mut self,
        device: &ID3D12Device,
        rtv: &Descriptors,
    ) -> Result<()> {
        if self.reactive.is_none() {
            let reactive = transparency::target(device, self.size, REACTIVE_FORMAT, [0.0; 4])?;
            label(&reactive, "Targets: what FSR follows", Category::Targets);
            device.CreateRenderTargetView(&reactive, None, rtv.cpu(REACTIVE_RTV));
            self.reactive = Some(reactive);
        }
        Ok(())
    }

    /// Makes `sea`, if there is none yet.
    pub(super) unsafe fn need_sea(
        &mut self,
        device: &ID3D12Device,
        rtv: &Descriptors,
        dsv: &Descriptors,
        srv: &Descriptors,
    ) -> Result<()> {
        if self.sea.is_some() {
            return Ok(());
        }
        let [width, height] = self.size;
        let moved = resource(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                width,
                height,
                SEA_FORMAT,
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ),
            SAMPLE_STATE,
            Some(&D3D12_CLEAR_VALUE {
                Format: SEA_FORMAT,
                Anonymous: D3D12_CLEAR_VALUE_0 { Color: [0.0; 4] },
            }),
        )?;
        label(&moved, "Motion of the waves", Category::Targets);
        device.CreateRenderTargetView(&moved, None, rtv.cpu(SEA_RTV));
        sea_view(device, srv, Some(&moved));
        // The format of `depth`, which is copied whole.
        let depth = resource(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            &texture(
                width,
                height,
                DXGI_FORMAT_R32_TYPELESS,
                D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
            ),
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            Some(&depth_clear(CAMERA_DEPTH_CLEAR)),
        )?;
        label(&depth, "Depth of the sea", Category::Targets);
        let view = D3D12_DEPTH_STENCIL_VIEW_DESC {
            Format: DEPTH_FORMAT,
            ViewDimension: D3D12_DSV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        device.CreateDepthStencilView(&depth, Some(&view), dsv.cpu(SEA_DSV));
        self.sea = Some(SeaTargets { moved, depth });
        Ok(())
    }

    /// Makes `ground_depth`, if there is none yet.
    pub(super) unsafe fn need_ground_depth(
        &mut self,
        device: &ID3D12Device,
        srv: &Descriptors,
    ) -> Result<()> {
        if self.ground_depth.is_none() {
            let [width, height] = self.size;
            // The format of `depth`, which is copied whole.
            let format = DXGI_FORMAT_R32_TYPELESS;
            let copy = resource(
                device,
                D3D12_HEAP_TYPE_DEFAULT,
                &texture(width, height, format, D3D12_RESOURCE_FLAG_NONE),
                SAMPLE_STATE,
                None,
            )?;
            create_depth_view(device, &copy, srv.cpu(GROUND_DEPTH_SRV));
            self.ground_depth = Some(copy);
        }
        Ok(())
    }

    /// Copies the depth, which is being written, to that of the sea.
    pub(super) unsafe fn start_sea(&self, list: &ID3D12GraphicsCommandList) {
        let Some(sea) = &self.sea else {
            return;
        };
        let (from, to) = (
            D3D12_RESOURCE_STATE_COPY_SOURCE,
            D3D12_RESOURCE_STATE_COPY_DEST,
        );
        let writing = D3D12_RESOURCE_STATE_DEPTH_WRITE;
        transition(list, &self.depth, writing, from);
        transition(list, &sea.depth, writing, to);
        list.CopyResource(&sea.depth, &self.depth);
        transition(list, &sea.depth, to, writing);
        transition(list, &self.depth, from, writing);
    }

    /// Copies the depth, which is being written, to `ground_depth`.
    pub(super) unsafe fn keep_ground(&self, list: &ID3D12GraphicsCommandList) {
        let Some(copy) = &self.ground_depth else {
            return;
        };
        let (from, to) = (
            D3D12_RESOURCE_STATE_COPY_SOURCE,
            D3D12_RESOURCE_STATE_COPY_DEST,
        );
        transition(list, &self.depth, D3D12_RESOURCE_STATE_DEPTH_WRITE, from);
        transition(list, copy, SAMPLE_STATE, to);
        list.CopyResource(copy, &self.depth);
        transition(list, copy, to, SAMPLE_STATE);
        transition(list, &self.depth, from, D3D12_RESOURCE_STATE_DEPTH_WRITE);
    }
}

pub(super) unsafe fn create_shadow(
    device: &ID3D12Device,
    dsv: &Descriptors,
    srv: &Descriptors,
    size: u32,
    layers: usize,
) -> Result<ID3D12Resource> {
    let mut desc = texture(
        size,
        size,
        DXGI_FORMAT_R32_TYPELESS,
        D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
    );
    desc.DepthOrArraySize = layers as u16;
    let shadow = resource(
        device,
        D3D12_HEAP_TYPE_DEFAULT,
        &desc,
        SAMPLE_STATE,
        Some(&depth_clear(SHADOW_DEPTH_CLEAR)),
    )?;
    label(&shadow, "Shadow cascades", Category::Shadows);
    for layer in 0..layers {
        let view = D3D12_DEPTH_STENCIL_VIEW_DESC {
            Format: DEPTH_FORMAT,
            ViewDimension: D3D12_DSV_DIMENSION_TEXTURE2DARRAY,
            Anonymous: D3D12_DEPTH_STENCIL_VIEW_DESC_0 {
                Texture2DArray: D3D12_TEX2D_ARRAY_DSV {
                    FirstArraySlice: layer as u32,
                    ArraySize: 1,
                    MipSlice: 0,
                },
            },
            ..Default::default()
        };
        device.CreateDepthStencilView(&shadow, Some(&view), dsv.cpu(SHADOW_DSV + layer));
    }
    let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32_FLOAT,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2DARRAY,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2DArray: D3D12_TEX2D_ARRAY_SRV {
                ArraySize: layers as u32,
                MipLevels: 1,
                ..Default::default()
            },
        },
    };
    device.CreateShaderResourceView(&shadow, Some(&view), srv.cpu(SHADOW_SRV));
    Ok(shadow)
}

pub(super) unsafe fn create_depth_views(
    device: &ID3D12Device,
    resource: &ID3D12Resource,
    dsv: D3D12_CPU_DESCRIPTOR_HANDLE,
    srv: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    let depth = D3D12_DEPTH_STENCIL_VIEW_DESC {
        Format: DEPTH_FORMAT,
        ViewDimension: D3D12_DSV_DIMENSION_TEXTURE2D,
        ..Default::default()
    };
    device.CreateDepthStencilView(resource, Some(&depth), dsv);
    create_depth_view(device, resource, srv);
}

/// The view that the shaders read a depth with.
pub(super) unsafe fn create_depth_view(
    device: &ID3D12Device,
    resource: &ID3D12Resource,
    srv: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32_FLOAT,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MipLevels: 1,
                ..Default::default()
            },
        },
    };
    device.CreateShaderResourceView(resource, Some(&view), srv);
}
