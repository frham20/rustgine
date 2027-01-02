//! The water above the water level of a map: the lakes in the hollows of a generated
//! one, and the rivers along their splines. It follows from the current heights, the
//! settings and the rivers alone, so that an edit cannot leave water behind.
//!
//! Where the lakes are is worked out on the grid of `flow_factor`; the surface
//! is laid on the samples of the map, where it never stands above the ground
//! beside it (`field`), and drawn by the patches of the quadtree (`patches`).

pub mod convert;
mod field;
pub mod patches;
mod rivers;

use super::{
    generator::{
        erosion::{Hollows, LAKE_AREA_M2},
        hydrology::{drainage, RiverParams},
    },
    map::{flow_factor, DirtyRect, TerrainMap},
};
use crate::rivers::shape::Shape;
use field::Field;
use glam::{UVec2, Vec2};
use rayon::prelude::*;
use std::{collections::HashMap, sync::Arc};

/// The level of a sample that carries no water.
pub const DRY: f32 = f32::MIN;
/// The kind of a lake sample. Rivers have the values above, for more foam.
pub const LAKE: u8 = 1;
/// Shallower hollows hold no lake, nor do those under a tenth of the smallest
/// lake of the generator, so that brush strokes do not leave puddles.
const LAKE_DEPTH_M: f32 = 1.0;
/// A lake that no river leaves stands this far under the level it would spill at.
const LAKE_FREEBOARD_M: f32 = 0.2;
/// How near its hollow a river has to start to leave a lake.
const OUTLET_REACH_M: f32 = 30.0;

/// The relief that the water runs over: that of a map, and of one sample in a few
/// of a dense one.
pub struct Relief {
    /// How many cells of the map one cell of the coarse grid spans.
    factor: u32,
    /// Samples per side of the coarse grid, and the distance between them.
    samples: usize,
    step_m: f32,
    /// The heights on the coarse grid. Empty where it is the grid of the map.
    coarse: Vec<f32>,
    /// Those of the samples of the map.
    fine: Arc<Vec<f32>>,
    fine_samples: usize,
    water_level: f32,
}

impl Relief {
    /// Takes `heights`, which are those of `map` or another relief on its grid.
    pub fn new(map: &TerrainMap, heights: Arc<Vec<f32>>) -> Self {
        let factor = flow_factor(map.cells, map.step_m);
        let samples = (map.cells / factor) as usize + 1;
        let (row, step) = (map.samples() as usize, factor as usize);
        let coarse = match factor {
            1 => Vec::new(),
            _ => (0..samples * samples)
                .into_par_iter()
                .map(|i| heights[i / samples * step * row + i % samples * step])
                .collect(),
        };
        Self {
            factor,
            samples,
            step_m: map.step_m * factor as f32,
            coarse,
            fine: heights,
            fine_samples: row,
            water_level: map.water_level,
        }
    }

    fn coarse(&self) -> &[f32] {
        match self.factor {
            1 => &self.fine,
            _ => &self.coarse,
        }
    }

    /// The distance between samples of the map.
    fn fine_step(&self) -> f32 {
        self.step_m / self.factor as f32
    }

    /// The bilinear height at a place given in cells of the map.
    fn height(&self, p: Vec2) -> f32 {
        let n = self.fine_samples;
        let p = p.clamp(Vec2::ZERO, Vec2::splat((n - 1) as f32));
        let (x, z) = ((p.x as usize).min(n - 2), (p.y as usize).min(n - 2));
        let (u, v) = (p.x - x as f32, p.y - z as f32);
        let at = |i: usize| self.fine[i];
        let near = at(z * n + x) + u * (at(z * n + x + 1) - at(z * n + x));
        let far = at((z + 1) * n + x) + u * (at((z + 1) * n + x + 1) - at((z + 1) * n + x));
        near + v * (far - near)
    }
}

/// The water of a map.
pub struct Water {
    /// See `Relief`.
    pub factor: u32,
    pub samples: usize,
    step_m: f32,
    /// How much of each sample of the coarse grid is water, gravel bank or wet
    /// floor, which keeps trees and grass away.
    pub cover: Vec<u8>,
    /// The surface over the samples of the map.
    field: Field,
}

