//! What the rivers are in space: the curve of each on the map plane, the level of its water
//! along the way, its width and its depth, as stations a few metres apart. The ground, the
//! water and the tools all read the same stations, so they agree.
//!
//! Water only runs down. A river flows from its higher end to its lower one, and a point
//! that rests on the ground never stands above the points upstream of it: the channel is
//! then dug deeper there instead.

use super::{
    carve::{LEVEE_M, SEA_M},
    network::{Height, PointId, RiverNetwork},
};
use crate::splines::{
    curve::{self, Knot},
    network::PathId,
};
use glam::Vec2;
use rayon::prelude::*;
use std::{collections::BTreeMap, ops::Range};

/// About how far apart the stations are, in metres.
const STATION_M: f32 = 4.0;

/// A place along a river.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Station {
    pub at: Vec2,
    /// From the first point of the river to the last, of length 1.
    pub direction: Vec2,
    /// The level of the water.
    pub y: f32,
    /// How far it is from the first point of the river.
    pub s: f32,
    /// Half the width of the water.
    pub half: f32,
    pub depth: f32,
    /// How high the banks stand above the water.
    pub bank: f32,
    pub shore: f32,
    pub slope: f32,
    /// How far the natural ground stands over the banks in the middle of the river, negative
    /// where it falls short of them.
    pub cover: f32,
}

impl Station {
    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            at: self.at.lerp(other.at, t),
            direction: (self.direction.lerp(other.direction, t)).normalize_or(self.direction),
            y: mix(self.y, other.y),
            s: mix(self.s, other.s),
            half: mix(self.half, other.half),
            depth: mix(self.depth, other.depth),
            bank: mix(self.bank, other.bank),
            shore: mix(self.shore, other.shore),
            slope: mix(self.slope, other.slope),
            cover: mix(self.cover, other.cover),
        }
    }
}

/// A river from one end to the other.
#[derive(Clone, PartialEq, Debug)]
pub struct Course {
    pub id: PathId,
    pub stations: Vec<Station>,
    /// The station of each point of the river.
    pub knots: Vec<usize>,
    /// Whether the water flows from the first point to the last.
    pub forward: bool,
    /// Whether another stretch of river goes on from its first and from its last point.
    pub shared: [bool; 2],
}

impl Course {
    pub fn length(&self) -> f32 {
        self.stations.last().map_or(0.0, |last| last.s)
    }
}

/// What is wrong with a stretch of river.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Fault {
    /// The ground falls away too far for banks to hold the water.
    Unheld,
}

impl Fault {
    pub fn what(self) -> &'static str {
        match self {
            Self::Unheld => "The ground falls away: the banks cannot hold the water there.",
        }
    }
}

/// The rivers of a map in space.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Shape {
    pub courses: Vec<Course>,
    /// The stretches where the water cannot stand, by course and stations.
    pub faults: Vec<(Fault, usize, Range<usize>)>,
}

impl Shape {
    pub fn is_empty(&self) -> bool {
        self.courses.is_empty()
    }

    /// Whether a river of the box from `low` to `high` is not the same in `other`: one that
    /// came, left or changed.
    pub fn differs_within(&self, other: &Self, low: Vec2, high: Vec2) -> bool {
        let inside = |course: &Course| {
            (course.stations.iter()).any(|station| {
                let reach = station.half + station.shore + STATION_M;
                station.at.cmpge(low - reach).all() && station.at.cmple(high + reach).all()
            })
        };
        let missing = |from: &Self, within: &Self| {
            (from.courses.iter())
                .filter(|course| inside(course))
                .any(|course| !within.courses.contains(course))
        };
        missing(self, other) || missing(other, self)
    }

