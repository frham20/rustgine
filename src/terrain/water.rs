//! The water above the water level of a generated map: the lakes in its hollows
//! and the rivers along its runoff. It follows from the current heights and the
//! river settings alone, so that an edit cannot leave water behind.

use super::{
    generator::{
        erosion::{Hollows, LAKE_AREA_M2},
        hydrology::{drainage, RiverParams},
    },
    map::{flow_factor, DirtyRect, TerrainMap},
};
use glam::Vec2;
use rayon::prelude::*;

/// The level of a sample that carries no water.
pub const DRY: f32 = f32::MIN;
/// The kind of a lake sample. Rivers have the values above, for more foam.
pub const LAKE: u8 = 1;
/// Shallower hollows hold no lake, nor do those under a tenth of the smallest
/// lake of the generator, so that brush strokes do not leave puddles.
const LAKE_DEPTH_M: f32 = 1.0;
/// Rows that one task paints.
const BAND: usize = 32;

/// The relief that the water runs over: that of a map, or of one sample in a few of a
/// dense one.
pub struct Relief {
    /// How many cells of the map one of its cells spans.
    factor: u32,
    /// Samples per side, and the distance between them.
    samples: usize,
    step_m: f32,
    heights: Vec<f32>,
    water_level: f32,
}

impl Relief {
    /// Takes `heights`, which are those of `map` or another relief on its grid.
    pub fn new(map: &TerrainMap, heights: &[f32]) -> Self {
        let factor = flow_factor(map.cells, map.step_m);
        let samples = (map.cells / factor) as usize + 1;
        let (row, step) = (map.samples() as usize, factor as usize);
        Self {
            factor,
            samples,
            step_m: map.step_m * factor as f32,
            heights: (0..samples * samples)
                .into_par_iter()
                .map(|i| heights[i / samples * step * row + i % samples * step])
                .collect(),
            water_level: map.water_level,
        }
    }
}

/// The water over the samples of a `Relief`.
pub struct Water {
    /// See `Relief`.
    pub factor: u32,
    pub samples: usize,
    step_m: f32,
    /// The elevation of the surface over each sample. Where it lies under the
    /// ground, or is `DRY`, there is no water.
    pub level: Vec<f32>,
    /// 0, `LAKE`, or 2 and above for a river.
    pub kind: Vec<u8>,
    /// How much of each sample is water, gravel bank or wet floor, which keeps
    /// trees and grass away.
    pub cover: Vec<u8>,
}

/// A short straight stretch of river. Positions are in samples.
struct Reach {
    from: Vec2,
    to: Vec2,
    level_from: f32,
    level_to: f32,
    /// Half the width of the water and of the valley floor, and the depth of the
    /// channel, in metres.
    half_width: f32,
    floor: f32,
    depth: f32,
    /// How strongly wet the floor beyond the banks is.
    flat: f32,
    kind: u8,
}

impl Water {
    pub fn new(relief: Relief, rivers: &RiverParams) -> Self {
        let (n, cell) = (relief.samples, relief.step_m);
        let z = &relief.heights;
        let flow = drainage(z, n as u32);
        let mut water = Self {
            factor: relief.factor,
            samples: n,
            step_m: cell,
            level: vec![DRY; z.len()],
            kind: vec![0; z.len()],
            cover: vec![0; z.len()],
        };

        let hollows = Hollows::find(&flow, z, n);
        let mut shores = Vec::new();
        for hollow in 0..hollows.count() {
            let members = hollows.members(hollow);
            let surface = flow.filled[members[0]];
            let area = members.len() as f32 * cell * cell;
            if surface <= relief.water_level + 0.05
                || area < 0.1 * LAKE_AREA_M2
                || !members.iter().any(|&i| surface - z[i] >= LAKE_DEPTH_M)
            {
                continue;
            }
            for &i in members {
                water.level[i] = surface;
                water.kind[i] = LAKE;
                water.cover[i] = 255;
            }
            shores.extend_from_slice(members);
        }
        // A strip of shingle around every lake.
        for (ring, cover) in [230, 120].into_iter().enumerate() {
            let mut next = Vec::new();
            for &i in &shores {
                let (x, row) = (i % n, i / n);
                for (nx, nz) in [
                    (x.wrapping_sub(1), row),
                    (x + 1, row),
                    (x, row.wrapping_sub(1)),
                    (x, row + 1),
                ] {
                    let j = nz.wrapping_mul(n).wrapping_add(nx);
                    if nx < n && nz < n && water.cover[j] == 0 {
                        water.cover[j] = cover;
                        // Lets the surface of the lake reach under its bank.
                        if ring == 0 {
                            water.level[j] = water.level[i];
                            water.kind[j] = LAKE;
                        }
                        next.push(j);
                    }
                }
            }
            shores = next;
        }

        if rivers.size > 0.0 {
            let reaches = trace(&relief, rivers, &flow, &water);
            water.paint(z, cell, &reaches);
        }
        water
    }

