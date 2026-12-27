//! Reads the pictures of a model, and brings them to the size and the channels
//! that it keeps.

use super::model::{Picture, MAX_PICTURE_SIDE};
use crate::trees::texture::keep_coverage;
use std::io::Cursor;
use zune_jpeg::{
    zune_core::{colorspace::ColorSpace, options::DecoderOptions},
    JpegDecoder,
};

/// The longest side that is read at all.
const MAX_SOURCE_SIDE: usize = 16_384;

/// Decodes a PNG or a JPEG, told apart by their first bytes.
pub fn decode(bytes: &[u8]) -> Result<Picture, String> {
    if bytes.starts_with(b"\x89PNG") {
        decode_png(bytes)
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        decode_jpeg(bytes)
    } else {
        Err("it is neither a PNG nor a JPEG".into())
    }
}

fn check_size(width: usize, height: usize) -> Result<(), String> {
    if width == 0 || height == 0 || width.max(height) > MAX_SOURCE_SIDE {
        return Err(format!("{width} x {height} pixels is out of range"));
    }
    Ok(())
}

fn decode_png(bytes: &[u8]) -> Result<Picture, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
    let (width, height) = reader.info().size();
    check_size(width as usize, height as usize)?;
    let mut pixels = vec![0; reader.output_buffer_size()];
    let frame = reader
        .next_frame(&mut pixels)
        .map_err(|error| error.to_string())?;
    pixels.truncate(frame.buffer_size());
    let rgba = match frame.color_type {
        png::ColorType::Rgba => pixels,
        png::ColorType::Rgb => pixels
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => pixels
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&[grey, alpha]| [grey, grey, grey, alpha])
            .collect(),
        png::ColorType::Grayscale => pixels.iter().flat_map(|&p| [p, p, p, 255]).collect(),
        png::ColorType::Indexed => return Err("its palette was not read".into()),
    };
    Ok(Picture {
        size: [width, height],
        rgba,
    })
}

fn decode_jpeg(bytes: &[u8]) -> Result<Picture, String> {
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(MAX_SOURCE_SIDE)
        .set_max_height(MAX_SOURCE_SIDE);
    let mut decoder = JpegDecoder::new_with_options(Cursor::new(bytes), options);
    let rgba = decoder.decode().map_err(|error| error.to_string())?;
    let (width, height) = decoder.dimensions().ok_or("it has no size")?;
    check_size(width, height)?;
    if rgba.len() != width * height * 4 {
        return Err("its colours are of a kind that is not read".into());
    }
    Ok(Picture {
        size: [width as u32, height as u32],
        rgba,
    })
}

/// The PNG of a picture, packed fast rather than small.
pub fn encode(picture: &Picture) -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::new();
    let [width, height] = picture.size;
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.write_header()?.write_image_data(&picture.rgba)?;
    Ok(bytes)
}

/// How the texels of a picture are averaged into a smaller one.
#[derive(Clone, Copy, PartialEq)]
pub enum Content {
    /// Colours in sRGB, averaged as light.
    Color,
    /// Colours whose texels are cut out where their alpha is under this: what is cut
    /// out does not tint the rest, and the smaller pictures lose no more than the
    /// large one.
    Cutout(f32),
    /// Numbers: normals, roughness, metal.
    Data,
}

