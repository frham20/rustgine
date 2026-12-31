//! What the layers of the ground of the map on screen take of the GPU: for each frame
//! slot, a table of the pictures of their materials, and the paint as a texture. The
//! constants of the frame say what each layer is (`GroundConstants`).

use super::{
    layout::{BUFFER_COUNT, GROUND_PAINT_SRV, GROUND_PICTURES, GROUND_PICTURES_SRV},
    models::{GroundMaterial, Models},
};
use crate::{
    gpu::{buffer, texture, transition, upload, Descriptors},
    profiler::Bypass,
    scene::GroundConstants,
    terrain::{
        ground::{Ground, Look, DETAILS, LAYERS},
        map::DirtyRect,
        paint::{Paint, Texel},
    },
};
use std::mem::ManuallyDrop;
use windows::{
    core::Result,
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
};

const PAINT_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8_UINT;
/// Both kinds of shader read the paint: the grass in its vertices.
const READ: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATES(
    D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0 | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE.0,
);

/// The paint on the GPU, and the copy of it and of its mips that edits change.
struct PaintTexture {
    texture: ID3D12Resource,
    side: u32,
    /// The texels of each mip, largest first.
    mips: Vec<Vec<Texel>>,
}

/// The side of mip `level` of a texture of `side`.
fn mip_side(side: u32, level: usize) -> u32 {
    (side >> level).max(1)
}

/// The texel of a mip that stands for four of the one below: the layer that covers
/// most of them, and how much of them is covered in all.
fn reduce(four: [Texel; 4]) -> Texel {
    let cover_of = |layer: u8| -> u32 {
        four.iter()
            .filter(|texel| texel[0] == layer)
            .map(|texel| u32::from(texel[1]))
            .sum()
    };
    let layer = four
        .iter()
        .map(|texel| texel[0])
        .max_by_key(|&layer| cover_of(layer))
        .unwrap_or_default();
    let cover: u32 = four.iter().map(|texel| u32::from(texel[1])).sum();
    [layer, ((cover + 2) / 4) as u8]
}

/// Brings `rect` of mip `level` up to date with the mip below it.
fn reduce_rect(mips: &mut [Vec<Texel>], side: u32, level: usize, rect: DirtyRect) {
    let (below, size) = (mip_side(side, level - 1), mip_side(side, level));
    let (done, rest) = mips.split_at_mut(level);
    let (from, to) = (&done[level - 1], &mut rest[0]);
    for z in rect.min.y..rect.max.y {
        for x in rect.min.x..rect.max.x {
            let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dz)| {
                let at = |v: u32, d: u32| (2 * v + d).min(below - 1);
                from[(at(z, dz) * below + at(x, dx)) as usize]
            });
            to[(z * size + x) as usize] = reduce(four);
        }
    }
}

impl PaintTexture {
    unsafe fn new(
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        srv: D3D12_CPU_DESCRIPTOR_HANDLE,
        paint: &Paint,
    ) -> Result<Self> {
        let side = paint.side();
        let count = side.ilog2() as usize + 1;
        let mut mips = vec![paint.texels().to_vec()];
        for level in 1..count {
            let size = mip_side(side, level);
            mips.push(vec![[0; 2]; (size * size) as usize]);
            let all = DirtyRect {
                min: glam::UVec2::ZERO,
                max: glam::UVec2::splat(size),
            };
            reduce_rect(&mut mips, side, level, all);
        }
        let mut desc = texture(side, side, PAINT_FORMAT, D3D12_RESOURCE_FLAG_NONE);
        desc.MipLevels = count as u16;
        let bytes: Vec<u8> = mips.iter().flatten().flatten().copied().collect();
        let texture =
            super::sampled_texture::upload_mips(device, list, srv, staging, &desc, &[&bytes])?;
        Ok(Self {
            texture,
            side,
            mips,
        })
    }

