use crate::{
    gpu::{label, texture},
    profiler::memory::Category,
};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::E_INVALIDARG,
        Graphics::{
            Direct3D12::*,
            Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_BC1_UNORM_SRGB},
        },
    },
};

// The pictures of the roads, in the order of the `TILE_` numbers of road.hlsl.
const TILES: [&[u8]; 3] = [
    include_bytes!("../../assets/terrain/compacted-earth.dds"),
    include_bytes!("../../assets/terrain/sandy-grit.dds"),
    include_bytes!("../../assets/terrain/angular-gravel.dds"),
];
const SIZE: u32 = 512;
const MIPS: usize = SIZE.ilog2() as usize + 1;
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_BC1_UNORM_SRGB;
fn mip_data(tile: &[u8]) -> Result<&[u8]> {
    let invalid = || {
        Error::new(
            E_INVALIDARG,
            "Unexpected terrain DDS dimensions, format or mip chain",
        )
    };
    let header = tile.get(..148).ok_or_else(invalid)?;
    let word = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
    if &header[..4] != b"DDS "
        || word(4) != 124
        || word(12) != SIZE
        || word(16) != SIZE
        || word(28) != MIPS as u32
        || word(76) != 32
        || &header[84..88] != b"DX10"
        || word(128) != FORMAT.0 as u32
        || word(132) != 3
        || word(140) != 1
    {
        return Err(invalid());
    }
    Ok(&tile[header.len()..])
}

pub(super) unsafe fn load(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    srv: D3D12_CPU_DESCRIPTOR_HANDLE,
    staging: &mut Vec<ID3D12Resource>,
) -> Result<ID3D12Resource> {
    let mut desc = texture(SIZE, SIZE, FORMAT, D3D12_RESOURCE_FLAG_NONE);
    desc.DepthOrArraySize = TILES.len() as u16;
    desc.MipLevels = MIPS as u16;

    let layers = TILES
        .iter()
        .map(|tile| mip_data(tile))
        .collect::<Result<Vec<_>>>()?;
    let tiles = super::sampled_texture::upload_mips(device, list, srv, staging, &desc, &layers)?;
    label(&tiles, "Ground tiles", Category::Terrain);
    Ok(tiles)
}