    /// Lays the rivers over the samples that they cover.
    fn paint(&mut self, z: &[f32], cell: f32, reaches: &[Reach]) {
        let n = self.samples;
        let bounds = |reach: &Reach| {
            let radius = (reach.floor.max(reach.half_width) + 2.0 * cell) / cell;
            let last = Vec2::splat((n - 1) as f32);
            let low = (reach.from.min(reach.to) - radius).clamp(Vec2::ZERO, last);
            let high = (reach.from.max(reach.to) + radius).clamp(Vec2::ZERO, last);
            (low.ceil().as_uvec2(), high.floor().as_uvec2())
        };
        let mut bins = vec![Vec::new(); n.div_ceil(BAND)];
        for reach in reaches {
            let (low, high) = bounds(reach);
            let (first, last) = (low.y as usize / BAND, high.y as usize / BAND);
            for bin in &mut bins[first..=last] {
                bin.push(reach);
            }
        }
        self.level
            .par_chunks_mut(n * BAND)
            .zip(self.kind.par_chunks_mut(n * BAND))
            .zip(self.cover.par_chunks_mut(n * BAND))
            .zip(&bins)
            .enumerate()
            .for_each(|(band, (((level, kind), cover), reaches))| {
                let first = band * BAND;
                let rows = level.len() / n;
                // How far outside the nearest channel each sample is.
                let mut nearest = vec![f32::MAX; level.len()];
                for reach in reaches {
                    let (low, high) = bounds(reach);
                    let along = reach.to - reach.from;
                    let length = along.length_squared().max(1e-6);
                    let half = reach.half_width.max(0.5 * cell);
                    let bank = (0.8 * reach.half_width).max(1.5 * cell);
                    for row in (low.y as usize).max(first)..=(high.y as usize).min(first + rows - 1)
                    {
                        for x in low.x as usize..=high.x as usize {
                            let p = Vec2::new(x as f32, row as f32);
                            let t = ((p - reach.from).dot(along) / length).clamp(0.0, 1.0);
                            let distance = (p - reach.from - along * t).length() * cell;
                            let (i, local) = (row * n + x, (row - first) * n + x);
                            let beyond = distance - half;
                            let gravel = 1.0 - (beyond / bank).clamp(0.0, 1.0);
                            let floor = (1.0 - distance / reach.floor).max(0.0);
                            // Patches of shingle over flat valley floors.
                            let wet = gravel.max(0.3 * reach.flat * (floor / 0.3).min(1.0));
                            cover[local] = cover[local].max((255.0 * wet) as u8);
                            if beyond > 0.0 || beyond >= nearest[local] || kind[local] == LAKE {
                                continue;
                            }
                            nearest[local] = beyond;
                            let surface =
                                reach.level_from + (reach.level_to - reach.level_from) * t;
                            // Water never stands higher than its channel is deep,
                            // as beside a bed that runs along a slope.
                            level[local] = surface.min(z[i] + reach.depth);
                            kind[local] = reach.kind;
                        }
                    }
                }
            });
    }

    /// Whether the water or its banks differ enough within `rect` from `before`,
    /// or from none at all, for the scenery there to be rebuilt. `rect` is in samples of
    /// the map.
    pub fn differs(&self, before: Option<&Self>, rect: DirtyRect) -> bool {
        let n = self.samples;
        let min = (rect.min / self.factor).as_usizevec2();
        let max = (rect.max.as_usizevec2() + self.factor as usize - 1) / self.factor as usize;
        (min.y..max.y.min(n)).any(|z| {
            let row = z * n + min.x..z * n + max.x.min(n);
            let new = self.cover[row.clone()].iter();
            match before {
                Some(before) => new
                    .zip(&before.cover[row])
                    .any(|(a, b)| a.abs_diff(*b) > 24),
                None => new.copied().any(|a| a != 0),
            }
        })
    }

