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

/// Fills `heights` with those of a run of rows.
fn unpack(bytes: &[u8], side: usize, heights: &mut [f32]) -> Result<(), String> {
    let count = heights.len();
    let planes = decompress_to_vec_with_limit(bytes, 4 * count)
        .ok()
        .filter(|planes| planes.len() == 4 * count)
        .ok_or("The heights are damaged.")?;
    let (first, rest) = planes.split_at(count);
    let (second, rest) = rest.split_at(count);
    let (third, fourth) = rest.split_at(count);
    // The row above, then each row in turn. What `expected` gives comes to this: a
    // height differs from the one above it by the sum of the differences of its row
    // up to it.
    let mut values = vec![0i32; side];
    for (row, out) in heights.chunks_mut(side).enumerate() {
        let start = row * side;
        let mut sum = 0i32;
        for (x, (value, height)) in values.iter_mut().zip(out).enumerate() {
            let at = start + x;
            let word = u32::from_le_bytes([first[at], second[at], third[at], fourth[at]]);
            sum = sum.wrapping_add((word >> 1) as i32 ^ -((word & 1) as i32));
            *value = value.wrapping_add(sum);
            *height = *value as f32 / PARTS;
        }
    }
    Ok(())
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
    for _ in (0..side).step_by(ROWS) {
        let length = file.word()? as usize;
        runs.push(file.take(length)?);
    }
    if !file.0.is_empty() {
        return Err(damaged.into());
    }
    // Written where they stay: a large map has hundreds of megabytes of them.
    let mut heights = vec![0.0; side * side];
    heights
        .par_chunks_mut(side * ROWS)
        .zip(runs)
        .try_for_each(|(out, run)| unpack(run, side, out))?;
    Ok(heights)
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
