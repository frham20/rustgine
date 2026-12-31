//! The channels of the rivers, dug from the relief as it is without them.
//!
//! Across a river the bed is flat in the middle and rises to the edges of the water, then
//! to the top of the banks. Beyond the banks the ground that stands higher is cut back at
//! the slope of the river, and the ground that stands a little lower is raised under the
//! banks to hold the water. Where it falls too far, it is left as it is.
//!
//! The walls are cut no deeper than the river itself is sunk in the ground there. A river
//! that runs through a hill opens it, and one that lies at the bottom of a gorge leaves the
//! walls of the gorge standing.
//!
//! A sample depends on the natural relief and on the rivers alone. It can therefore be
//! worked out again anywhere, in any order, and goes back to the natural relief, to the
//! bit, once no river reaches it.

use super::shape::{Course, Shape, Station};
use crate::{
    splines::{
        curve::nearest,
        tiles::{Tiles, TILE},
    },
    terrain::{
        map::{DirtyRect, TerrainMap},
        math::smoothstep,
    },
};
use glam::{UVec2, Vec2};
use rayon::prelude::*;

/// The most that the ground is raised to hold the water, beyond which it fades out over as
/// much again.
pub(super) const LEVEE_M: f32 = 2.0;
/// The banks above the water widen over this many cells, and at least this far.
const LIP_CELLS: f32 = 1.5;
const LEAST_LIP_M: f32 = 2.0;
/// The flat top of a raised bank.
const RIM_M: f32 = 1.5;
/// The sides of a cut become steeper with the distance and end here.
const CUT_M: f32 = 40.0;
/// How deep the ground right beside a river that lies on the ground is still cut back, and
/// how far from its banks.
const TRIM_M: f32 = 1.0;
const TRIM_REACH_M: f32 = 6.0;
/// The rise over the run of the steepest walls that are left beside a river.
const WALL_SLOPE: f32 = 2.0;
/// The least half width of a channel, in cells: narrower ones would slip between samples.
const LEAST_HALF_CELLS: f32 = 0.75;
/// Where a river at the sea raises no bank.
pub(super) const SEA_M: f32 = 0.3;
/// The share of the depth of the river that is left at the edges of its water.
const EDGE_DEPTH: f32 = 0.15;

/// Half the width of the water as the grid can hold it.
pub fn half_width(station: &Station, step_m: f32) -> f32 {
    station.half.max(LEAST_HALF_CELLS * step_m)
}

/// How wide the bank is from the edge of the water to its top.
fn lip(step_m: f32) -> f32 {
    (LIP_CELLS * step_m).max(LEAST_LIP_M)
}

/// How far from the middle of a river the ground can differ from the natural one.
fn reach(station: &Station, step_m: f32) -> f32 {
    half_width(station, step_m) + lip(step_m) + CUT_M
}

/// What one river asks of a sample.
#[derive(Clone, Copy)]
struct Asked {
    /// The bed, for a sample under the water.
    bed: Option<f32>,
    /// The ground does not stand above this.
    ceiling: f32,
    /// The ground is raised to this, if it does not fall too far below it.
    floor: f32,
}

/// The profile at `away` metres from the middle of a river, over `natural` ground.
/// `beyond_end` is set past an end of a river that goes on nowhere, where no bank is raised.
fn profile(
    station: &Station,
    away: f32,
    beyond_end: bool,
    step_m: f32,
    water_level: f32,
    natural: f32,
) -> Asked {
    let half = half_width(station, step_m);
    let lip = lip(step_m);
    let top = station.y + station.bank;
    let edge = station.y - EDGE_DEPTH * station.depth;
    let raise = !beyond_end && station.y > water_level + SEA_M;
    if away <= half {
        let across = (away / half).powi(4);
        let bed = station.y - station.depth * (1.0 - (1.0 - EDGE_DEPTH) * across);
        return Asked {
            bed: Some(bed),
            ceiling: bed,
            floor: f32::MIN,
        };
    }
    let past = away - half;
    if past <= lip {
        let ramp = edge + (top - edge) * (past / lip);
        return Asked {
            bed: None,
            ceiling: ramp,
            floor: if raise { ramp } else { f32::MIN },
        };
    }
    let past = past - lip;
    let rise = |slope: f32| {
        if past >= CUT_M {
            f32::MAX
        } else {
            top + slope * past / (1.0 - past / CUT_M)
        }
    };
    // Both fade out, so that there is no step where the reach of the river ends.
    let allowed = station.cover.max(0.0) * (1.0 - smoothstep(0.5 * CUT_M, CUT_M, past))
        + TRIM_M * (1.0 - smoothstep(0.0, TRIM_REACH_M, past));
    let trimmed = natural - allowed;
    let fall = station.slope.max(0.3) * (past - RIM_M).max(0.0);
    Asked {
        bed: None,
        ceiling: rise(station.slope)
            .max(trimmed)
            .min(rise(WALL_SLOPE.max(station.slope))),
        floor: if raise { top - fall } else { f32::MIN },
    }
}

