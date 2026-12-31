//! The preview of a texture: the levels that the GPU has of it, as it decodes them, so
//! that what the compression and the smaller levels lose can be seen.

use super::{pipeline, Depth, DRAW_ROOT, TEXTURES_ROOT};
use crate::{
    gpu::{drew, Descriptors},
    pipeline::{shader, MODEL_CONSTANTS},
    renderer::models::ShownTexture,
    textures::Format,
};
use glam::Vec2;
use windows::{core::Result, Win32::Graphics::Direct3D12::*};

/// Which channels of the texture show.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Channels {
    /// The colour, over a checkerboard where it is not opaque.
    #[default]
    All,
    Red,
    Green,
    Blue,
    Alpha,
}

/// The texture that the preview shows in one frame. Until it is loaded, there is only
/// the background.
#[derive(Clone, Copy)]
pub struct TexturePreview {
    /// Size of the picture in pixels.
    pub size: [u32; 2],
    /// The level that fills the view, or `None` for all of them side by side.
    pub level: Option<u32>,
    pub channels: Channels,
    /// Whether it is a normal texture, whose blue is made again from red and green.
    pub normals: bool,
    /// 1 shows the whole of it.
    pub zoom: f32,
    /// How far it is moved from the middle, in pixels.
    pub pan: Vec2,
}

// The bits of `flags` in `preview_texture.hlsl`.
const SRGB: u32 = 1;
const NORMALS: u32 = 2;
const SINGLE: u32 = 4;
const ALL_LEVELS: u32 = u32::MAX;

/// `TextureView` of `preview_texture.hlsl`.
#[repr(C)]
struct View {
    level: u32,
    channels: u32,
    level_count: u32,
    flags: u32,
    pan: [f32; 2],
    texels: [f32; 2],
    zoom: f32,
    _pad: [u32; 3],
}
const _: () = assert!(size_of::<View>() == 4 * MODEL_CONSTANTS as usize);

pub(super) struct TexturePipe {
    state: ID3D12PipelineState,
}

impl TexturePipe {
    pub(super) unsafe fn new(device: &ID3D12Device, root: &ID3D12RootSignature) -> Result<Self> {
        Ok(Self {
            state: pipeline(
                device,
                root,
                shader!("preview_texture_vs"),
                shader!("preview_texture_ps"),
                &[],
                Depth::Ignored,
                D3D12_CULL_MODE_NONE,
            )?,
        })
    }

    pub(super) unsafe fn draw(
        &self,
        list: &ID3D12GraphicsCommandList,
        heap: &Descriptors,
        texture: Option<ShownTexture>,
        preview: &TexturePreview,
    ) {
        let mut view = View {
            level: preview.level.unwrap_or(ALL_LEVELS),
            channels: preview.channels as u32,
            level_count: 0,
            flags: 0,
            pan: preview.pan.to_array(),
            texels: [1.0; 2],
            zoom: preview.zoom,
            _pad: [0; 3],
        };
        // Without a texture, the shader only draws the background: the table of the
        // models without pictures stands in.
        let mut table = crate::renderer::layout::MODEL_PICTURES_SRV;
        if let Some(texture) = texture {
            table = texture.view;
            view.level_count = texture.levels;
            view.level = view.level.min(if preview.level.is_some() {
                texture.levels - 1
            } else {
                ALL_LEVELS
            });
            view.texels = texture.size.map(|side| side as f32);
            view.flags = u32::from(texture.srgb) * SRGB
                + u32::from(preview.normals) * NORMALS
                + u32::from(matches!(texture.format, Format::Bc4 | Format::R8)) * SINGLE;
        }
        list.SetPipelineState(&self.state);
        list.SetGraphicsRootDescriptorTable(TEXTURES_ROOT, heap.gpu(table));
        list.SetGraphicsRoot32BitConstants(
            DRAW_ROOT,
            MODEL_CONSTANTS,
            std::ptr::from_ref(&view).cast(),
            0,
        );
        drew();
        list.DrawInstanced(3, 1, 0, 0);
    }
}
