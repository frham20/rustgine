//! The heights of a map in a binary file beside its text: they are too many to be
//! text. They are kept to a 1 024th of a metre, which an `f32` holds exactly, so
//! that saving a map again does not move them. What is kept of each is what it differs
//! by from the plane through its neighbours, which deflate packs well, a run of rows
//! on each thread.
//!
//! Little-endian: the magic `RGHEIGHT`, a `u32` version, a `u32` count of cells, then
//! each run as a `u32` length and its bytes, and a `u64` checksum of all of it.

use crate::models::file::{checksum, Reader, Writer};
use miniz_oxide::{deflate::compress_to_vec, inflate::decompress_to_vec_with_limit};
use rayon::prelude::*;

const MAGIC: &[u8; 8] = b"RGHEIGHT";
const VERSION: u32 = 1;
/// What a metre is cut into.
const PARTS: f32 = 1024.0;
/// The rows of a run.
const ROWS: usize = 128;
const LEVEL: u8 = 4;

/// What the plane through the height before, the one above and the one before that
/// gives for the one at `at`, of rows of `side`.
fn expected(values: &[i32], side: usize, at: usize) -> i32 {
    match (at < side, at % side) {
        (true, 0) => 0,
        (true, _) => values[at - 1],
        (false, 0) => values[at - side],
        (false, _) => values[at - 1]
            .wrapping_add(values[at - side])
            .wrapping_sub(values[at - side - 1]),
    }
}

/// A run of rows: what each height differs by, its four bytes apart from each other.
fn pack(heights: &[f32], side: usize) -> Vec<u8> {
    let values: Vec<i32> = heights
        .iter()
        .map(|&height| (height * PARTS).round() as i32)
        .collect();
    let differences: Vec<u32> = (0..values.len())
        .map(|at| {
            let difference = values[at].wrapping_sub(expected(&values, side, at));
            // Those near zero, on either side of it, become small numbers.
            ((difference << 1) ^ (difference >> 31)) as u32
        })
        .collect();
    let planes: Vec<u8> = (0..4)
        .flat_map(|byte| {
            differences
                .iter()
                .map(move |value| value.to_le_bytes()[byte])
        })
        .collect();
    compress_to_vec(&planes, LEVEL)
}

/// The heights of a run of `count`.
fn unpack(bytes: &[u8], side: usize, count: usize) -> Result<Vec<f32>, String> {
    let planes = decompress_to_vec_with_limit(bytes, 4 * count)
        .ok()
        .filter(|planes| planes.len() == 4 * count)
        .ok_or("The heights are damaged.")?;
    let mut values = vec![0; count];
    for at in 0..count {
        let word = u32::from_le_bytes([0, 1, 2, 3].map(|byte| planes[byte * count + at]));
        let difference = (word >> 1) as i32 ^ -((word & 1) as i32);
        values[at] = expected(&values, side, at).wrapping_add(difference);
    }
    Ok(values.into_iter().map(|v| v as f32 / PARTS).collect())
}

/// The file of the heights of a map of `cells` a side.
pub fn encode(heights: &[f32], cells: u32) -> Vec<u8> {
    let side = cells as usize + 1;
    let runs: Vec<Vec<u8>> = heights
        .par_chunks(side * ROWS)
        .map(|run| pack(run, side))
        .collect();
    let mut out = Writer::default();
    out.0.extend(MAGIC);
    out.word(VERSION);
    out.word(cells);
    for run in runs {
        out.count(run.len());
        out.0.extend(run);
    }
    let sum = checksum(&out.0);
    out.long(sum);
    out.0
}

/// The heights of the file of a map of `cells` a side.
pub fn decode(bytes: &[u8], cells: u32) -> Result<Vec<f32>, String> {
    let damaged = "The heights are damaged.";
    let end = bytes.len().checked_sub(8).ok_or(damaged)?;
    let (body, sum) = bytes.split_at(end);
    if Reader(sum).long()? != checksum(body) {
        return Err(damaged.into());
    }
    let mut file = Reader(body);
    if file.take(MAGIC.len())? != MAGIC {
        return Err("It is not a file of heights.".into());
    }
    if file.word()? != VERSION {
        return Err("The heights are of a version that this program does not read.".into());
    }
    if file.word()? != cells {
        return Err("The heights are not those of a map of this size.".into());
    }
    let side = cells as usize + 1;
    let mut runs = Vec::new();
    for first in (0..side).step_by(ROWS) {
        let length = file.word()? as usize;
        runs.push((file.take(length)?, side * ROWS.min(side - first)));
    }
    if !file.0.is_empty() {
        return Err(damaged.into());
    }
    let runs: Vec<Vec<f32>> = runs
        .into_par_iter()
        .map(|(run, count)| unpack(run, side, count))
        .collect::<Result<_, _>>()?;
    Ok(runs.concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Heights come back to a 1 024th of a metre, and saving them again does not move
    /// them.
    #[test]
    fn heights_are_packed_and_read_back() {
        // More rows than a run has, with ground under zero.
        let cells = 200;
        let side = cells as usize + 1;
        let heights: Vec<f32> = (0..side * side)
            .map(|i| ((i % side) as f32 * 0.31).sin() * 40.0 - (i / side) as f32 * 0.7)
            .collect();
        let bytes = encode(&heights, cells);
        assert!(bytes.len() < 2 * heights.len());
        let read = decode(&bytes, cells).unwrap();
        let close = |(a, b): (&f32, &f32)| (a - b).abs() <= 0.5 / PARTS;
        assert!(read.len() == heights.len() && read.iter().zip(&heights).all(close));
        assert_eq!(decode(&encode(&read, cells), cells).unwrap(), read);
        assert!(decode(&bytes, cells + 8).is_err());
        assert!(decode(&bytes[..bytes.len() - 1], cells).is_err());
    }
}
