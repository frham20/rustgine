//! Reads the pictures of a model, and brings them to the size and the channels
//! that it keeps.

use super::model::{Picture, MAX_PICTURE_SIDE};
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

/// Halves the picture until neither side is over `MAX_PICTURE_SIDE`. `srgb` is
/// whether its colours are averaged as light.
pub fn shrink(mut picture: Picture, srgb: bool) -> Picture {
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
    while picture.size[0].max(picture.size[1]) > MAX_PICTURE_SIDE {
        let [width, height] = picture.size.map(|side| side as usize);
        let size = picture.size.map(|side| (side / 2).max(1));
        let mut rgba = Vec::with_capacity(size[0] as usize * size[1] as usize * 4);
        for y in 0..size[1] as usize {
            for x in 0..size[0] as usize {
                let texels = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| {
                    let (x, y) = ((2 * x + dx).min(width - 1), (2 * y + dy).min(height - 1));
                    (y * width + x) * 4
                });
                for channel in 0..3 {
                    let sum: f32 = texels
                        .iter()
                        .map(|at| light[usize::from(picture.rgba[at + channel])])
                        .sum();
                    rgba.push(back(sum * 0.25));
                }
                let alpha: u32 = texels
                    .iter()
                    .map(|at| u32::from(picture.rgba[at + 3]))
                    .sum();
                rgba.push(((alpha + 2) / 4) as u8);
            }
        }
        picture = Picture { size, rgba };
    }
    picture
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
