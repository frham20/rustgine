//! The bark of a tree: the pictures that its trunk and its branches wear, drawn by the
//! program from the parameters of the tree (`texture.rs`), or made from a material of the
//! library.
//!
//! The pictures are those of `texture.rs`: row 0 is at the lower end of the branch, and the
//! green of the normals goes toward the upper one. A picture of the library stands on a
//! branch as it does on screen.

use super::{
    params::ConiferParams,
    texture::{srgb_byte, srgb_linear, Maps, Texture},
};
use crate::{
    cache::{library_material, library_texture},
    ecs::id::MaterialId,
    materials::{Params, Slot},
    models::{
        model::Picture,
        picture::{self, Content},
    },
    textures::{self, Kind},
};
use glam::{Vec2, Vec3};
use std::path::Path;

/// The places of the trunk and of the branches where a tree has one of each.
pub const TRUNK: usize = 0;
pub const BRANCHES: usize = 1;
/// The longest side of a picture of bark: a forest keeps them uncompressed.
const MAX_SIDE: u32 = 1024;
/// The side of the picture that stands for a number without a texture.
const FLAT_SIDE: u32 = 4;

/// What the trunk or the branches wear.
#[derive(Clone)]
pub struct Bark {
    pub maps: Maps,
    /// Grey, one channel used: how rough the bark is.
    pub roughness: Texture,
    /// How many times the pictures repeat across the coordinates of the mesh.
    pub tiling: [f32; 2],
    /// Whether a material of the library gave them.
    pub assigned: bool,
}

/// A material of the library for bark, read from the content folder with its pictures
/// not yet decoded.
pub struct Assigned {
    params: Params,
    /// The colour, the normals and the roughness, the last with the channel it is read from.
    color: Option<textures::file::Source>,
    normal: Option<textures::file::Source>,
    roughness: Option<(textures::file::Source, u8)>,
}

impl Assigned {
    /// The material `id` of the content folder, if the library has it. A texture that it
    /// lacks is left out, as the material were without it.
    fn read(content: &Path, id: MaterialId) -> Option<Self> {
        let material = library_material(content, id)?;
        let texture = |slot: Slot| {
            let map = material.map(slot)?;
            Some((library_texture(content, map.texture)?, map.channel))
        };
        Some(Self {
            params: material.params,
            color: texture(Slot::Color).map(|(source, _)| source),
            normal: texture(Slot::Normal).map(|(source, _)| source),
            roughness: texture(Slot::Roughness),
        })
    }

    /// Those of the trunk and of the branches of `params`.
    pub fn of(content: Option<&Path>, params: &ConiferParams) -> [Option<Self>; 2] {
        params.materials().map(|id| Self::read(content?, id?))
    }

    /// Adds to `hasher` all that the pictures of the bark are made from.
    pub fn hash(&self, hasher: &mut blake3::Hasher) {
        let params = &self.params;
        let numbers = [
            params.color[0],
            params.color[1],
            params.color[2],
            params.roughness,
            params.normal_strength,
            params.tiling[0],
            params.tiling[1],
            f32::from(u8::from(params.flip_green)),
        ];
        for number in numbers {
            hasher.update(&number.to_le_bytes());
        }
        let roughness = self.roughness.as_ref();
        for source in [self.color.as_ref(), self.normal.as_ref()] {
            hasher.update(&[u8::from(source.is_some())]);
            if let Some(source) = source {
                source.hash(hasher);
            }
        }
        if let Some((source, channel)) = roughness {
            hasher.update(&[*channel]);
            source.hash(hasher);
        }
    }

