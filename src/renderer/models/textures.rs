//! The textures of the library on the GPU. The loading thread reads them for the
//! materials that refer to them and for the preview of one; those that are in use are
//! shared, so that two materials of the same texture take its memory once.

use crate::profiler::memory::Category;
use crate::{
    cache,
    ecs::id::TextureId,
    gpu::{label, texture, Descriptors},
    renderer::sampled_texture::upload_mips,
    textures::{cook::Cooked, Format, TextureFiles},
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Weak},
};
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
};

/// A texture that can be sampled.
pub(super) struct GpuTexture {
    /// Kept for its view.
    _resource: ID3D12Resource,
    /// A view of it, which the shaders cannot see.
    pub view: Descriptors,
    pub format: Format,
    /// Whether its texels are colours in sRGB.
    pub srgb: bool,
    pub size: [u32; 2],
    pub levels: u32,
}

/// Recorded commands that fill a texture, with all that they read. They have to run
/// whatever becomes of the request that made them, as others may share the texture.
pub(super) struct TextureUpload {
    pub list: ID3D12GraphicsCommandList,
    pub allocator: ID3D12CommandAllocator,
    pub staging: Vec<ID3D12Resource>,
    /// Kept until the commands have run.
    pub texture: Arc<GpuTexture>,
}

/// The textures that the loading thread made and that something still holds, each with
/// the revision of its file.
pub(super) struct TextureCache {
    held: HashMap<TextureId, (u64, Weak<GpuTexture>)>,
    /// The folder of the cache of cooked textures.
    cooked: Option<PathBuf>,
}

impl TextureCache {
    pub fn new(cooked: Option<PathBuf>) -> Self {
        Self {
            held: HashMap::new(),
            cooked,
        }
    }

    /// The texture `id` of the library, made now if nothing holds it. `uploads` gets
    /// the commands that fill one that is made.
    pub unsafe fn fetch(
        &mut self,
        device: &ID3D12Device,
        files: &TextureFiles,
        id: TextureId,
        uploads: &mut Vec<TextureUpload>,
    ) -> std::result::Result<Arc<GpuTexture>, String> {
        let file = files.get(&id).ok_or("A texture is not in the library.")?;
        let held = self
            .held
            .get(&id)
            .and_then(|(revision, held)| held.upgrade().filter(|_| *revision == file.revision));
        if let Some(held) = held {
            return Ok(held);
        }
        let failed = |error| format!("{}: {error}", file.path.display());
        let (cooked, _) = cache::texture(&file.path, self.cooked.as_deref()).map_err(failed)?;
        let upload = upload(device, &cooked).map_err(|error| failed(error.to_string()))?;
        let made = upload.texture.clone();
        self.held.insert(id, (file.revision, Arc::downgrade(&made)));
        uploads.push(upload);
        Ok(made)
    }
}

fn dxgi(format: Format, srgb: bool) -> DXGI_FORMAT {
    let (linear, encoded) = match format {
        Format::Rgba8 => (DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB),
        Format::R8 => (DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8_UNORM),
        Format::Bc1 => (DXGI_FORMAT_BC1_UNORM, DXGI_FORMAT_BC1_UNORM_SRGB),
        Format::Bc3 => (DXGI_FORMAT_BC3_UNORM, DXGI_FORMAT_BC3_UNORM_SRGB),
        Format::Bc4 => (DXGI_FORMAT_BC4_UNORM, DXGI_FORMAT_BC4_UNORM),
        Format::Bc5 => (DXGI_FORMAT_BC5_UNORM, DXGI_FORMAT_BC5_UNORM),
        Format::Bc7 => (DXGI_FORMAT_BC7_UNORM, DXGI_FORMAT_BC7_UNORM_SRGB),
    };
    if srgb {
        encoded
    } else {
        linear
    }
}

unsafe fn upload(device: &ID3D12Device, cooked: &Cooked) -> Result<TextureUpload> {
    let allocator: ID3D12CommandAllocator =
        device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
    let list: ID3D12GraphicsCommandList =
        device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
    let [width, height] = cooked.size;
    let mut desc = texture(
        width,
        height,
        dxgi(cooked.format, cooked.srgb),
        D3D12_RESOURCE_FLAG_NONE,
    );
    desc.MipLevels = cooked.levels as u16;
    let view = Descriptors::waiting(device, 1)?;
    let mut staging = Vec::new();
    let resource = upload_mips(
        device,
        &list,
        view.cpu(0),
        &mut staging,
        &desc,
        &[&cooked.data],
    )?;
    label(&resource, "Texture of a material", Category::Textures);
    list.Close()?;
    Ok(TextureUpload {
        list,
        allocator,
        staging,
        texture: Arc::new(GpuTexture {
            _resource: resource,
            view,
            format: cooked.format,
            srgb: cooked.srgb,
            size: cooked.size,
            levels: cooked.levels,
        }),
    })
}