/// The picture of half the size.
fn halve(picture: &Picture, content: Content) -> Picture {
    let srgb = content != Content::Data;
    let light: [f32; 256] = std::array::from_fn(|i| {
        let value = i as f32 / 255.0;
        if srgb {
            value.powf(2.2)
        } else {
            value
        }
    });
    let back = |value: f32| {
        let value = if srgb { value.powf(1.0 / 2.2) } else { value };
        (value * 255.0 + 0.5) as u8
    };
    let [width, height] = picture.size.map(|side| side as usize);
    let size = picture.size.map(|side| (side / 2).max(1));
    let mut rgba = Vec::with_capacity(size[0] as usize * size[1] as usize * 4);
    for y in 0..size[1] as usize {
        for x in 0..size[0] as usize {
            let texels = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| {
                let (x, y) = ((2 * x + dx).min(width - 1), (2 * y + dy).min(height - 1));
                (y * width + x) * 4
            });
            let alphas = texels.map(|at| picture.rgba[at + 3]);
            let alpha: u32 = alphas.iter().map(|&alpha| u32::from(alpha)).sum();
            let shares = match content {
                Content::Cutout(_) if alpha > 0 => {
                    alphas.map(|share| f32::from(share) / alpha as f32)
                }
                _ => [0.25; 4],
            };
            for channel in 0..3 {
                let sum: f32 = texels
                    .iter()
                    .zip(shares)
                    .map(|(at, share)| share * light[usize::from(picture.rgba[at + channel])])
                    .sum();
                rgba.push(back(sum));
            }
            rgba.push(((alpha + 2) / 4) as u8);
        }
    }
    Picture { size, rgba }
}

/// Halves the picture until neither side is over `MAX_PICTURE_SIDE`.
pub fn shrink(picture: Picture, content: Content) -> Picture {
    shrink_to(picture, MAX_PICTURE_SIDE, content)
}

/// Halves the picture until neither side is over `side`.
pub fn shrink_to(mut picture: Picture, side: u32, content: Content) -> Picture {
    while picture.size[0].max(picture.size[1]) > side {
        picture = halve(&picture, content);
    }
    picture
}

/// How many levels a picture has, down to one texel.
pub fn level_count(picture: &Picture) -> u32 {
    picture.size[0].max(picture.size[1]).max(1).ilog2() + 1
}

/// The picture and the smaller ones that follow it, each half as wide and as high,
/// down to one texel, all in one buffer.
pub fn with_levels(picture: &Picture, content: Content) -> Vec<u8> {
    let mut data = picture.rgba.clone();
    let mut smaller = Vec::new();
    for _ in 1..level_count(picture) {
        let next = halve(smaller.last().unwrap_or(picture), content);
        smaller.push(next);
    }
    let share = |cut: f32| {
        let passing = picture.rgba.as_chunks::<4>().0.iter();
        passing.filter(|t| f32::from(t[3]) >= cut).count() as f32 / (data.len() / 4) as f32
    };
    // After all of them were made, so that the scales do not add up.
    if let Content::Cutout(cutoff) = content {
        let cut = cutoff * 255.0;
        let share = share(cut);
        for level in &mut smaller {
            keep_coverage(&mut level.rgba, share, cut);
        }
    }
    for level in smaller {
        data.extend(level.rgba);
    }
    data
}

/// A picture whose channels each come from a channel of another one, or are a
/// constant. It is as large as the largest of them.
pub fn combine(channels: [Channel; 4]) -> Picture {
    let mut size = [1, 1];
    for channel in &channels {
        if let Channel::Of { picture, .. } = channel {
            size = [0, 1].map(|axis| picture.size[axis].max(size[axis]));
        }
    }
    let mut rgba = Vec::with_capacity(size[0] as usize * size[1] as usize * 4);
    for y in 0..size[1] {
        for x in 0..size[0] {
            rgba.extend(channels.iter().map(|channel| match channel {
                Channel::Value(value) => *value,
                Channel::Of {
                    picture,
                    index,
                    scale,
                    bias,
                } => {
                    let at = |place: u32, axis: usize| {
                        (u64::from(place) * u64::from(picture.size[axis]) / u64::from(size[axis]))
                            as usize
                    };
                    let texel = at(y, 1) * picture.size[0] as usize + at(x, 0);
                    let value = f32::from(picture.rgba[texel * 4 + index]);
                    (value * scale + bias * 255.0 + 0.5) as u8
                }
            }));
        }
    }
    Picture { size, rgba }
}

/// Where a channel of a combined picture comes from.
#[derive(Clone, Copy)]
pub enum Channel<'a> {
    Value(u8),
    /// A channel times `scale`, plus `bias`, where 1 is the brightest.
    Of {
        picture: &'a Picture,
        index: usize,
        scale: f32,
        bias: f32,
    },
}
