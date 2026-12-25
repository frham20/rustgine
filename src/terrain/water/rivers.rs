//! The river courses along the runoff, with the level of the water down them.

use super::{Lakes, Relief, DRY, LAKE};
use crate::terrain::generator::hydrology::{Drainage, RiverParams};
use glam::Vec2;
use rayon::prelude::*;

/// A river stands at least this far under the banks beside it, in metres.
const FREEBOARD_M: f32 = 0.15;
/// What a river keeps of depth over a sill of its bed, where its banks allow.
const SILL_DEPTH_M: f32 = 0.1;

/// A short straight stretch of river.
pub(super) struct Reach {
    /// The ends of its course, in cells of the map.
    pub from: Vec2,
    pub to: Vec2,
    pub level_from: f32,
    pub level_to: f32,
    /// How fast it falls: metres of height for a metre of course.
    pub slope: f32,
    /// Half the width of the water and of the valley floor, in metres.
    pub half_width: f32,
    floor: f32,
    /// How strongly wet the floor beyond the banks is.
    flat: f32,
    pub kind: u8,
}

impl Reach {
    /// How far from the course the water may spread, in metres: past both banks.
    pub fn spread(&self, relief: &Relief) -> f32 {
        self.half_width + (3.0 * relief.step_m).max(self.half_width)
    }
}

/// The river courses, as the generator carves them.
pub(super) fn trace(
    relief: &Relief,
    rivers: &RiverParams,
    flow: &Drainage,
    area: &[f32],
    lakes: &Lakes,
) -> Vec<Reach> {
    const NONE: usize = usize::MAX;
    let (n, cell, sea) = (relief.samples, relief.step_m, relief.water_level);
    let (factor, fine) = (relief.factor as f32, relief.fine_step());
    let z = relief.coarse();
    let catchment = |i: usize| area[i] * cell * cell;
    let source = rivers.source_m2();
    let position = |i: usize| Vec2::new((i % n) as f32, (i / n) as f32) * factor;

    // Downstream first, like the drainage order.
    let nodes: Vec<usize> = flow
        .order
        .iter()
        .map(|&i| i as usize)
        .filter(|&i| catchment(i) >= source && lakes.level[i] == DRY && z[i] >= sea - 2.0)
        .collect();
    let count = nodes.len();
    let mut node_of = vec![NONE; z.len()];
    for (k, &i) in nodes.iter().enumerate() {
        node_of[i] = k;
    }
    let down: Vec<usize> = nodes
        .iter()
        .map(|&i| {
            let r = flow.receiver[i] as usize;
            if r == i {
                NONE
            } else {
                node_of[r]
            }
        })
        .collect();
    // The main stream above each node.
    let mut up = vec![NONE; count];
    for k in 0..count {
        let d = down[k];
        if d != NONE && (up[d] == NONE || area[nodes[k]] > area[nodes[up[d]]]) {
            up[d] = k;
        }
    }
    let channels: Vec<(f32, f32)> = nodes
        .iter()
        .map(|&i| rivers.channel(catchment(i)))
        .collect();

    // Eight flow directions draw staircases: relax each course.
    let relax = |course: &[Vec2]| -> Vec<Vec2> {
        (0..count)
            .map(|k| match (up[k], down[k]) {
                (NONE, _) | (_, NONE) => course[k],
                (u, d) => 0.25 * (course[u] + course[d]) + 0.5 * course[k],
            })
            .collect()
    };
    let mut course: Vec<Vec2> = nodes.iter().map(|&i| position(i)).collect();
    for _ in 0..4 {
        course = relax(&course);
    }
    // The direction across the course at a node.
    let across = |course: &[Vec2], k: usize| {
        let above = if up[k] == NONE { k } else { up[k] };
        let below = if down[k] == NONE { k } else { down[k] };
        (course[below] - course[above]).perp().normalize_or_zero()
    };
    // Move each node to the middle of the bottom of its channel, which the runoff
    // on a coarse grid only follows roughly.
    let centred: Vec<Vec2> = (0..count)
        .into_par_iter()
        .map(|k| {
            let (width, depth) = channels[k];
            let normal = across(&course, k);
            let reach = (0.5 * width / fine + factor).ceil() as i32;
            let heights: Vec<f32> = (-reach..=reach)
                .map(|t| relief.height(course[k] + normal * t as f32))
                .collect();
            let lowest = (0..heights.len())
                .min_by(|&a, &b| heights[a].total_cmp(&heights[b]))
                .unwrap_or(0);
            let bottom = heights[lowest] + 0.25 * depth;
            let (mut first, mut last) = (lowest, lowest);
            while first > 0 && heights[first - 1] <= bottom {
                first -= 1;
            }
            while last + 1 < heights.len() && heights[last + 1] <= bottom {
                last += 1;
            }
            course[k] + normal * (0.5 * (first + last) as f32 - reach as f32)
        })
        .collect();
    let course = relax(&centred);

    // The bed under each node, and the highest that the banks beside it hold.
    let banks: Vec<(f32, f32)> = (0..count)
        .into_par_iter()
        .map(|k| {
            let width = channels[k].0;
            let normal = across(&course, k);
            let reach = (0.5 * width / fine + (2.0 * factor).max(3.0)).ceil() as i32;
            let crest = |side: f32| {
                (0..=reach)
                    .map(|t| relief.height(course[k] + normal * (side * t as f32)))
                    .fold(f32::MIN, f32::max)
            };
            (
                relief.height(course[k]),
                crest(1.0).min(crest(-1.0)) - FREEBOARD_M,
            )
        })
        .collect();

    // A river that leaves a lake starts at its level.
    let mut fed = vec![DRY; count];
    for (i, &level) in lakes.level.iter().enumerate() {
        let r = flow.receiver[i] as usize;
        if level != DRY && node_of[r] != NONE {
            fed[node_of[r]] = fed[node_of[r]].max(level);
        }
    }
    // Half full, under its banks, and no higher than what feeds it. Sources first.
    let mut level = vec![0.0f32; count];
    for k in (0..count).rev() {
        let (bed, held) = banks[k];
        let mut at = (bed + 0.5 * channels[k].1).min(held);
        if up[k] != NONE {
            at = at.min(level[up[k]].max((bed + SILL_DEPTH_M).min(held)));
        }
        if fed[k] != DRY {
            at = fed[k].min(held.max(at));
        }
        level[k] = at;
    }

    // How fast the ground falls from each node to the next.
    let steepness: Vec<f32> = nodes
        .iter()
        .map(|&i| {
            let r = flow.receiver[i] as usize;
            (z[i] - z[r]).max(0.0) / ((position(i) - position(r)).length() * fine).max(1.0)
        })
        .collect();

    (0..count)
        .map(|k| {
            let (i, d) = (nodes[k], down[k]);
            let r = flow.receiver[i] as usize;
            let (width, depth) = channels[k];
            let (to, level_to) = if d != NONE {
                (course[d], level[d])
            } else if lakes.level[r] != DRY {
                (position(r), lakes.level[r])
            } else {
                (position(r), level[k].min((z[r] + 0.5 * depth).max(sea)))
            };
            let run = ((to - course[k]).length() * fine).max(cell);
            let fall = (level[k] - level_to).abs();
            // A bed may fall in steps and pools: the foam follows the slope over the
            // node and its neighbours, or it would show in stripes.
            let near = |other: usize| steepness[if other == NONE { k } else { other }];
            let broad = 0.25 * (near(up[k]) + near(d)) + 0.5 * steepness[k];
            let foam = ((broad - 0.08) / 0.4).clamp(0.0, 1.0);
            let flat = 1.0 - (steepness[k] / 0.08).clamp(0.0, 1.0);
            let km2 = catchment(i) / 1e6;
            Reach {
                from: course[k],
                to,
                level_from: level[k],
                level_to,
                slope: (fall / run).min(1.0),
                half_width: (0.5 * width).max(0.75 * fine),
                floor: 0.5 * width + rivers.size.min(3.0) * flat * 45.0 * km2.powf(0.4),
                flat,
                kind: LAKE + 1 + (foam * 253.0) as u8,
            }
        })
        .collect()
}