/// The height of a sample: `natural`, as the rivers around it have it.
#[derive(Clone, Copy)]
struct Sample {
    bed: f32,
    ceiling: f32,
    floor: f32,
}

impl Sample {
    const NONE: Self = Self {
        bed: f32::MAX,
        ceiling: f32::MAX,
        floor: f32::MIN,
    };

    fn add(&mut self, asked: Asked) {
        if let Some(bed) = asked.bed {
            self.bed = self.bed.min(bed);
        }
        self.ceiling = self.ceiling.min(asked.ceiling);
        self.floor = self.floor.max(asked.floor);
    }

    fn height(self, natural: f32) -> f32 {
        // In a channel, the bed has its way; a hole deeper than it stays.
        if self.bed != f32::MAX {
            return natural.min(self.bed);
        }
        let short = self.floor - natural;
        let raised = if short > 0.0 {
            natural + short * (1.0 - smoothstep(LEVEE_M, 2.0 * LEVEE_M, short))
        } else {
            natural
        };
        raised.min(self.ceiling)
    }
}

/// A segment of a course, from its station `from` to the next.
#[derive(Clone, Copy)]
struct Segment {
    course: u32,
    from: u32,
}

/// The samples that a segment reaches, as squares of the map plane.
fn extent(course: &Course, from: usize, step_m: f32) -> (Vec2, Vec2) {
    let (a, b) = (&course.stations[from], &course.stations[from + 1]);
    let reach = reach(a, step_m).max(reach(b, step_m)) + step_m;
    (a.at.min(b.at) - reach, a.at.max(b.at) + reach)
}

