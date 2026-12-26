//! The water above the water level of a generated map: the lakes in its hollows
//! and the rivers along its runoff. It follows from the current heights and the
//! river settings alone, so that an edit cannot leave water behind.
//!
//! Where the water goes is worked out on the grid of `flow_factor`; its surface
//! is laid on the samples of the map, where it never stands above the ground
//! beside it (`field`), and drawn by the patches of the quadtree (`patches`).

mod field;
pub mod patches;
mod rivers;

use super::{
    generator::{
        erosion::{Hollows, LAKE_AREA_M2},
        hydrology::{drainage, Drainage, RiverParams},
    },
    map::{flow_factor, DirtyRect, TerrainMap},
};
use field::Field;
use glam::{UVec2, Vec2};
use rayon::prelude::*;
use std::sync::Arc;

/// The level of a sample that carries no water.
pub const DRY: f32 = f32::MIN;
/// The kind of a lake sample. Rivers have the values above, for more foam.
pub const LAKE: u8 = 1;
/// Shallower hollows hold no lake, nor do those under a tenth of the smallest
/// lake of the generator, so that brush strokes do not leave puddles.
const LAKE_DEPTH_M: f32 = 1.0;
/// A lake that no river leaves stands this far under the level it would spill at.
const LAKE_FREEBOARD_M: f32 = 0.2;
/// The most that a lake stands over the ground that its river leaves it on.
const OUTLET_DEPTH_M: f32 = 0.4;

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
    fn find(relief: &Relief, rivers: &RiverParams, flow: &Drainage, area: &[f32]) -> Self {
        let (n, cell) = (relief.samples, relief.step_m);
        let z = relief.coarse();
        let mut level = vec![DRY; z.len()];
        let hollows = Hollows::find(flow, z, n);
        for hollow in 0..hollows.count() {
            let members = hollows.members(hollow);
            let surface = flow.filled[members[0]];
            if surface <= relief.water_level + 0.05
                || members.len() as f32 * cell * cell < 0.1 * LAKE_AREA_M2
                || !members.iter().any(|&i| surface - z[i] >= LAKE_DEPTH_M)
            {
                continue;
            }
            // What leaves the hollow by its largest way out.
            let inside: std::collections::HashSet<usize> = members.iter().copied().collect();
            let outflow = members
                .iter()
                .map(|&i| flow.receiver[i] as usize)
                .filter(|r| !inside.contains(r))
                .map(|r| area[r] * cell * cell)
                .fold(0.0f32, f32::max);
            // A river leaves over the sill with some depth, or the lake would
            // end short of it.
            let lift = if rivers.size > 0.0 && outflow >= rivers.source_m2() {
                (0.5 * rivers.channel(outflow).1).min(OUTLET_DEPTH_M)
            } else {
                -LAKE_FREEBOARD_M
            };
            for &i in members {
                level[i] = flow.filled[i] + lift;
            }
        }
        Self { level }
    }
}

impl Water {
    pub fn new(relief: Relief, rivers: &RiverParams) -> Self {
        let n = relief.samples;
        let flow = drainage(relief.coarse(), n as u32);
        let area = flow.accumulate();
        let lakes = Lakes::find(&relief, rivers, &flow, &area);
        let reaches = if rivers.size > 0.0 {
            rivers::trace(&relief, rivers, &flow, &area, &lakes)
        } else {
            Vec::new()
        };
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
        let water = Water::new(
            Relief::new(&map, map.heights.clone()),
            &RiverParams::default(),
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