    /// The share of `cover` in the square of `side` metres around `p`, 0 to 1.
    pub fn cover_at(&self, map: &TerrainMap, p: Vec2, side: f32) -> f32 {
        let n = self.samples as i32;
        let half = map.side_m() * 0.5;
        if p.abs().max_element() > half {
            return 0.0;
        }
        let at = (p + half) / self.step_m;
        let reach = 0.5 * side / self.step_m;
        let low = (at - reach).ceil().as_ivec2();
        let high = (at + reach).floor().as_ivec2().max(low);
        let (mut sum, mut count) = (0, 0);
        for z in low.y..=high.y {
            for x in low.x..=high.x {
                let i = z.clamp(0, n - 1) * n + x.clamp(0, n - 1);
                sum += u32::from(self.cover[i as usize]);
                count += 1;
            }
        }
        sum as f32 / (255 * count) as f32
    }
}

/// The river courses along the runoff, as the generator carves them.
fn trace(
    relief: &Relief,
    rivers: &RiverParams,
    flow: &super::generator::hydrology::Drainage,
    water: &Water,
) -> Vec<Reach> {
    const NONE: u32 = u32::MAX;
    let (n, cell, sea) = (relief.samples, relief.step_m, relief.water_level);
    let z = &relief.heights;
    let area = flow.accumulate();
    let catchment = |i: usize| area[i] * cell * cell;
    let source = rivers.source_m2();
    let position = |i: usize| Vec2::new((i % n) as f32, (i / n) as f32);

    // Downstream first, like the drainage order.
    let nodes: Vec<usize> = flow
        .order
        .iter()
        .map(|&i| i as usize)
        .filter(|&i| catchment(i) >= source && water.kind[i] != LAKE && z[i] >= sea - 2.0)
        .collect();
    let count = nodes.len();
    let mut node_of = vec![NONE; z.len()];
    for (k, &i) in nodes.iter().enumerate() {
        node_of[i] = k as u32;
    }
    let down: Vec<u32> = nodes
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
        let d = down[k] as usize;
        if down[k] != NONE && (up[d] == NONE || area[nodes[k]] > area[nodes[up[d] as usize]]) {
            up[d] = k as u32;
        }
    }

    let channels: Vec<(f32, f32)> = nodes
        .iter()
        .map(|&i| rivers.channel(catchment(i)))
        .collect();
    // Half full, and no higher than the lake or the river that feeds it.
    let mut level: Vec<f32> = nodes
        .iter()
        .zip(&channels)
        .map(|(&i, &(_, depth))| z[i] + 0.5 * depth)
        .collect();
    for (i, &kind) in water.kind.iter().enumerate() {
        let r = flow.receiver[i] as usize;
        if kind == LAKE && node_of[r] != NONE && water.level[i] > z[i] {
            let k = node_of[r] as usize;
            level[k] = level[k].min(water.level[i].max(z[r] + 0.1));
        }
    }
    for k in (0..count).rev() {
        if up[k] != NONE {
            level[k] = level[k].min(level[up[k] as usize].max(z[nodes[k]] + 0.15));
        }
    }

    // Eight flow directions draw staircases: relax each course.
    let mut course: Vec<Vec2> = nodes.iter().map(|&i| position(i)).collect();
    for _ in 0..4 {
        course = (0..count)
            .map(|k| match (up[k], down[k]) {
                (NONE, _) | (_, NONE) => course[k],
                (u, d) => 0.25 * (course[u as usize] + course[d as usize]) + 0.5 * course[k],
            })
            .collect();
    }

    (0..count)
        .map(|k| {
            let (i, d) = (nodes[k], down[k] as usize);
            let r = flow.receiver[i] as usize;
            let (width, depth) = channels[k];
            let (to, level_to) = if down[k] != NONE {
                (course[d], level[d])
            } else if water.kind[r] == LAKE {
                (position(r), water.level[r])
            } else {
                (position(r), level[k].min((z[r] + 0.5 * depth).max(sea)))
            };
            let run = (position(i) - position(r)).length().max(1.0) * cell;
            let slope = (z[i] - z[r]).max(0.0) / run;
            let foam = ((slope - 0.08) / 0.4).clamp(0.0, 1.0);
            let flat = 1.0 - (slope / 0.08).clamp(0.0, 1.0);
            let km2 = catchment(i) / 1e6;
            Reach {
                from: course[k],
                to,
                level_from: level[k],
                level_to,
                half_width: 0.5 * width,
                floor: 0.5 * width + rivers.size.min(3.0) * flat * 45.0 * km2.powf(0.4),
                depth,
                flat,
                kind: LAKE + 1 + (foam * 253.0) as u8,
            }
        })
        .collect()
}