/// Lays the gravel and the wet floors of the rivers over `cover`, on the coarse
/// grid.
pub(super) fn cover(cover: &mut [u8], relief: &Relief, reaches: &[Reach]) {
    let (n, cell, factor) = (relief.samples, relief.step_m, relief.factor as f32);
    let ends = |reach: &Reach| (reach.from / factor, reach.to / factor);
    let bounds = |reach: &Reach| {
        let (from, to) = ends(reach);
        let radius = (reach.floor.max(reach.half_width) + 2.0 * cell) / cell;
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
                let bank = (0.8 * reach.half_width).max(1.5 * cell);
                for row in (low.y as usize).max(first)..=(high.y as usize).min(first + rows - 1) {
                    for x in low.x as usize..=high.x as usize {
                        let p = Vec2::new(x as f32, row as f32);
                        let t = ((p - from).dot(along) / length).clamp(0.0, 1.0);
                        let distance = (p - from - along * t).length() * cell;
                        let gravel = 1.0 - ((distance - half) / bank).clamp(0.0, 1.0);
                        let floor = (1.0 - distance / reach.floor).max(0.0);
                        // Patches of shingle over flat valley floors.
                        let wet = gravel.max(0.3 * reach.flat * (floor / 0.3).min(1.0));
                        let local = (row - first) * n + x;
                        cover[local] = cover[local].max((255.0 * wet) as u8);
                    }
                }
            }
        });
}
