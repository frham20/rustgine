//! Another spacing for a grid of heights.

use super::map::{grid_for, TerrainMap};
use crate::{rivers::layer::RiverLayer, roads::layer::RoadLayer};
use rayon::prelude::*;

/// What a sample of the new grid takes along one axis: samples of the old one, from
/// `first` on, and their shares.
struct Taps {
    first: usize,
    shares: Vec<f32>,
}

/// The cubic of Catmull and Rom: 1 at 0, and 0 at every other whole number.
fn cubic(x: f64) -> f64 {
    let x = x.abs();
    if x < 1.0 {
        (1.5 * x - 2.5) * x * x + 1.0
    } else if x < 2.0 {
        ((2.5 - 0.5 * x) * x - 4.0) * x + 2.0
    } else {
        0.0
    }
}

fn taps(from: usize, to: usize) -> Vec<Taps> {
    let (old, new) = ((from - 1) as f64, (to - 1) as f64);
    // A coarser grid takes the mean around each sample.
    let width = (old / new).max(1.0);
    (0..to)
        .map(|i| {
            let at = i as f64 * old / new;
            let low = (at - 2.0 * width).ceil() as i64;
            let high = (at + 2.0 * width).floor() as i64;
            let inside = |j: i64| j.clamp(0, from as i64 - 1) as usize;
            let first = inside(low);
            let mut shares = vec![0.0f64; inside(high) - first + 1];
            for j in low..=high {
                // The last sample goes on beyond the edge.
                shares[inside(j) - first] += cubic((j as f64 - at) / width);
            }
            let total: f64 = shares.iter().sum();
            Taps {
                first,
                shares: shares.iter().map(|share| (share / total) as f32).collect(),
            }
        })
        .collect()
}

/// Takes a square grid of `from` samples per side to one of `to`, over the same ground.
/// The samples that both have keep their value when the new grid is the finer one.
pub(super) fn resample(values: &[f32], from: usize, to: usize) -> Vec<f32> {
    let taps = taps(from, to);
    let mut wide = vec![0.0f32; from * to];
    wide.par_chunks_mut(to)
        .zip(values.par_chunks(from))
        .for_each(|(wide, row)| {
            for (value, tap) in wide.iter_mut().zip(&taps) {
                *value = (row[tap.first..].iter().zip(&tap.shares))
                    .map(|(v, share)| v * share)
                    .sum();
            }
        });
    let mut result = vec![0.0f32; to * to];
    result
        .par_chunks_mut(to)
        .zip(&taps)
        .for_each(|(result, tap)| {
            for (row, share) in wide.chunks(to).skip(tap.first).zip(&tap.shares) {
                for (value, v) in result.iter_mut().zip(row) {
                    *value += v * share;
                }
            }
        });
    result
}

impl TerrainMap {
    /// The same map with samples about `step_m` apart. The natural relief is the one that
    /// is taken over, and the rivers and roads are laid again: a finer grid follows them
    /// more closely.
    pub fn with_spacing(&self, step_m: f32) -> Self {
        let (cells, step_m) = grid_for(self.side_m(), step_m);
        let mut map = Self {
            cells,
            step_m,
            heights: std::sync::Arc::new(resample(
                self.natural(),
                self.samples() as usize,
                cells as usize + 1,
            )),
            trees: self.trees.clone(),
            roads: RoadLayer::default(),
            courses: RiverLayer::default(),
            ground: self.ground.clone(),
            paint: self.paint.clone(),
            ..*self
        };
        map.set_rivers(self.courses.network().clone());
        map.set_roads(self.roads.network().clone());
        map
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A finer grid passes through the samples that it had, and a slope stays one.
    #[test]
    fn a_finer_grid_keeps_its_samples() {
        let coarse: Vec<f32> = (0..81)
            .map(|i| ((i * 37) % 23) as f32 + (i / 9) as f32)
            .collect();
        let fine = resample(&coarse, 9, 33);
        for i in 0..81 {
            assert_eq!(fine[i / 9 * 4 * 33 + i % 9 * 4], coarse[i]);
        }
        let slope: Vec<f32> = (0..33 * 33).map(|i| 0.25 * (i % 33) as f32).collect();
        let halved = resample(&slope, 33, 17);
        assert!((halved[8 * 17 + 8] - 4.0).abs() < 1e-4);
    }
}
