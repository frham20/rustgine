//! The stretches of the rivers as the water of the map follows them: their courses with
//! the level of their water, from the shape of the rivers.

use super::{Relief, LAKE};
use crate::rivers::shape::Shape;
use glam::Vec2;
use rayon::prelude::*;

/// A short straight stretch of river, from upstream to downstream.
pub(super) struct Reach {
    /// The ends of its course, in cells of the map.
    pub from: Vec2,
    pub to: Vec2,
    pub level_from: f32,
    pub level_to: f32,
    /// How fast it falls: metres of height for a metre of course.
    pub slope: f32,
    /// Half the width of the water, and of the gravel beside it, in metres.
    pub half_width: f32,
    shore: f32,
    pub kind: u8,
}

impl Reach {
    /// How far from the course the water may spread, in metres: past both banks.
    pub fn spread(&self, relief: &Relief) -> f32 {
        self.half_width + (3.0 * relief.step_m).max(self.half_width)
    }
}

/// The stretches of all the rivers of `shape`.
pub(super) fn reaches(relief: &Relief, shape: &Shape) -> Vec<Reach> {
    let fine = relief.fine_step();
    // The map is centred on the origin, and its samples are counted from a corner.
    let half = 0.5 * fine * (relief.fine_samples - 1) as f32;
    let cells = |at: Vec2| (at + half) / fine;
    (shape.courses.par_iter())
        .flat_map_iter(|course| {
            course.stations.windows(2).map(move |pair| {
                let (up, down) = if course.forward {
                    (&pair[0], &pair[1])
                } else {
                    (&pair[1], &pair[0])
                };
                let run = up.at.distance(down.at).max(fine);
                let slope = ((up.y - down.y).abs() / run).min(1.0);
                let foam = ((slope - 0.08) / 0.4).clamp(0.0, 1.0);
                Reach {
                    from: cells(up.at),
                    to: cells(down.at),
                    level_from: up.y,
                    level_to: down.y,
                    slope,
                    half_width: (0.5 * (up.half + down.half)).max(0.75 * fine),
                    shore: 0.5 * (up.shore + down.shore),
                    kind: LAKE + 1 + (foam * 253.0) as u8,
                }
            })
        })
        .collect()
}

/// Lays the water and the gravel of the rivers over `cover`, on the coarse grid.
pub(super) fn cover(cover: &mut [u8], relief: &Relief, reaches: &[Reach]) {
    let (n, cell, factor) = (relief.samples, relief.step_m, relief.factor as f32);
    let ends = |reach: &Reach| (reach.from / factor, reach.to / factor);
    let bounds = |reach: &Reach| {
        let (from, to) = ends(reach);
        let radius = (reach.half_width + reach.shore + 2.0 * cell) / cell;
        let last = Vec2::splat((n - 1) as f32);
        let low = (from.min(to) - radius).clamp(Vec2::ZERO, last);
        let high = (from.max(to) + radius).clamp(Vec2::ZERO, last);
        (low.ceil().as_uvec2(), high.floor().as_uvec2())
    };
    /// Rows that one task paints.
    const BAND: usize = 32;
    let mut bins = vec![Vec::new(); n.div_ceil(BAND)];
    for reach in reaches {
        let (low, high) = bounds(reach);
        for bin in &mut bins[low.y as usize / BAND..=high.y as usize / BAND] {
            bin.push(reach);
        }
    }
    cover
        .par_chunks_mut(n * BAND)
        .zip(&bins)
        .enumerate()
        .for_each(|(band, (cover, reaches))| {
            let first = band * BAND;
            let rows = cover.len() / n;
            for reach in reaches {
                let (low, high) = bounds(reach);
                let (from, to) = ends(reach);
                let along = to - from;
                let length = along.length_squared().max(1e-6);
                let half = reach.half_width.max(0.5 * cell);
                let bank = reach.shore.max(1.5 * cell);
                for row in (low.y as usize).max(first)..=(high.y as usize).min(first + rows - 1) {
                    for x in low.x as usize..=high.x as usize {
                        let p = Vec2::new(x as f32, row as f32);
                        let t = ((p - from).dot(along) / length).clamp(0.0, 1.0);
                        let distance = (p - from - along * t).length() * cell;
                        let wet = 1.0 - ((distance - half) / bank).clamp(0.0, 1.0);
                        let local = (row - first) * n + x;
                        cover[local] = cover[local].max((255.0 * wet) as u8);
                    }
                }
            }
        });
}
