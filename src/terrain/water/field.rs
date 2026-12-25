//! The surface of the water over the samples of the map, kept only in the blocks
//! that some river or lake comes near.
//!
//! The rivers and lakes give each sample within their reach the level that they
//! would have there. Water then floods from their middles over the ground that
//! is lower, and is brought down wherever it would stand above the ground beside
//! it, as it would run off there.

use super::{rivers::Reach, Lakes, Relief, DRY, LAKE};
use glam::{IVec2, UVec2, Vec2};
use rayon::prelude::*;
use std::{cmp::Reverse, collections::BinaryHeap};

/// Samples along each side of a block. It is `PATCH_CELLS` of the quadtree.
pub const TILE: usize = 32;
const NONE: u32 = u32::MAX;
/// The neighbours that the triangles of the ground join a sample to.
const JOINED: [IVec2; 6] = [
    IVec2::new(-1, 0),
    IVec2::new(1, 0),
    IVec2::new(0, -1),
    IVec2::new(0, 1),
    IVec2::new(-1, -1),
    IVec2::new(1, 1),
];
/// Water shallower than this is none.
const FILM_M: f32 = 0.01;
/// What a river may stand above the ground across from it, for the steps of its
/// own fall that the samples do not tell apart.
const LAP_M: f32 = 0.02;
/// How steeply a river may climb back upstream from where a bank holds it down.
const RECOVERY: f32 = 0.05;
/// A step to what is this close to straight down the current, as the cosine of
/// the angle, follows it.
const UPSTREAM_COS: f32 = 0.5;
/// A river that falls faster than this is a cascade, which runs thin over its
/// ground: its level between the nodes of its course would stand high over a
/// slope that hollows out between them.
const CASCADE_SLOPE: f32 = 0.2;
const CASCADE_DEPTH_M: f32 = 0.8;

/// Blocks of samples over the map, those that hold something.
struct Blocks<T> {
    /// Samples per side of the map.
    samples: usize,
    /// Blocks per side.
    side: usize,
    slots: Vec<u32>,
    /// `TILE * TILE` values for each block.
    values: Vec<T>,
}

impl<T: Copy> Blocks<T> {
    fn index(&self, x: usize, z: usize) -> Option<usize> {
        let slot = self.slots[z / TILE * self.side + x / TILE];
        (slot != NONE).then(|| slot as usize * TILE * TILE + z % TILE * TILE + x % TILE)
    }

    fn get(&self, x: usize, z: usize) -> Option<&T> {
        self.index(x, z).map(|i| &self.values[i])
    }
}

/// What a sample within reach of some water is given.
#[derive(Clone, Copy)]
struct Cell {
    level: f32,
    /// What the water falls from one sample to the next, along each axis: that
    /// much it may stand above its neighbour in that direction.
    fall: Vec2,
    /// The distance to the course that gave it, in metres.
    away: f32,
    /// 0 without water.
    kind: u8,
    wet: bool,
    /// Set once `contain` has its level.
    done: bool,
}

const EMPTY: Cell = Cell {
    level: DRY,
    fall: Vec2::ZERO,
    away: f32::MAX,
    kind: 0,
    wet: false,
    done: false,
};

/// The water over the samples of the map.
pub(super) struct Field {
    water: Blocks<(f32, u8)>,
}

impl Field {
    pub(super) fn at(&self, x: usize, z: usize) -> Option<(f32, u8)> {
        let n = self.water.samples;
        if x >= n || z >= n {
            return None;
        }
        (self.water.get(x, z).copied()).filter(|&(level, _)| level != DRY)
    }

