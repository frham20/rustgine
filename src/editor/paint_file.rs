//! The paint of the ground of a map in a binary file beside its text. Painted ground is
//! mostly large runs of one value, which deflate packs well.
//!
//! Little-endian: the magic `RGPAINT` and a zero, a `u32` version, a `u32` count of
//! texels per side, then the layers of all texels and how much each covers, each as a
//! `u32` length and its bytes, and a `u64` checksum of all of it.

use crate::{
    models::file::{checksum, Reader, Writer},
    terrain::{
        ground::LAYERS,
        paint::{Paint, MAX_SIDE},
    },
};
use miniz_oxide::{deflate::compress_to_vec, inflate::decompress_to_vec_with_limit};

const MAGIC: &[u8; 8] = b"RGPAINT\0";
const VERSION: u32 = 1;
const LEVEL: u8 = 4;

/// The file of `paint`.
pub fn encode(paint: &Paint) -> Vec<u8> {
    let mut out = Writer::default();
    out.0.extend(MAGIC);
    out.word(VERSION);
    out.word(paint.side());
    for channel in 0..2 {
        let values: Vec<u8> = paint.texels().iter().map(|texel| texel[channel]).collect();
        let packed = compress_to_vec(&values, LEVEL);
        out.count(packed.len());
        out.0.extend(packed);
    }
    let sum = checksum(&out.0);
    out.long(sum);
    out.0
}

/// The paint of a file.
pub fn decode(bytes: &[u8]) -> Result<Paint, String> {
    let damaged = "The paint of the ground is damaged.";
    let end = bytes.len().checked_sub(8).ok_or(damaged)?;
    let (body, sum) = bytes.split_at(end);
    if Reader(sum).long()? != checksum(body) {
        return Err(damaged.into());
    }
    let mut file = Reader(body);
    if file.take(MAGIC.len())? != MAGIC {
        return Err("It is not a file of ground paint.".into());
    }
    if file.word()? != VERSION {
        return Err(
            "The paint of the ground is of a version that this program does not read.".into(),
        );
    }
    let side = file.word()?;
    if !(1..=MAX_SIDE).contains(&side) {
        return Err(damaged.into());
    }
    let count = (side as usize).pow(2);
    let mut channel = || -> Result<Vec<u8>, String> {
        let length = file.word()? as usize;
        decompress_to_vec_with_limit(file.take(length)?, count)
            .ok()
            .filter(|values| values.len() == count)
            .ok_or_else(|| damaged.into())
    };
    let (layers, covers) = (channel()?, channel()?);
    if !file.0.is_empty() || layers.iter().any(|&layer| usize::from(layer) >= LAYERS) {
        return Err(damaged.into());
    }
    let texels = layers
        .into_iter()
        .zip(covers)
        .map(|(a, b)| [a, b])
        .collect();
    Paint::new(side, texels).ok_or_else(|| damaged.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Paint comes back as it was saved, and a damaged file is refused.
    #[test]
    fn paint_is_packed_and_read_back() {
        let mut paint = Paint::blank(300.0);
        for (at, texel) in paint.row_mut(7).iter_mut().enumerate() {
            *texel = [(at % LAYERS) as u8, at as u8];
        }
        let bytes = encode(&paint);
        assert!(bytes.len() < 4096);
        assert!(decode(&bytes).unwrap() == paint);
        assert!(decode(&bytes[..bytes.len() - 1]).is_err());
    }
}
