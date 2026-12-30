//! The small picture of a texture that the interface shows where one is referred to.

use super::{file, Kind};
use crate::models::{model::Picture, picture};
use std::{fs, ops::Range, path::Path};

/// The PNG of the texture whose text is at `path`, `side` pixels square. It decodes
/// the whole picture, which is too slow for a frame: call it from a thread of its own.
pub fn png(path: &Path, side: u32) -> Result<Vec<u8>, String> {
    let (_, kind) = file::load_header(path)?;
    let source = file::picture_path(path).ok_or("The picture of the texture is missing.")?;
    let bytes = fs::read(source).map_err(|error| error.to_string())?;
    let small = fit(&picture::decode(&bytes)?, kind, side.max(1));
    picture::encode(&small).map_err(|error| error.to_string())
}

/// The picture in the middle of a clear square, its proportions kept. Each pixel is
/// the mean of the texels that it covers.
fn fit(source: &Picture, kind: Kind, side: u32) -> Picture {
    let longest = u64::from(source.size[0].max(source.size[1]));
    let size = source
        .size
        .map(|length| (u64::from(length) * u64::from(side) / longest).max(1) as u32);
    let margin = size.map(|length| (side - length) / 2);
    // The texels that the pixel `at` covers along an axis.
    let span = |at: u32, axis: usize| -> Range<usize> {
        let edge = |at: u32| {
            (u64::from(at) * u64::from(source.size[axis]) / u64::from(size[axis])) as usize
        };
        edge(at)..edge(at + 1).max(edge(at) + 1)
    };
    let mut rgba = vec![0; side as usize * side as usize * 4];
    for y in 0..size[1] {
        for x in 0..size[0] {
            let (mut colours, mut alphas, mut count) = ([0u64; 3], 0u64, 0u64);
            for row in span(y, 1) {
                for column in span(x, 0) {
                    let at = (row * source.size[0] as usize + column) * 4;
                    let texel = &source.rgba[at..at + 4];
                    // Only the alpha of a colour is an opacity.
                    let alpha = match kind {
                        Kind::Color => u64::from(texel[3]),
                        _ => 255,
                    };
                    for (channel, sum) in colours.iter_mut().enumerate() {
                        // A grayscale is read from its red.
                        let value = match kind {
                            Kind::Grayscale => texel[0],
                            _ => texel[channel],
                        };
                        *sum += u64::from(value) * alpha;
                    }
                    alphas += alpha;
                    count += 1;
                }
            }
            let at = ((y + margin[1]) * side + x + margin[0]) as usize * 4;
            for (channel, sum) in colours.into_iter().enumerate() {
                rgba[at + channel] = (sum / alphas.max(1)) as u8;
            }
            rgba[at + 3] = (alphas / count) as u8;
        }
    }
    Picture {
        size: [side; 2],
        rgba,
    }
}