    /// Decodes the pictures. One that cannot be read is left out.
    pub fn bark(self) -> Bark {
        let params = self.params;
        let color = self.color.and_then(|source| decode(source, Content::Color));
        let normal = self.normal.and_then(|source| decode(source, Content::Data));
        let roughness = self.roughness.and_then(|(source, channel)| {
            let (picture, kind) = decode_with_kind(source, Content::Data)?;
            // A grey texture keeps the red alone.
            let channel = if kind == Kind::Grayscale { 0 } else { channel };
            Some((picture, usize::from(channel.min(3))))
        });

        let color = match color {
            Some(picture) => map(&picture, |texel| {
                let tinted: [u8; 3] =
                    std::array::from_fn(|i| srgb_byte(srgb_linear(texel[i]) * params.color[i]));
                [tinted[0], tinted[1], tinted[2], 255]
            }),
            None => {
                let [r, g, b] = params.color.map(srgb_byte);
                flat([r, g, b, 255])
            }
        };
        let normal = match normal {
            Some(picture) => map(&picture, |texel| {
                let unit = |byte: u8| f32::from(byte) / 255.0 * 2.0 - 1.0;
                let mut slope = Vec2::new(unit(texel[0]), unit(texel[1]));
                if params.flip_green {
                    slope.y = -slope.y;
                }
                let up = (1.0 - slope.length_squared()).max(0.0).sqrt();
                let n = (slope * params.normal_strength)
                    .extend(up)
                    .try_normalize()
                    .unwrap_or(Vec3::Z);
                let byte = |value: f32| ((value * 0.5 + 0.5) * 255.0 + 0.5) as u8;
                [byte(n.x), byte(n.y), byte(n.z), 255]
            }),
            None => flat([128, 128, 255, 255]),
        };
        let number = |value: f32| (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let roughness = match roughness {
            Some((picture, channel)) => map(&picture, |texel| {
                let value = number(f32::from(texel[channel]) / 255.0 * params.roughness);
                [value, value, value, 255]
            }),
            None => {
                let value = number(params.roughness);
                flat([value, value, value, 255])
            }
        };
        Bark {
            maps: Maps { color, normal },
            roughness,
            tiling: params.tiling,
            assigned: true,
        }
    }
}

impl Texture {
    /// The same picture upside down: from the lower end of a branch first to the upper
    /// end first, as a file has it, or back.
    pub fn flipped(&self) -> Self {
        let row = 4 * self.size[0] as usize;
        Self {
            size: self.size,
            rgba: self
                .rgba
                .chunks_exact(row)
                .rev()
                .flatten()
                .copied()
                .collect(),
        }
    }
}

fn decode(source: textures::file::Source, content: Content) -> Option<Picture> {
    decode_with_kind(source, content).map(|(picture, _)| picture)
}

fn decode_with_kind(source: textures::file::Source, content: Content) -> Option<(Picture, Kind)> {
    let decoded = source.texture().and_then(|(_, texture)| {
        let picture = picture::decode(&texture.picture)?;
        Ok((picture::shrink_to(picture, MAX_SIDE, content), texture.kind))
    });
    match decoded {
        Ok(decoded) => Some(decoded),
        Err(error) => {
            eprintln!("A tree is drawn without a picture of its bark: {error}");
            None
        }
    }
}

/// A picture of the bark from one of a file, its texels changed by `texel`.
fn map(picture: &Picture, texel: impl Fn([u8; 4]) -> [u8; 4]) -> Texture {
    let texels = picture.rgba.as_chunks::<4>().0;
    Texture {
        size: picture.size,
        rgba: texels.iter().flat_map(|&t| texel(t)).collect(),
    }
    .flipped()
}

fn flat(texel: [u8; 4]) -> Texture {
    Texture {
        size: [FLAT_SIDE; 2],
        rgba: texel.repeat((FLAT_SIDE * FLAT_SIDE) as usize),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture stands on a branch as it does on screen, and its file has it back.
    #[test]
    fn a_picture_of_bark_is_turned_for_the_branch() {
        let picture = Picture {
            size: [1, 2],
            rgba: vec![10, 0, 0, 255, 20, 0, 0, 255],
        };
        let turned = map(&picture, |texel| texel);
        assert_eq!(turned.rgba[0], 20);
        assert_eq!(turned.flipped().rgba, picture.rgba);
    }
}