    pub(super) fn wet_tiles(&self) -> impl Iterator<Item = UVec2> + '_ {
        let side = self.water.side;
        (0..side * side)
            .filter(move |&i| {
                let slot = self.water.slots[i];
                slot != NONE
                    && self.water.values[slot as usize * TILE * TILE..][..TILE * TILE]
                        .iter()
                        .any(|&(level, _)| level != DRY)
            })
            .map(move |i| UVec2::new((i % side) as u32, (i / side) as u32))
    }

    pub(super) fn new(relief: &Relief, lakes: &Lakes, reaches: &[Reach]) -> Self {
        let mut cells = lay(relief, lakes, reaches);
        flood(relief, &mut cells, lakes, reaches);
        contain(relief, &mut cells);
        let n = relief.fine_samples;
        let lowest = relief.water_level + 0.02;
        let side = cells.side;
        let mut values = vec![(DRY, 0); cells.values.len()];
        for (block, &slot) in cells.slots.iter().enumerate() {
            if slot == NONE {
                continue;
            }
            let first = slot as usize * TILE * TILE;
            for local in 0..TILE * TILE {
                let cell = cells.values[first + local];
                let x = block % side * TILE + local % TILE;
                let z = block / side * TILE + local / TILE;
                if cell.wet && cell.level > lowest && cell.level > relief.fine[z * n + x] + FILM_M {
                    values[first + local] = (cell.level, cell.kind);
                }
            }
        }
        Self {
            water: Blocks {
                samples: n,
                side,
                slots: cells.slots,
                values,
            },
        }
    }
}

/// Gives the samples within reach of the lakes and the rivers their level.
fn lay(relief: &Relief, lakes: &Lakes, reaches: &[Reach]) -> Blocks<Cell> {
    let (n, fine) = (relief.fine_samples, relief.fine_step());
    let (coarse, factor) = (relief.samples, relief.factor as usize);
    // The lakes, and two cells of the coarse grid around them, for their shores.
    let mut lake = lakes.level.clone();
    for _ in 0..2 {
        let inner = lake.clone();
        for (i, level) in lake.iter_mut().enumerate() {
            if *level != DRY {
                continue;
            }
            let (x, z) = ((i % coarse) as isize, (i / coarse) as isize);
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let (x, z) = (x + dx, z + dz);
                    let last = coarse as isize - 1;
                    if (0..=last).contains(&x) && (0..=last).contains(&z) {
                        *level = level.max(inner[z as usize * coarse + x as usize]);
                    }
                }
            }
        }
    }

    let side = n.div_ceil(TILE);
    let mut bins: Vec<Vec<&Reach>> = vec![Vec::new(); side * side];
    let mut used = vec![false; side * side];
    let last = Vec2::splat((n - 1) as f32);
    let bounds = |reach: &Reach| {
        let radius = reach.spread(relief) / fine;
        let low = (reach.from.min(reach.to) - radius).clamp(Vec2::ZERO, last);
        let high = (reach.from.max(reach.to) + radius).clamp(Vec2::ZERO, last);
        (low.ceil().as_uvec2(), high.floor().as_uvec2())
    };
    for reach in reaches {
        let (low, high) = bounds(reach);
        for z in low.y as usize / TILE..=high.y as usize / TILE {
            for x in low.x as usize / TILE..=high.x as usize / TILE {
                bins[z * side + x].push(reach);
                used[z * side + x] = true;
            }
        }
    }
    for (i, _) in lake.iter().enumerate().filter(|(_, &level)| level != DRY) {
        // A sample of the coarse grid stands for those of the map around it.
        let around = |c: usize| {
            let low = (c * factor).saturating_sub(factor / 2) / TILE;
            (low, (c * factor + factor / 2).min(n - 1) / TILE)
        };
        let ((x0, x1), (z0, z1)) = (around(i % coarse), around(i / coarse));
        for z in z0..=z1 {
            for x in x0..=x1 {
                used[z * side + x] = true;
            }
        }
    }

    let mut slots = vec![NONE; side * side];
    let blocks: Vec<usize> = (0..side * side).filter(|&i| used[i]).collect();
    for (slot, &block) in blocks.iter().enumerate() {
        slots[block] = slot as u32;
    }
    let mut values = vec![EMPTY; blocks.len() * TILE * TILE];
    values
        .par_chunks_mut(TILE * TILE)
        .zip(&blocks)
        .for_each(|(values, &block)| {
            let origin = UVec2::new((block % side) as u32, (block / side) as u32) * TILE as u32;
            for reach in &bins[block] {
                let (low, high) = bounds(reach);
                let low = low.max(origin);
                let high = high
                    .min(origin + TILE as u32 - 1)
                    .min(UVec2::splat(n as u32 - 1));
                let along = reach.to - reach.from;
                let length = along.length_squared().max(1e-6);
                let spread = reach.spread(relief);
                let fall = along.normalize_or_zero() * reach.slope * fine;
                for z in low.y..=high.y {
                    for x in low.x..=high.x {
                        let p = Vec2::new(x as f32, z as f32);
                        let t = ((p - reach.from).dot(along) / length).clamp(0.0, 1.0);
                        let away = (p - reach.from - along * t).length() * fine;
                        let local = (z - origin.y) as usize * TILE + (x - origin.x) as usize;
                        let cell = &mut values[local];
                        if away <= spread && away < cell.away {
                            let mut level =
                                reach.level_from + (reach.level_to - reach.level_from) * t;
                            if reach.slope > CASCADE_SLOPE {
                                let ground = relief.fine[z as usize * n + x as usize];
                                level = level.min(ground + CASCADE_DEPTH_M);
                            }
                            *cell = Cell {
                                level,
                                fall,
                                away,
                                kind: reach.kind,
                                ..EMPTY
                            };
                        }
                    }
                }
            }
            for (local, cell) in values.iter_mut().enumerate() {
                let x = origin.x as usize + local % TILE;
                let z = origin.y as usize + local / TILE;
                if x >= n || z >= n {
                    continue;
                }
                let at = |v: usize| ((v + factor / 2) / factor).min(coarse - 1);
                let level = lake[at(z) * coarse + at(x)];
                // The lake, unless its river has already fallen below it.
                if level != DRY && (cell.kind == 0 || relief.fine[z * n + x] < level) {
                    *cell = Cell {
                        level,
                        fall: Vec2::ZERO,
                        away: 0.0,
                        kind: LAKE,
                        ..EMPTY
                    };
                }
            }
        });
    Blocks {
        samples: n,
        side,
        slots,
        values,
    }
}