/// The hollows that hold a lake, on the coarse grid.
struct Lakes {
    /// The level of the lake over each sample, or `DRY`.
    level: Vec<f32>,
}

impl Lakes {
    fn none(relief: &Relief) -> Self {
        Self {
            level: vec![DRY; relief.coarse().len()],
        }
    }

    fn find(relief: &Relief, shape: &Shape) -> Self {
        let (n, cell) = (relief.samples, relief.step_m);
        let z = relief.coarse();
        let flow = drainage(z, n as u32);
        let mut level = vec![DRY; z.len()];
        let hollows = Hollows::find(&flow, z, n);
        let outlets = outlets(relief, shape, &hollows);
        for hollow in 0..hollows.count() {
            let members = hollows.members(hollow);
            let surface = flow.filled[members[0]];
            if surface <= relief.water_level + 0.05
                || members.len() as f32 * cell * cell < 0.1 * LAKE_AREA_M2
                || !members.iter().any(|&i| surface - z[i] >= LAKE_DEPTH_M)
            {
                continue;
            }
            // A lake that a river leaves stands at the level of its water, over the sill
            // that it leaves by.
            let lift = outlets
                .get(&hollow)
                .map_or(-LAKE_FREEBOARD_M, |&(y, depth)| {
                    (y - surface).clamp(-LAKE_FREEBOARD_M, depth)
                });
            for &i in members {
                level[i] = flow.filled[i] + lift;
            }
        }
        Self { level }
    }
}

/// The level and the depth of the water of the highest river that leaves each hollow: one
/// that flows out of it, or starts beside it.
fn outlets(relief: &Relief, shape: &Shape, hollows: &Hollows) -> HashMap<usize, (f32, f32)> {
    let n = relief.samples;
    let half = 0.5 * relief.step_m * (n - 1) as f32;
    let cell_of = |at: Vec2| {
        let p = ((at + half) / relief.step_m).round();
        (p.min_element() >= 0.0 && p.max_element() < n as f32)
            .then(|| p.y as usize * n + p.x as usize)
    };
    let reach = (OUTLET_REACH_M / relief.step_m).ceil() as i32;
    let mut outlets: HashMap<usize, (f32, f32)> = HashMap::new();
    let mut leaves = |hollow: usize, y: f32, depth: f32| {
        let outlet = outlets.entry(hollow).or_insert((y, depth));
        if y > outlet.0 {
            *outlet = (y, depth);
        }
    };
    for course in &shape.courses {
        let count = course.stations.len();
        let downstream = |i: usize| {
            let at = if course.forward { i } else { count - 1 - i };
            &course.stations[at]
        };
        let source = downstream(0);
        if let Some(cell) = cell_of(source.at) {
            if hollows.of(cell).is_none() {
                let (x, z) = ((cell % n) as i32, (cell / n) as i32);
                for dz in -reach..=reach {
                    for dx in -reach..=reach {
                        let (x, z) = (x + dx, z + dz);
                        if x >= 0 && z >= 0 && x < n as i32 && z < n as i32 {
                            if let Some(hollow) = hollows.of(z as usize * n + x as usize) {
                                leaves(hollow, source.y, source.depth);
                            }
                        }
                    }
                }
            }
        }
        let mut inside = None;
        for i in 0..count {
            let station = downstream(i);
            let now = cell_of(station.at).and_then(|cell| hollows.of(cell));
            if let (Some(hollow), None) = (inside, now) {
                leaves(hollow, station.y, station.depth);
            }
            inside = now;
        }
    }
    outlets
}

impl Water {
    /// The water of `relief`, which has the channels of the rivers of `shape`. The lakes are
    /// those of a map with `settings`.
    pub fn new(relief: Relief, settings: Option<&RiverParams>, shape: &Shape) -> Self {
        let n = relief.samples;
        let lakes = match settings {
            Some(_) => Lakes::find(&relief, shape),
            None => Lakes::none(&relief),
        };
        let reaches = rivers::reaches(&relief, shape);
        let mut cover = shores(&lakes, n);
        rivers::cover(&mut cover, &relief, &reaches);
        Self {
            factor: relief.factor,
            samples: n,
            step_m: relief.step_m,
            cover,
            field: Field::new(&relief, &lakes, &reaches),
        }
    }

