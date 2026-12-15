//! Depression filling, runoff direction and accumulation, rivers and lakes
//! (chantier E3).

use super::Progress;
use crate::terrain::map::TerrainMap;
use rayon::prelude::*;
use std::{cmp::Reverse, collections::BinaryHeap};

/// Offsets of the eight neighbours of a sample, straight ones first.
pub(super) const NEIGHBOURS: [(isize, isize); 8] = [
    (-1, 0),
    (1, 0),
    (0, -1),
    (0, 1),
    (-1, -1),
    (1, -1),
    (-1, 1),
    (1, 1),
];

/// How water leaves every sample. The edges of the map are the outlets, and a
/// hollow overflows at its lowest rim, so every path ends on an edge.
pub(super) struct Drainage {
    /// All samples, each one after the sample that it drains into.
    pub order: Vec<u32>,
    /// The neighbour that each sample drains into; itself for an outlet.
    pub receiver: Vec<u32>,
    /// The elevation of the water surface if every hollow were full.
    pub filled: Vec<f32>,
}

impl Drainage {
    /// The number of samples that drain through each sample, itself included.
    pub fn accumulate(&self) -> Vec<f32> {
        let mut area = vec![1.0f32; self.order.len()];
        for &i in self.order.iter().rev() {
            let r = self.receiver[i as usize];
            if r != i {
                area[r as usize] += area[i as usize];
            }
        }
        area
    }
}

/// Priority flood from the edges, then steepest descent to a flooded neighbour.
/// The result does not depend on the number of threads.
pub(super) fn drainage(heights: &[f32], samples: u32) -> Drainage {
    let n = samples as usize;
    let count = heights.len();
    assert_eq!(count, n * n);
    let (low, high) = heights
        .par_iter()
        .fold(
            || (f32::MAX, f32::MIN),
            |(low, high), &h| (low.min(h), high.max(h)),
        )
        .reduce(|| (f32::MAX, f32::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));

    // A queue of buckets by elevation, a few millimetres apart, which is much
    // faster than a binary heap on large maps.
    const BUCKETS: usize = 1 << 20;
    const NONE: u32 = u32::MAX;
    let scale = (BUCKETS - 1) as f32 / (high - low).max(1.0);
    let bucket = |h: f32| (((h - low) * scale) as usize).min(BUCKETS - 1);
    let mut head = vec![NONE; BUCKETS];
    let mut tail = vec![NONE; BUCKETS];
    let mut next = vec![NONE; count];
    let mut push = |i: usize, b: usize, next: &mut [u32], head: &mut [u32]| {
        if head[b] == NONE {
            head[b] = i as u32;
        } else {
            next[tail[b] as usize] = i as u32;
        }
        tail[b] = i as u32;
    };
    // The sample that the flood reached each sample from.
    let mut parent = vec![NONE; count];
    let mut filled = vec![0.0f32; count];
    for z in 0..n {
        let stride = if z == 0 || z == n - 1 { 1 } else { n - 1 };
        for x in (0..n).step_by(stride) {
            let i = z * n + x;
            parent[i] = i as u32;
            filled[i] = heights[i];
            push(i, bucket(heights[i]), &mut next, &mut head);
        }
    }
    // Ground at or below the level of the flood is crossed lowest first, and
    // in a fixed random order where it is flat, so that water follows the
    // bottom of a hollow instead of a straight line.
    let mut sunken = BinaryHeap::new();
    let mut order = Vec::with_capacity(count);
    let mut current = 0;
    while order.len() < count {
        let c = if let Some(Reverse((_, _, i))) = sunken.pop() {
            i as usize
        } else {
            while head[current] == NONE {
                current += 1;
            }
            let c = head[current] as usize;
            head[current] = next[c];
            c
        };
        order.push(c as u32);
        let (x, z) = ((c % n) as isize, (c / n) as isize);
        let level = filled[c];
        for (dx, dz) in NEIGHBOURS {
            let (nx, nz) = (x + dx, z + dz);
            if nx < 0 || nz < 0 || nx >= n as isize || nz >= n as isize {
                continue;
            }
            let i = nz as usize * n + nx as usize;
            if parent[i] != NONE {
                continue;
            }
            parent[i] = c as u32;
            filled[i] = heights[i].max(level);
            if heights[i] <= level {
                let tie = unit_hash(i as u32).to_bits();
                sunken.push(Reverse((ordered(heights[i]), tie, i as u32)));
            } else {
                push(i, bucket(filled[i]).max(current), &mut next, &mut head);
            }
        }
    }

    // Position of each sample in the order, reusing the queue links.
    let mut rank = next;
    for (position, &i) in order.iter().enumerate() {
        rank[i as usize] = position as u32;
    }
    let receiver = (0..count)
        .into_par_iter()
        .map(|c| {
            let outlet = parent[c] == c as u32;
            // Inside a hollow the water follows the flood back to the rim.
            if outlet || filled[c] > heights[c] {
                return parent[c];
            }
            let (x, z) = ((c % n) as isize, (c / n) as isize);
            let mut best = (0.0, parent[c]);
            for (k, (dx, dz)) in NEIGHBOURS.into_iter().enumerate() {
                let i = ((z + dz) * n as isize + x + dx) as usize;
                if rank[i] >= rank[c] {
                    continue;
                }
                let distance = if k < 4 { 1.0 } else { std::f32::consts::SQRT_2 };
                // A fixed jitter breaks up the straight lines that eight
                // directions draw across even slopes.
                let jitter = 0.7 + 0.6 * unit_hash(c as u32 * 8 + k as u32);
                let slope = (heights[c] - filled[i]) / distance * jitter;
                if slope > best.0 {
                    best = (slope, i as u32);
                }
            }
            best.1
        })
        .collect();
    Drainage {
        order,
        receiver,
        filled,
    }
}

/// An integer that sorts like the number.
fn ordered(value: f32) -> i32 {
    let bits = value.to_bits() as i32;
    bits ^ (((bits >> 31) as u32) >> 1) as i32
}

fn unit_hash(value: u32) -> f32 {
    let mut h = value.wrapping_mul(0x9E37_79B1);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EB_CA77);
    h ^= h >> 13;
    (h >> 8) as f32 / (1 << 24) as f32
}

/// The water drained through each sample, in the layout of `heights`: the number
/// of samples upstream, itself included, so multiply by the spacing squared for
/// an area. Water crosses hollows and leaves by the edges. Erosion (E2) works
/// from the same drainage.
// Chantier E3 calls this; erosion also needs the receivers and uses `drainage`.
#[allow(dead_code)]
pub fn flow_accumulation(heights: &[f32], samples: u32) -> Vec<f32> {
    drainage(heights, samples).accumulate()
}

/// Fills `map.flow` and carves river and lake beds.
pub fn route(_map: &mut TerrainMap, _progress: &Progress) {}