/// Wets what the water of the lakes and of the courses reaches over lower ground.
fn flood(relief: &Relief, cells: &mut Blocks<Cell>, lakes: &Lakes, reaches: &[Reach]) {
    let n = cells.samples;
    let mut open = Vec::new();
    let wet = |cells: &mut Blocks<Cell>, open: &mut Vec<IVec2>, x: usize, z: usize| {
        let Some(i) = cells.index(x, z) else {
            return;
        };
        let cell = &mut cells.values[i];
        if !cell.wet && cell.kind != 0 && relief.fine[z * n + x] < cell.level {
            cell.wet = true;
            open.push(IVec2::new(x as i32, z as i32));
        }
    };
    let (coarse, factor) = (relief.samples, relief.factor as usize);
    for (i, _) in lakes.level.iter().enumerate().filter(|(_, &l)| l != DRY) {
        wet(cells, &mut open, i % coarse * factor, i / coarse * factor);
    }
    for reach in reaches {
        let along = reach.to - reach.from;
        let steps = along.abs().max_element().ceil().max(1.0);
        for k in 0..=steps as u32 {
            let p = (reach.from + along * (k as f32 / steps)).round();
            if p.min_element() >= 0.0 && p.max_element() < n as f32 {
                wet(cells, &mut open, p.x as usize, p.y as usize);
            }
        }
    }
    while let Some(p) = open.pop() {
        for step in JOINED {
            let q = p + step;
            if q.min_element() >= 0 && q.max_element() < n as i32 {
                wet(cells, &mut open, q.x as usize, q.y as usize);
            }
        }
    }
}