    /// The level and the kind of the water over a sample of the map, if any.
    pub fn at(&self, x: u32, z: u32) -> Option<(f32, u8)> {
        self.field.at(x as usize, z as usize)
    }

    /// The level of the water over the sample of `map` that is the nearest to `p`, if any.
    pub fn level_at(&self, map: &TerrainMap, p: Vec2) -> Option<f32> {
        let sample = (p / map.step_m + 0.5 * map.cells as f32).round();
        if sample.min_element() < 0.0 || sample.max_element() > map.cells as f32 {
            return None;
        }
        self.at(sample.x as u32, sample.y as u32)
            .map(|(level, _)| level)
    }

    /// The blocks of `TILE` samples a side of the map that hold water.
    pub fn wet_tiles(&self) -> impl Iterator<Item = UVec2> + '_ {
        self.field.wet_tiles()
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

/// The cover of the lakes: their water, and a strip of shingle around each.
fn shores(lakes: &Lakes, n: usize) -> Vec<u8> {
    let mut cover = vec![0; lakes.level.len()];
    let mut shores: Vec<usize> = (0..cover.len())
        .filter(|&i| lakes.level[i] != DRY)
        .collect();
    for &i in &shores {
        cover[i] = 255;
    }
    for share in [230, 120] {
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
                if nx < n && nz < n && cover[j] == 0 {
                    cover[j] = share;
                    next.push(j);
                }
            }
        }
        shores = next;
    }
    cover
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rivers::network::{RiverNetwork, Style};
    use crate::splines::network::Place;
    use glam::IVec2;

    /// A valley that falls toward +Z, with a dam across it that holds a lake, and a
    /// pit beside it that a groove lets the river into: no water stands above the
    /// ground beside it, on the samples of the map, where the ground is drawn.
    #[test]
    fn water_stands_under_its_banks() {
        let map = TerrainMap::from_fn(1000.0, 4.0, 10.0, |p| {
            let bed = 100.0 - 0.05 * p.y;
            let mut height = bed + 0.12 * p.x.abs();
            if (p.y - 260.0).abs() < 10.0 {
                height += 5.0;
            }
            if (p.x - 40.0).abs() < 24.0 && (p.y + 40.0).abs() < 24.0 {
                height -= 9.0;
            } else if (0.0..40.0).contains(&p.x) && (p.y + 40.0).abs() < 5.0 {
                height = height.min(bed + 0.1);
            }
            height
        });
        // A river down the valley to the dam, and another one beyond it.
        let mut network = RiverNetwork::default();
        let along = |z: f32| Place::Ground(Vec2::new(0.0, z));
        network.add(
            "Upper",
            Style::default(),
            &[along(-480.0), along(-150.0), along(150.0)],
        );
        network.add("Lower", Style::default(), &[along(320.0), along(480.0)]);
        let mut map = map;
        map.set_rivers(network);
        let water = Water::new(
            Relief::new(&map, map.heights.clone()),
            Some(&RiverParams::default()),
            map.courses.shape(),
        );
        let (mut lake, mut upstream) = (0, 0);
        let samples = map.samples() as i32;
        for z in 0..samples {
            for x in 0..samples {
                let Some((level, kind)) = water.at(x as u32, z as u32) else {
                    continue;
                };
                lake += u32::from(kind == LAKE);
                upstream += u32::from(kind != LAKE && z < samples / 3);
                // A river falls a little from one sample to the next, a lake not.
                let fall = if kind == LAKE { 0.0 } else { 0.05 * map.step_m };
                for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1)] {
                    let q = IVec2::new(x + dx, z + dz);
                    if q.min_element() < 0 || q.max_element() >= samples {
                        continue;
                    }
                    let (qx, qz) = (q.x as u32, q.y as u32);
                    if water.at(qx, qz).is_none() {
                        let over = level - map.height(qx, qz);
                        assert!(over <= fall + 0.05, "{over} m above the bank at {qx}, {qz}");
                    }
                }
            }
        }
        assert!(lake > 50, "{lake} samples of lake");
        assert!(upstream > 20, "{upstream} samples of river");
    }
}