    /// Takes the texels of `rect` of `paint`, and records their upload with that of
    /// the mips above them.
    unsafe fn update(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        paint: &Paint,
        rect: DirtyRect,
    ) -> Result<()> {
        let width = (rect.max.x - rect.min.x) as usize;
        for (z, row) in (rect.min.y..).zip(paint.read(rect).chunks_exact(width)) {
            let start = (z * self.side + rect.min.x) as usize;
            self.mips[0][start..start + width].copy_from_slice(row);
        }
        let mut rects = vec![rect];
        for level in 1..self.mips.len() {
            let size = glam::UVec2::splat(mip_side(self.side, level));
            let last = rects[level - 1];
            let next = DirtyRect {
                min: (last.min / 2).min(size - 1),
                max: ((last.max + 1) / 2).min(size),
            };
            reduce_rect(&mut self.mips, self.side, level, next);
            rects.push(next);
        }

        let mut bytes = Vec::new();
        let mut footprints = Vec::with_capacity(rects.len());
        for (level, rect) in rects.iter().enumerate() {
            let offset = bytes
                .len()
                .next_multiple_of(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT as usize);
            let (width, height) = (rect.max.x - rect.min.x, rect.max.y - rect.min.y);
            let row_pitch = (2 * width).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
            bytes.resize(offset + (row_pitch * height) as usize, 0);
            let size = mip_side(self.side, level);
            for (row, z) in (rect.min.y..rect.max.y).enumerate() {
                let from = (z * size + rect.min.x) as usize;
                let to = offset + row * row_pitch as usize;
                let texels = self.mips[level][from..from + width as usize].as_flattened();
                bytes[to..to + texels.len()].copy_from_slice(texels);
            }
            footprints.push(D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: offset as u64,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: PAINT_FORMAT,
                    Width: width,
                    Height: height,
                    Depth: 1,
                    RowPitch: row_pitch,
                },
            });
        }
        let source = buffer(
            device,
            bytes.len() as u64,
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )?;
        upload(&source, &bytes)?;
        transition(list, &self.texture, READ, D3D12_RESOURCE_STATE_COPY_DEST);
        for (level, (rect, footprint)) in rects.iter().zip(footprints).enumerate() {
            let mut from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: ManuallyDrop::new(Some(source.clone())),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: footprint,
                },
            };
            let mut to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: ManuallyDrop::new(Some(self.texture.clone())),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    SubresourceIndex: level as u32,
                },
            };
            list.CopyTextureRegion(&to, rect.min.x, rect.min.y, 0, &from, None);
            ManuallyDrop::drop(&mut from.pResource);
            ManuallyDrop::drop(&mut to.pResource);
        }
        transition(list, &self.texture, D3D12_RESOURCE_STATE_COPY_DEST, READ);
        staging.push(source);
        Ok(())
    }
}

/// What the flags of a layer keep of its `specular`, above those of its pictures: how much
/// of its highlights it loses, in 255ths, from the bit `GROUND_MUTED` of
/// ground_layers.hlsli. Zero, as for a layer without a material, loses none.
fn muted(specular: f32) -> u32 {
    (((1.0 - specular).clamp(0.0, 1.0) * 255.0).round() as u32) << 16
}

/// A view that reads zeros, for a slot without a picture.
pub(super) unsafe fn write_nothing(
    device: &ID3D12Device,
    format: DXGI_FORMAT,
    srv: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MipLevels: 1,
                ..Default::default()
            },
        },
    };
    device.CreateShaderResourceView(None, Some(&desc), srv);
}

/// Writes the views of the colour, normals and roughness of `worn` in a table, one
/// every `LAYERS` from `first`; a picture that it lacks reads as nothing.
unsafe fn write_pictures(
    device: &ID3D12Device,
    heap: &Descriptors,
    first: usize,
    worn: Option<&GroundMaterial>,
) {
    for picture in 0..3 {
        let srv = heap.cpu(first + picture * LAYERS);
        match worn.and_then(|worn| worn.views[picture]) {
            Some(view) => {
                device.CopyDescriptorsSimple(1, srv, view, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV)
            }
            None => write_nothing(device, DXGI_FORMAT_R8G8B8A8_UNORM, srv),
        }
    }
}