/// Brings the water down until none of it stands above the dry ground beside it,
/// but for its own fall to what is downstream: it would run off there. The lowest
/// first, so that each sample is held by those that are done, and by the dry ground
/// around it. Up the current, a river also keeps the difference that its courses gave
/// two samples of water, and recovers a little, or one low bank would empty it for
/// hundreds of metres.
fn contain(relief: &Relief, cells: &mut Blocks<Cell>) {
    let n = cells.samples;
    let ground = |p: IVec2| relief.fine[p.y as usize * n + p.x as usize];
    let inside = |p: IVec2| p.min_element() >= 0 && p.max_element() < n as i32;
    // What `cell` may stand above what is one `step` from it. Nothing upstream or
    // across the current.
    let above = |cell: &Cell, step: IVec2| {
        if cell.kind == LAKE {
            0.0
        } else {
            cell.fall.dot(step.as_vec2()).max(0.0) + LAP_M
        }
    };
    let asked: Vec<f32> = cells.values.iter().map(|cell| cell.level).collect();
    let rise = RECOVERY * relief.fine_step();
    let mut queue = BinaryHeap::new();
    let side = cells.side;
    for (block, &slot) in cells.slots.iter().enumerate() {
        if slot == NONE {
            continue;
        }
        for local in 0..TILE * TILE {
            let cell = cells.values[slot as usize * TILE * TILE + local];
            if !cell.wet {
                continue;
            }
            let p = IVec2::new(
                (block % side * TILE + local % TILE) as i32,
                (block / side * TILE + local / TILE) as i32,
            );
            let held = JOINED
                .into_iter()
                .filter(|&step| inside(p + step))
                .filter(|&step| {
                    let q = p + step;
                    !(cells.get(q.x as usize, q.y as usize)).is_some_and(|cell| cell.wet)
                })
                .map(|step| ground(p + step).max(relief.water_level) + above(&cell, step))
                .fold(cell.level, f32::min);
            queue.push(Reverse((ordered(held), p.y, p.x)));
        }
    }
    while let Some(Reverse((level, z, x))) = queue.pop() {
        let (p, level) = (IVec2::new(x, z), from_ordered(level));
        let Some(i) = cells.index(x as usize, z as usize) else {
            continue;
        };
        let from = &mut cells.values[i];
        if from.done {
            continue;
        }
        from.done = true;
        from.level = from.level.min(level);
        let (lake, from_level) = (from.kind == LAKE, from.level);
        let holds = from_level.max(ground(p)).max(relief.water_level);
        let wet = from_level > ground(p) + FILM_M;
        for step in JOINED {
            let q = p + step;
            if !inside(q) {
                continue;
            }
            let Some(cell) = cells.get(q.x as usize, q.y as usize) else {
                continue;
            };
            if !cell.wet || cell.done {
                continue;
            }
            // A river that has fallen away from a lake does not drain it, but the
            // ground that it leaves dry holds it as any other.
            let held = if cell.kind == LAKE && !lake {
                if wet {
                    continue;
                }
                ground(p).max(relief.water_level)
            } else if cell.kind != LAKE && wet {
                let own = above(cell, -step);
                let along = cell
                    .fall
                    .normalize_or_zero()
                    .dot(-step.as_vec2().normalize());
                holds
                    + if along > UPSTREAM_COS {
                        let j = cells.index(q.x as usize, q.y as usize);
                        let given = j.map_or(0.0, |j| asked[j]) - asked[i];
                        own.max(given + LAP_M) + rise
                    } else {
                        own
                    }
            } else {
                holds + above(cell, -step)
            };
            if held < cell.level {
                queue.push(Reverse((ordered(held), q.y, q.x)));
            }
        }
    }
}

/// An integer that sorts like the number, and back.
fn ordered(value: f32) -> i32 {
    let bits = value.to_bits() as i32;
    bits ^ (((bits >> 31) as u32) >> 1) as i32
}

fn from_ordered(value: i32) -> f32 {
    f32::from_bits((value ^ (((value >> 31) as u32) >> 1) as i32) as u32)
}