    /// Works out the rivers of `network` over `ground`, the relief as it is without them.
    pub fn new(
        network: &RiverNetwork,
        water_level: f32,
        ground: impl Fn(Vec2) -> f32 + Sync,
    ) -> Self {
        if network.is_empty() {
            return Self::default();
        }
        let uses = network.uses();
        let (levels, forward) = levels(network, water_level, &ground);
        let courses: Vec<Course> = (network.paths().par_iter().zip(&forward))
            .map(|(path, &forward)| {
                let mut points: Vec<_> = (path.points.iter())
                    .map(|id| network.points()[id])
                    .collect();
                // A river that ends on another, which goes on through that point, keeps its own
                // width and depth up to there: the factors of the point are the other's.
                let goes_through = |id| {
                    (uses[&id].iter())
                        .any(|&(other, at)| at > 0 && at + 1 < network.paths()[other].points.len())
                };
                let last = points.len() - 1;
                for (end, next) in [(0, 1), (last, last - 1)] {
                    if goes_through(path.points[end]) {
                        (points[end].width, points[end].depth) =
                            (points[next].width, points[next].depth);
                    }
                }
                let mut places: Vec<Vec2> = points.iter().map(|point| point.position).collect();
                let last = places.len() - 1;
                let before = 2.0 * places[0] - places[1];
                let after = 2.0 * places[last] - places[last - 1];
                places.insert(0, before);
                places.push(after);
                let (steps, knots) = curve::trace(&places, STATION_M);
                let style = path.style;
                let mut stations: Vec<Station> = (steps.iter())
                    .map(|&curve::Step { at, direction, s }| Station {
                        at,
                        direction,
                        y: 0.0,
                        s,
                        half: 0.5 * style.width_m,
                        depth: style.depth_m,
                        bank: style.bank_m,
                        shore: style.shore_m,
                        slope: style.slope,
                        cover: 0.0,
                    })
                    .collect();
                // The factors of the points go straight from each to the next.
                for (span, pair) in knots.windows(2).zip(points.windows(2)) {
                    // The station of a point between two spans is scaled once.
                    let (from, to) = (span[0], span[1]);
                    let first = if from == 0 { 0 } else { from + 1 };
                    let length = (steps[to].s - steps[from].s).max(1e-3);
                    for station in &mut stations[first..=to] {
                        let t = (station.s - steps[from].s) / length;
                        let mix = |a: f32, b: f32| a + (b - a) * t;
                        station.half *= mix(pair[0].width, pair[1].width);
                        station.depth *= mix(pair[0].depth, pair[1].depth);
                    }
                }
                let heights: Vec<Knot> = (knots.iter().zip(&path.points))
                    .map(|(&knot, id)| (steps[knot].s, levels[id]))
                    .collect();
                curve::profile(
                    &heights,
                    [None, None],
                    steps.iter().map(|step| step.s),
                    |i, y| stations[i].y = y,
                );
                for station in &mut stations {
                    station.cover = ground(station.at) - station.y - station.bank;
                }
                Course {
                    id: path.id,
                    stations,
                    knots,
                    forward,
                    shared: [0, last].map(|at| uses[&path.points[at]].len() > 1),
                }
            })
            .collect();
        let faults = (courses.par_iter().enumerate())
            .flat_map_iter(|(index, course)| {
                let mut faults: Vec<(Fault, usize, Range<usize>)> = Vec::new();
                for (i, station) in course.stations.iter().enumerate().skip(1) {
                    // The sea holds its own water.
                    let at_sea = station.y <= water_level + SEA_M;
                    if !at_sea && -station.cover > LEVEE_M + station.depth {
                        match faults.last_mut() {
                            Some((_, _, range)) if range.end == i - 1 => range.end = i,
                            _ => faults.push((Fault::Unheld, index, i - 1..i)),
                        }
                    }
                }
                faults
            })
            .collect();
        Self { courses, faults }
    }
}

/// The level of the water at every point, and for each path whether it flows from its first
/// point to its last.
fn levels(
    network: &RiverNetwork,
    water_level: f32,
    ground: &impl Fn(Vec2) -> f32,
) -> (BTreeMap<PointId, f32>, Vec<bool>) {
    // The level that each point would have on its own, under the banks of the deepest set of
    // its rivers, and no lower than the sea.
    let mut banks: BTreeMap<PointId, f32> = BTreeMap::new();
    for path in network.paths() {
        for &id in &path.points {
            let bank = banks.entry(id).or_insert(0.0);
            *bank = bank.max(path.style.bank_m);
        }
    }
    let mut levels: BTreeMap<PointId, f32> = (network.points().iter())
        .map(|(&id, point)| {
            let level = match point.height {
                Height::Auto => (ground(point.position) - banks[&id]).max(water_level),
                Height::Fixed(y) => y,
            };
            (id, level)
        })
        .collect();
    // A closed river, or one that is flat from end to end, flows as it was drawn.
    let forward: Vec<bool> = (network.paths().iter())
        .map(|path| levels[&path.points[0]] >= levels[&path.points[path.points.len() - 1]])
        .collect();
    let mut below: BTreeMap<PointId, Vec<PointId>> = BTreeMap::new();
    for (path, &forward) in network.paths().iter().zip(&forward) {
        for pair in path.points.windows(2) {
            let (from, to) = if forward {
                (pair[0], pair[1])
            } else {
                (pair[1], pair[0])
            };
            below.entry(from).or_default().push(to);
        }
    }
    // The lowest first: each point is then lowered by the lowest of those upstream of it. A
    // point with a height of its own keeps it, and passes it on.
    let mut order: Vec<(f32, PointId)> = levels.iter().map(|(&id, &y)| (y, id)).collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut done = std::collections::BTreeSet::new();
    let mut open = Vec::new();
    for (_, first) in order {
        let level = levels[&first];
        open.push(first);
        while let Some(id) = open.pop() {
            for &next in below.get(&id).into_iter().flatten() {
                let auto = network.points()[&next].height == Height::Auto;
                if auto && done.insert(next) {
                    let at = levels.get_mut(&next).expect("every point has a level");
                    *at = at.min(level);
                    open.push(next);
                }
            }
        }
    }
    (levels, forward)
}
