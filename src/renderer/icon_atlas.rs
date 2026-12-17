//! The picture that holds the icons of the editor's buttons, drawn by the
//! interface like any other image. See `assets/editor/icons_atlas.md` for what
//! is where in it.

use super::{
    imgui::{user_texture_id, ICON_SLOT},
    sampled_texture::upload_mips,
};
use crate::gpu::texture;
use dear_imgui_rs::TextureId;
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::E_INVALIDARG,
        Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM},
    },
};

const PNG: &[u8] = include_bytes!("../../assets/editor/icons_atlas.png");
/// The size of the picture. The icons are 128 pixels square and shown at about a
/// fifth of that, so it keeps a few smaller levels. Each is half the one before
/// it exactly.
pub const SIZE: [u32; 2] = [640, 256];
const MIPS: usize = 6;

/// The texture that the interface draws to show the icons.
pub fn icon_texture() -> TextureId {
    user_texture_id(ICON_SLOT)
}

fn invalid(message: &str) -> Error {
    Error::new(E_INVALIDARG, message)
}

/// The pixels of the picture, as straight RGBA bytes.
fn decode() -> Result<Vec<u8>> {
    let mut decoder = png::Decoder::new(PNG);
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder
        .read_info()
        .map_err(|error| invalid(&error.to_string()))?;
    let mut pixels = vec![0; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut pixels)
        .map_err(|error| invalid(&error.to_string()))?;
    if [info.width, info.height] != SIZE
        || info.color_type != png::ColorType::Rgba
        || info.bit_depth != png::BitDepth::Eight
    {
        return Err(invalid("The icon atlas is not a 640 x 256 RGBA8 picture"));
    }
    pixels.truncate(info.buffer_size());
    Ok(pixels)
}

/// The picture followed by its smaller levels, each texel the mean of four, in
/// which a texel counts as much as it is opaque. Plain means would pull the
/// colour of the clear texels around the shapes into their edges.
pub(super) fn with_mips(mut data: Vec<u8>, size: [u32; 2], mips: usize) -> Vec<u8> {
    let [mut width, mut height] = size.map(|side| side as usize);
    let mut start = 0;
    for _ in 1..mips {
        let next = data.len();
        for y in 0..height / 2 {
            for x in 0..width / 2 {
                let (mut color, mut weight, mut opacity) = ([0u32; 3], 0u32, 0u32);
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let at = start + 4 * ((2 * y + dy) * width + 2 * x + dx);
                    let texel = &data[at..at + 4];
                    let alpha = texel[3] as u32;
                    for (sum, &channel) in color.iter_mut().zip(texel) {
                        *sum += alpha * channel as u32;
                    }
                    weight += alpha;
                    opacity += alpha;
                }
                let divide = |sum: u32| ((sum + weight / 2) / weight.max(1)) as u8;
                data.extend(color.map(divide));
                data.push(((opacity + 2) / 4) as u8);
            }
        }
        start = next;
        (width, height) = (width / 2, height / 2);
    }
    data
}

pub(super) unsafe fn load(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    srv: D3D12_CPU_DESCRIPTOR_HANDLE,
    staging: &mut Vec<ID3D12Resource>,
) -> Result<ID3D12Resource> {
    let mut desc = texture(
        SIZE[0],
        SIZE[1],
        DXGI_FORMAT_R8G8B8A8_UNORM,
        D3D12_RESOURCE_FLAG_NONE,
    );
    desc.MipLevels = MIPS as u16;
    let data = with_mips(decode()?, SIZE, MIPS);
    upload_mips(device, list, srv, staging, &desc, &[&data])
}
