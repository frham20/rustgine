//! Makes what the GPU holds of a texture: its smaller levels, and the blocks of its
//! compression.

use super::{Format, Kind, Texture};
use crate::models::{
    model::Picture,
    picture::{self, with_levels, Content},
};
use intel_tex_2::{bc1, bc3, bc4, bc5, bc7, RSurface, RgSurface, RgbaSurface};
use rayon::prelude::*;

/// The rows of texels that one thread compresses at a time.
const STRIP_ROWS: usize = 64;

/// The texels of a texture as the GPU takes them.
pub struct Cooked {
    pub format: Format,
    /// Whether the texels are colours in sRGB.
    pub srgb: bool,
    pub size: [u32; 2],
    pub levels: u32,
    /// The levels one after the other, the largest first, their rows of texels or of
    /// blocks without padding.
    pub data: Vec<u8>,
}

/// Decodes the picture of a texture, makes its levels and compresses them. This takes
/// a moment for a large one.
pub fn cook(texture: &Texture) -> Result<Cooked, String> {
    let picture = picture::decode(&texture.png)?;
    if picture.size != texture.size {
        return Err("Its picture is not of its size.".into());
    }
    let content = match texture.kind {
        Kind::Color if texture.coverage > 0.0 => Content::Cutout(texture.coverage),
        Kind::Color => Content::Color,
        _ => Content::Data,
    };
    let levels = texture.levels();
    let rgba = if texture.mipmaps {
        with_levels(&picture, content)
    } else {
        picture.rgba
    };
    let format = texture.format();
    let mut rest = rgba.as_slice();
    let mut data = Vec::new();
    for level in 0..levels {
        let size = texture.level_size(level);
        let (texels, after) = rest.split_at(4 * size[0] as usize * size[1] as usize);
        rest = after;
        let level = Picture {
            size,
            rgba: texels.to_vec(),
        };
        encode(format, texture.has_alpha, &level, &mut data);
    }
    Ok(Cooked {
        format,
        srgb: texture.kind == Kind::Color,
        size: texture.size,
        levels,
        data,
    })
}

/// Appends a level in `format`.
fn encode(format: Format, alpha: bool, level: &Picture, out: &mut Vec<u8>) {
    match format {
        Format::Rgba8 => out.extend_from_slice(&level.rgba),
        Format::R8 => out.extend(level.rgba.iter().step_by(4)),
        Format::Bc1 => blocks::<4>(level, 8, out, |surface: RgbaSurface, blocks| {
            bc1::compress_blocks_into(&surface, blocks);
        }),
        Format::Bc3 => blocks::<4>(level, 16, out, |surface: RgbaSurface, blocks| {
            bc3::compress_blocks_into(&surface, blocks);
        }),
        Format::Bc4 => blocks::<1>(level, 8, out, |surface: RSurface, blocks| {
            bc4::compress_blocks_into(&surface, blocks);
        }),
        Format::Bc5 => blocks::<2>(level, 16, out, |surface: RgSurface, blocks| {
            bc5::compress_blocks_into(&surface, blocks);
        }),
        Format::Bc7 => {
            let settings = if alpha {
                bc7::alpha_very_fast_settings()
            } else {
                bc7::opaque_very_fast_settings()
            };
            blocks::<4>(level, 16, out, |surface: RgbaSurface, blocks| {
                bc7::compress_blocks_into(&settings, &surface, blocks);
            });
        }
    }
}

/// Appends the blocks of a level, which `compress` makes of its first `CHANNELS`
/// channels, a strip of rows on each thread. A side that is not a multiple of 4, as
/// the small levels have, is brought to one by repeating its last texels.
fn blocks<const CHANNELS: usize>(
    level: &Picture,
    block_bytes: usize,
    out: &mut Vec<u8>,
    compress: impl Fn(intel_tex_2::Surface<'_, CHANNELS>, &mut [u8]) + Sync,
) {
    let [width, height] = level.size.map(|side| side as usize);
    let (wide, high) = (width.next_multiple_of(4), height.next_multiple_of(4));
    let mut texels = Vec::with_capacity(wide * high * CHANNELS);
    for y in 0..high {
        for x in 0..wide {
            let at = 4 * (y.min(height - 1) * width + x.min(width - 1));
            texels.extend_from_slice(&level.rgba[at..at + CHANNELS]);
        }
    }
    let start = out.len();
    out.resize(start + wide / 4 * (high / 4) * block_bytes, 0);
    let strip_bytes = wide / 4 * (STRIP_ROWS / 4) * block_bytes;
    out[start..]
        .par_chunks_mut(strip_bytes)
        .zip(texels.par_chunks(wide * CHANNELS * STRIP_ROWS))
        .for_each(|(blocks, texels)| {
            let surface = intel_tex_2::Surface {
                data: texels,
                width: wide as u32,
                height: (texels.len() / (wide * CHANNELS)) as u32,
                stride: (wide * CHANNELS) as u32,
            };
            compress(surface, blocks);
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::textures::Compression;

    /// Each format gives the bytes that Direct3D expects of every level, down to the
    /// levels that are smaller than a block.
    #[test]
    fn every_level_has_the_bytes_of_its_format() {
        let picture = Picture {
            size: [16, 8],
            rgba: (0..16 * 8 * 4).map(|i| (i % 251) as u8).collect(),
        };
        for kind in crate::textures::KINDS {
            for &compression in kind.compressions() {
                let mut texture = Texture::new("a.png", &picture, kind).unwrap();
                texture.compression = compression;
                let cooked = cook(&texture).unwrap();
                assert_eq!(cooked.levels, 5);
                assert_eq!(
                    cooked.data.len() as u64,
                    texture.gpu_bytes(),
                    "{compression:?}"
                );
            }
        }
        let mut alone = Texture::new("a.png", &picture, Kind::Color).unwrap();
        (alone.mipmaps, alone.compression) = (false, Compression::Uncompressed);
        assert_eq!(cook(&alone).unwrap().data, picture.rgba);
    }
}