/// Writes the marked tiles of `heights` from the relief `natural` and the rivers of
/// `shape`, and returns the box that holds them.
pub fn carve(
    map: &TerrainMap,
    heights: &mut [f32],
    natural: &[f32],
    shape: &Shape,
    tiles: &Tiles,
) -> DirtyRect {
    let (samples, step_m, water_level) = (map.samples(), map.step_m, map.water_level);
    let origin = map.position(0, 0);
    let position = |at: UVec2| origin + at.as_vec2() * step_m;
    let side = tiles.side();
    // The segments by the tiles that they reach, those of a course together.
    let mut bins = vec![Vec::new(); (side * side) as usize];
    let tile_of = |at: Vec2| {
        (((at - origin) / step_m / TILE as f32).floor().as_ivec2())
            .clamp(glam::IVec2::ZERO, glam::IVec2::splat(side as i32 - 1))
            .as_uvec2()
    };
    for (course, of) in shape.courses.iter().enumerate() {
        for from in 0..of.stations.len() - 1 {
            let (min, max) = extent(of, from, step_m);
            let (low, high) = (tile_of(min), tile_of(max));
            for z in low.y..=high.y {
                for x in low.x..=high.x {
                    if tiles.is_marked(x, z) {
                        bins[(z * side + x) as usize].push(Segment {
                            course: course as u32,
                            from: from as u32,
                        });
                    }
                }
            }
        }
    }
    let row = samples as usize;
    let rects = heights
        .par_chunks_mut(row * TILE as usize)
        .enumerate()
        .map(|(z, band)| {
            let z = z as u32;
            let mut changed = DirtyRect::EMPTY;
            for x in (0..side).filter(|&x| tiles.is_marked(x, z)) {
                let min = UVec2::new(x, z) * TILE;
                let max = (min + TILE).min(UVec2::splat(samples));
                let size = max - min;
                let mut asked = vec![Sample::NONE; (size.x * size.y) as usize];
                // Of each course, the nearest of its segments to each sample.
                let segments = &bins[(z * side + x) as usize];
                let mut near = vec![(f32::MAX, 0u32, 0.0f32); asked.len()];
                for group in segments.chunk_by(|a, b| a.course == b.course) {
                    let course = &shape.courses[group[0].course as usize];
                    near.fill((f32::MAX, 0, 0.0));
                    for &Segment { from, .. } in group {
                        let (a, b) = (
                            &course.stations[from as usize],
                            &course.stations[from as usize + 1],
                        );
                        let (low, high) = extent(course, from as usize, step_m);
                        let local = |at: Vec2| {
                            ((at - position(min)) / step_m).clamp(Vec2::ZERO, size.as_vec2())
                        };
                        let (low, high) = (local(low).floor(), local(high).ceil());
                        for sz in low.y as u32..high.y as u32 {
                            for sx in low.x as u32..high.x as u32 {
                                let p = position(min + UVec2::new(sx, sz));
                                let (t, away) = nearest(a.at, b.at, p);
                                let i = (sz * size.x + sx) as usize;
                                if away < near[i].0 {
                                    near[i] = (away, from, t);
                                }
                            }
                        }
                    }
                    let last = course.stations.len() - 2;
                    for (i, &(away, from, t)) in near.iter().enumerate() {
                        if away == f32::MAX {
                            continue;
                        }
                        let from = from as usize;
                        let station = course.stations[from].lerp(&course.stations[from + 1], t);
                        if away > reach(&station, step_m) {
                            continue;
                        }
                        let beyond_end = (from == 0 && t <= 0.0 && !course.shared[0])
                            || (from == last && t >= 1.0 && !course.shared[1]);
                        let at = min + UVec2::new(i as u32 % size.x, i as u32 / size.x);
                        let ground = natural[(at.y * samples + at.x) as usize];
                        asked[i].add(profile(
                            &station,
                            away,
                            beyond_end,
                            step_m,
                            water_level,
                            ground,
                        ));
                    }
                }
                for sz in 0..size.y {
                    for sx in 0..size.x {
                        let at = min + UVec2::new(sx, sz);
                        let index = (at.y * samples + at.x) as usize;
                        let height = asked[(sz * size.x + sx) as usize].height(natural[index]);
                        band[(at.y - z * TILE) as usize * row + at.x as usize] = height;
                    }
                }
                changed = changed.union(DirtyRect { min, max });
            }
            changed
        });
    rects.reduce(|| DirtyRect::EMPTY, DirtyRect::union)
}

/// Marks what the rivers reach where `old` and `new` differ.
pub fn mark_changes(tiles: &mut Tiles, map: &TerrainMap, old: &Shape, new: &Shape) {
    let by_id = |shape: &Shape| -> std::collections::HashMap<_, _> {
        (shape.courses.iter().enumerate())
            .map(|(at, course)| (course.id, at))
            .collect()
    };
    for (shape, other) in [(old, new), (new, old)] {
        let known = by_id(other);
        for course in &shape.courses {
            let segments = course.stations.len() - 1;
            let (first, end) = match known.get(&course.id) {
                None => (0, segments),
                Some(&at) => differs(course, &other.courses[at]),
            };
            for from in first..end {
                let (min, max) = extent(course, from, map.step_m);
                tiles.mark_area(map, min, max);
            }
        }
    }
}

/// The segments of `course` that are not in `other`, between those that they have in
/// common at both ends.
fn differs(course: &Course, other: &Course) -> (usize, usize) {
    let (a, b) = (&course.stations, &other.stations);
    // How far along the river a station is says nothing of the ground under it.
    let same = |a: &Station, b: &Station| Station { s: b.s, ..*a } == *b;
    let segments = a.len() - 1;
    let shorter = a.len().min(b.len());
    let head = (a.iter().zip(b.iter()))
        .take_while(|(a, b)| same(a, b))
        .count()
        .min(shorter);
    if head == a.len() && head == b.len() && course.shared == other.shared {
        return (0, 0);
    }
    let tail = (a.iter().rev().zip(b.iter().rev()))
        .take_while(|(a, b)| same(a, b))
        .count()
        .min(shorter - head);
    // An end that another river joins or leaves changes the ground around it.
    let head = if course.shared[0] == other.shared[0] {
        head
    } else {
        0
    };
    let tail = if course.shared[1] == other.shared[1] {
        tail
    } else {
        0
    };
    let first = head.saturating_sub(1).min(segments);
    (first, (a.len() - tail).clamp(first, segments).max(first))
}