pub(super) struct GroundLayers {
    paint: Option<PaintTexture>,
}

impl GroundLayers {
    /// Gives every slot of the tables a view, so that they can be bound.
    pub unsafe fn new(device: &ID3D12Device, heap: &Descriptors) -> Self {
        for place in 0..GROUND_PICTURES * BUFFER_COUNT {
            let srv = heap.cpu(GROUND_PICTURES_SRV + place);
            write_nothing(device, DXGI_FORMAT_R8G8B8A8_UNORM, srv);
        }
        write_nothing(device, PAINT_FORMAT, heap.cpu(GROUND_PAINT_SRV));
        Self { paint: None }
    }

    /// Whether the texture holds paint of this size.
    pub fn holds(&self, paint: &Paint) -> bool {
        self.paint.as_ref().map_or(0, |held| held.side) == paint.side()
    }

    /// Makes the texture of `paint`, or lets go of the one that there was. The GPU
    /// must be idle.
    pub unsafe fn load_paint(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        heap: D3D12_CPU_DESCRIPTOR_HANDLE,
        paint: &Paint,
    ) -> Result<()> {
        self.paint = None;
        if paint.is_empty() {
            write_nothing(device, PAINT_FORMAT, heap);
        } else {
            self.paint = Some(PaintTexture::new(device, list, staging, heap, paint)?);
        }
        Ok(())
    }

    /// Records the upload of an edit of the paint, of the size that is held.
    pub unsafe fn update_paint(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        paint: &Paint,
        rect: DirtyRect,
    ) -> Result<()> {
        match &mut self.paint {
            Some(held) if !rect.is_empty() => held.update(device, list, staging, paint, rect),
            _ => Ok(()),
        }
    }

    /// Writes the table of frame slot `slot` and returns what the constants of the
    /// frame say of the layers of `ground`.
    pub unsafe fn prepare(
        &self,
        device: &ID3D12Device,
        heap: &Descriptors,
        slot: usize,
        ground: &Ground,
        models: &Models,
    ) -> GroundConstants {
        let mut constants = GroundConstants::new(ground);
        constants.paint_side = self.paint.as_ref().map_or(0, |paint| paint.side);
        let table = GROUND_PICTURES_SRV + slot * GROUND_PICTURES;
        for index in 0..LAYERS {
            let layer = ground.layer(index as u8);
            let worn = layer.and_then(|layer| match layer.look {
                Look::Material(id) => models.ground_material(id),
                _ => None,
            });
            write_pictures(device, heap, table + index, worn.as_ref());
            for which in 0..DETAILS.len() {
                let detail = layer.map(|layer| &layer.details[which]);
                // A checker has no detail.
                let material = layer
                    .filter(|layer| layer.look != Look::Checker)
                    .and_then(|layer| layer.details[which].shown())
                    .filter(|_| !Bypass::GroundDetails.on())
                    .and_then(|id| models.ground_material(id));
                let first = table + 3 * (1 + which) * LAYERS + index;
                write_pictures(device, heap, first, material.as_ref());
                if let (Some(layer), Some(detail), Some(worn)) = (layer, detail, material) {
                    let [across, down] = worn.tiling;
                    let maps = [
                        across,
                        down,
                        worn.normal_strength,
                        f32::from_bits(worn.bits),
                    ];
                    constants.lay(layer.slot, which, detail, maps, worn.roughness);
                }
            }
            if let (Some(layer), Some(worn)) = (layer, worn) {
                let [r, g, b]: [f32; 3] = std::array::from_fn(|c| worn.color[c] * layer.tint[c]);
                let [across, down] = worn.tiling.map(|times| times / layer.repeat_m);
                constants.wear(
                    layer.slot,
                    [r, g, b, worn.roughness],
                    [
                        across,
                        down,
                        worn.normal_strength,
                        f32::from_bits(worn.bits | muted(worn.specular)),
                    ],
                );
            }
        }
        constants
    }
}
