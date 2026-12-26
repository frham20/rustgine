//! The ground under the roads: dug and filled from the relief as it is without them.
//!
//! Beside a road each sample of the map takes the height of the nearest place on the
//! curve, so the ground is level across the road like the road itself. That level strip
//! is wider than the road by the diagonal of a cell, so that every triangle that the
//! road touches lies on it. Beyond, the ground may differ from the natural one by the
//! slope of the road's sides only, and past `BANK_M` not at all. Two roads that run side by
//! side at different heights each keep their own strip, up to where the lower one needs it.
//!
//! A sample depends on the natural relief and on the roads alone. It can therefore be
//! worked out again anywhere, in any order, and goes back to the natural relief, to the
//! bit, once no road reaches it.

use super::shape::{nearest, Line, Node, Section, Shape, Station};
use crate::terrain::map::{DirtyRect, TerrainMap};
use glam::{UVec2, Vec2};
use rayon::prelude::*;
use std::{f32::consts::SQRT_2, ops::Range};

/// How far under the deck the ground lies.
pub(super) const UNDER_M: f32 = 0.15;
/// The least that the ground stays under the deck, where the cells are too wide to follow
/// the curve of the road.
const CLEAR_M: f32 = 0.05;
/// The sides of a road become steeper with the distance and end here, however deep the
/// road is: a road does not shave the mountain across the valley.
const BANK_M: f32 = 120.0;
/// Side of the squares of samples that are worked out together.
const TILE: u32 = 16;
/// Stations of a road that are tested together against a tile.
const CHUNK: usize = 16;
/// The widest gap between the places across the deck where the ground is checked.
const ACROSS_M: f32 = 1.5;

/// More than the rounding of a position on the largest map.
const ROUNDING_M: f32 = 0.02;

/// How far from the natural relief the ground can be at `beyond` metres from the level
/// strip.
fn bank(beyond: f32, slope: f32) -> f32 {
    if beyond <= 0.0 {
        0.0
    } else if beyond >= BANK_M {
        f32::MAX
    } else {
        slope * beyond / (1.0 - beyond / BANK_M)
    }
}

/// How far from the middle of a road a sample can be a corner of a triangle that the deck
/// touches.
fn needed(section: &Section, step_m: f32) -> f32 {
    section.half + SQRT_2 * step_m
}

/// Half the width of the level strip.
fn strip(section: &Section, step_m: f32) -> f32 {
    section.half + section.shoulder + SQRT_2 * step_m
}

/// A box of the map plane.
#[derive(Clone, Copy)]
struct Extent {
    min: Vec2,
    max: Vec2,
}

impl Extent {
    fn of(points: impl Iterator<Item = Vec2>) -> Self {
        points.fold(
            Self {
                min: Vec2::INFINITY,
                max: Vec2::NEG_INFINITY,
            },
            |all, at| Self {
                min: all.min.min(at),
                max: all.max.max(at),
            },
        )
    }

    fn distance(&self, other: &Self) -> f32 {
        (self.min - other.max)
            .max(other.min - self.max)
            .max(Vec2::ZERO)
            .length()
    }

    /// The least and the most of `(p - from).dot(way)` over the places `p` of the box.
    fn along(&self, from: Vec2, way: Vec2) -> (f32, f32) {
        let middle = (0.5 * (self.min + self.max) - from).dot(way);
        let around = (0.5 * (self.max - self.min) + ROUNDING_M).dot(way.abs());
        (middle - around, middle + around)
    }
}

/// What a chunk is a part of.
enum Part<'a> {
    /// The segments of a road from these stations to the next ones.
    Road(&'a Line, Range<usize>),
    /// A place where roads end, for the ground that is behind all of them.
    Node(&'a Node),
    /// The deck of an intersection.
    Pad(&'a Node),
}

/// A piece of the roads that is near a tile or not as a whole.
struct Chunk<'a> {
    part: Part<'a>,
    extent: Extent,
    /// The heights of the ground under it.
    low: f32,
    high: f32,
    strip: f32,
    slope: f32,
}

impl<'a> Chunk<'a> {
    fn road(line: &'a Line, range: Range<usize>, step_m: f32) -> Self {
        let stations = &line.stations[range.start..=range.end];
        let extreme = |value: &dyn Fn(&Station) -> f32, pick: fn(f32, f32) -> f32| {
            stations.iter().map(value).reduce(pick).unwrap_or_default()
        };
        Self {
            extent: Extent::of(stations.iter().map(|station| station.at)),
            low: extreme(&|station| station.y, f32::min) - UNDER_M,
            high: extreme(&|station| station.y, f32::max) - UNDER_M,
            strip: extreme(&|station| strip(&station.section, step_m), f32::max),
            slope: extreme(&|station| station.section.slope, f32::min),
            part: Part::Road(line, range),
        }
    }

    fn node(node: &'a Node, step_m: f32) -> Self {
        if !node.rim.is_empty() {
            return Self {
                extent: Extent::of(node.rim.iter().map(|rim| rim.at)),
                low: node.y - UNDER_M,
                high: node.y - UNDER_M,
                strip: strip(&beside(node), step_m),
                slope: node.section.slope,
                part: Part::Pad(node),
            };
        }
        Self {
            extent: Extent::of([node.at].into_iter()),
            low: node.y - UNDER_M,
            high: node.y - UNDER_M,
            strip: strip(&node.section, step_m),
            slope: node.section.slope,
            part: Part::Node(node),
        }
    }

    /// Adds to `pieces` what of the chunk can change the ground of a tile: `extent`, whose
    /// ground without the chunk is between `bottom` and `highest`.
    fn pieces(&'a self, extent: &Extent, [bottom, highest]: [f32; 2], pieces: &mut Vec<Piece<'a>>) {
        let (line, range) = match &self.part {
            Part::Road(line, range) => (line, range),
            Part::Node(node) => return pieces.push(Piece::Node(node)),
            Part::Pad(node) => return pieces.push(Piece::Pad(Pad::new(node, extent))),
        };

        let stations = &line.stations;
        let last = stations.len() - 2;
        // Whether a place of the tile can be beyond the end of the segment `i`.
        let can_pass = |i: usize| {
            let way = stations[i + 1].at - stations[i].at;
            extent.along(stations[i].at, way).1 > way.length_squared()
        };
        let mut past = match range.start {
            0 => !line.shared[0],
            start => can_pass(start - 1),
        };
        let mut run: Vec<Segment> = Vec::new();
        for i in range.clone() {
            let (a, b) = (&stations[i], &stations[i + 1]);
            let way = b.at - a.at;
            let (least, most) = extent.along(a.at, way);
            let passes = most > way.length_squared();
            let visits = (least < 0.0 && past)
                || (most >= 0.0 && least <= way.length_squared())
                || (passes && i == last && !line.shared[1]);
            past = passes;
            let reaches = || {
                let around = Extent::of([a.at, b.at].into_iter());
                let beyond = around.distance(extent) - ROUNDING_M - self.strip;
                let bank = bank(beyond, self.slope);
                beyond <= 0.0
                    || a.y.min(b.y) - UNDER_M + bank < highest
                    || a.y.max(b.y) - UNDER_M - bank > bottom
            };
            if visits && reaches() {
                run.push(Segment::new(a, b));
            } else if !run.is_empty() {
                pieces.push(Piece::road(line, i, std::mem::take(&mut run)));
            }
        }
        if !run.is_empty() {
            pieces.push(Piece::road(line, range.end, run));
        }
    }
}

/// What of a chunk can change the ground of a tile.
enum Piece<'a> {
    Road {
        /// The stations at both ends of each segment.
        stations: &'a [Station],
        segments: Vec<Segment>,
        /// The segment before the first one, or whether the road has a free end there.
        before: Result<Segment, bool>,
        /// Whether the road has a free end after the last one.
        ends: bool,
    },
    Node(&'a Node),
    Pad(Pad<'a>),
}

/// The way from a station to the next one.
struct Segment {
    from: Vec2,
    way: Vec2,
    /// The square of its length.
    end: f32,
}

impl Segment {
    fn new(a: &Station, b: &Station) -> Self {
        let way = b.at - a.at;
        Self {
            from: a.at,
            way,
            end: way.length_squared().max(1e-12),
        }
    }

    /// Where `p` falls along it, from 0 to `end`: the division waits until `p` is beside it.
    fn along(&self, p: Vec2) -> f32 {
        (p - self.from).dot(self.way)
    }
}

impl<'a> Piece<'a> {
    /// The segments of `line` before the station `end`.
    fn road(line: &'a Line, end: usize, segments: Vec<Segment>) -> Self {
        let stations = &line.stations;
        let start = end - segments.len();
        Self::Road {
            stations: &stations[start..=end],
            segments,
            before: match start {
                0 => Err(!line.shared[0]),
                start => Ok(Segment::new(&stations[start - 1], &stations[start])),
            },
            ends: end + 1 == stations.len() && !line.shared[1],
        }
    }

    /// Calls `visit` with each place that is the nearest one to `p` around: its distance,
    /// the height of the ground there and what the road is like. A road that comes back
    /// beside itself has several.
    fn nearest(&self, p: Vec2, mut visit: impl FnMut(f32, f32, &Section)) {
        match self {
            Self::Pad(pad) => visit(pad.distance(p), pad.node.y - UNDER_M, &beside(pad.node)),
            Self::Node(node) => {
                let from = p - node.at;
                let behind = |direction: Vec2| from.dot(direction) <= 1e-2;
                if node.mouths.iter().all(|mouth| behind(mouth.direction)) {
                    visit(from.length(), node.y - UNDER_M, &node.section);
                }
            }
            Self::Road {
                stations,
                segments,
                before,
                ends,
            } => {
                // Beyond the end of the segment before.
                let mut past = match before {
                    Ok(segment) => segment.along(p) > segment.end,
                    Err(free) => *free,
                };
                for (i, segment) in segments.iter().enumerate() {
                    let (t, end) = (segment.along(p), segment.end);
                    if t < 0.0 {
                        if past {
                            let a = &stations[i];
                            visit(p.distance(a.at), a.y - UNDER_M, &a.section);
                        }
                    } else if t <= end {
                        let (a, b) = (&stations[i], &stations[i + 1]);
                        let t = t / end;
                        let section = a.section.lerp(b.section, t);
                        let y = a.y + (b.y - a.y) * t;
                        visit(p.distance(a.at.lerp(b.at, t)), y - UNDER_M, &section);
                    }
                    past = t > end;
                }
                if past && *ends {
                    let b = &stations[segments.len()];
                    visit(p.distance(b.at), b.y - UNDER_M, &b.section);
                }
            }
        }
    }
}

/// The deck of an intersection, seen from a tile.
struct Pad<'a> {
    node: &'a Node,
    /// The sides of the rim that can be the nearest one to a place of the tile.
    sides: Vec<(Vec2, Vec2)>,
    /// Whether the tile can have places on the deck.
    overlaps: bool,
}

impl<'a> Pad<'a> {
    fn new(node: &'a Node, extent: &Extent) -> Self {
        let middle = 0.5 * (extent.min + extent.max);
        // As far as a place of the tile is from its middle.
        let around = 0.5 * extent.min.distance(extent.max) + ROUNDING_M;
        let away = |(a, b): (Vec2, Vec2)| nearest(a, b, middle).1;
        let least = sides(node).map(away).fold(f32::MAX, f32::min);
        Self {
            node,
            sides: (sides(node).filter(|&side| away(side) <= least + 2.0 * around)).collect(),
            overlaps: least <= around || is_within(node, middle),
        }
    }

    /// How far a place of the tile is from the deck.
    fn distance(&self, p: Vec2) -> f32 {
        if self.overlaps && is_within(self.node, p) {
            return 0.0;
        }
        (self.sides.iter()).fold(f32::MAX, |least, &(a, b)| least.min(nearest(a, b, p).1))
    }
}

/// The sides of the deck of an intersection.
fn sides(node: &Node) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
    let next = node.rim.iter().cycle().skip(1);
    node.rim.iter().zip(next).map(|(a, b)| (a.at, b.at))
}

/// Whether a place is on the deck of an intersection.
fn is_within(node: &Node, p: Vec2) -> bool {
    // Whether a line from `p` toward +X crosses an odd number of sides.
    sides(node).fold(false, |within, (a, b)| {
        let crosses =
            (a.y > p.y) != (b.y > p.y) && p.x < a.x + (b.x - a.x) * (p.y - a.y) / (b.y - a.y);
        within != crosses
    })
}

/// What is around the deck of an intersection.
fn beside(node: &Node) -> Section {
    Section {
        half: 0.0,
        ..node.section
    }
}

fn chunks(shape: &Shape, step_m: f32) -> Vec<Chunk<'_>> {
    let roads = shape.lines.iter().flat_map(|line| {
        let segments = line.stations.len() - 1;
        (0..segments)
            .step_by(CHUNK)
            .map(move |from| Chunk::road(line, from..(from + CHUNK).min(segments), step_m))
    });
    let nodes = shape.nodes.iter().map(|node| Chunk::node(node, step_m));
    roads.chain(nodes).collect()
}

/// The tiles of a map that have to be worked out again.
pub struct Tiles {
    side: u32,
    marked: Vec<bool>,
}

impl Tiles {
    pub fn new(map: &TerrainMap) -> Self {
        let side = map.samples().div_ceil(TILE);
        Self {
            side,
            marked: vec![false; (side * side) as usize],
        }
    }

    pub fn mark_rect(&mut self, rect: DirtyRect) {
        if rect.is_empty() {
            return;
        }
        let last = ((rect.max - 1) / TILE).min(UVec2::splat(self.side - 1));
        for z in rect.min.y / TILE..=last.y {
            for x in rect.min.x / TILE..=last.x {
                self.marked[(z * self.side + x) as usize] = true;
            }
        }
    }

    fn mark_chunk(&mut self, map: &TerrainMap, chunk: &Chunk) {
        let reach = chunk.strip + BANK_M + map.step_m;
        let sample = |at: Vec2| (at - map.position(0, 0)) / map.step_m;
        let limit = Vec2::splat(map.samples() as f32);
        self.mark_rect(DirtyRect {
            min: (sample(chunk.extent.min - reach).floor())
                .clamp(Vec2::ZERO, limit)
                .as_uvec2(),
            max: (sample(chunk.extent.max + reach).ceil())
                .clamp(Vec2::ZERO, limit)
                .as_uvec2(),
        });
    }

    /// Marks what the roads reach where `old` and `new` differ.
    pub fn mark_changes(&mut self, map: &TerrainMap, old: &Shape, new: &Shape) {
        for (shape, other) in [(old, new), (new, old)] {
            for line in &shape.lines {
                let segments = line.stations.len() - 1;
                let same = other.lines.iter().find(|other| other.id == line.id);
                let (first, end) = match same {
                    None => (0, segments),
                    Some(other) => differs(line, other),
                };
                for from in (first..end).step_by(CHUNK) {
                    let to = (from + CHUNK).min(end);
                    self.mark_chunk(map, &Chunk::road(line, from..to, map.step_m));
                }
            }
            for node in &shape.nodes {
                let same = |other: &&Node| {
                    (other.at, other.y, other.section, &other.rim)
                        == (node.at, node.y, node.section, &node.rim)
                        && (other.mouths.iter().map(|m| m.direction))
                            .eq(node.mouths.iter().map(|m| m.direction))
                };
                if other.nodes.iter().find(same).is_none() {
                    self.mark_chunk(map, &Chunk::node(node, map.step_m));
                }
            }
        }
    }
}

/// The segments of `line` that are not in `other`, between those that they have in common
/// at both ends.
fn differs(line: &Line, other: &Line) -> (usize, usize) {
    let same = |a: &Station, b: &Station| {
        (a.at, a.direction, a.y, a.section) == (b.at, b.direction, b.y, b.section)
    };
    let (a, b) = (&line.stations, &other.stations);
    let segments = a.len() - 1;
    let shorter = a.len().min(b.len());
    let head = (a.iter().zip(b))
        .take_while(|(a, b)| same(a, b))
        .count()
        .min(shorter);
    if head == a.len() && head == b.len() && line.shared == other.shared {
        return (0, 0);
    }
    let tail = (a.iter().rev().zip(b.iter().rev()))
        .take_while(|(a, b)| same(a, b))
        .count()
        .min(shorter - head);
    // An end that another road joins or leaves changes the ground around it.
    let head = if line.shared[0] == other.shared[0] {
        head
    } else {
        0
    };
    let tail = if line.shared[1] == other.shared[1] {
        tail
    } else {
        0
    };
    let first = head.saturating_sub(1).min(segments);
    (first, (a.len() - tail).clamp(first, segments).max(first))
}

/// Writes the marked tiles of `map` from the relief `natural` and the roads of `shape`, and
/// returns the box that holds them.
pub fn carve(map: &mut TerrainMap, natural: &[f32], shape: &Shape, tiles: &Tiles) -> DirtyRect {
    let chunks = chunks(shape, map.step_m);
    let grid = Grid::new(map, natural);
    let samples = map.samples();
    let row = samples as usize;
    let rects = std::sync::Arc::make_mut(&mut map.heights)
        .par_chunks_mut(row * TILE as usize)
        .enumerate()
        .map(|(z, band)| {
            let z = z as u32;
            // Most of the roads of a large map are far from this row of tiles.
            let rows = [z * TILE, (z + 1) * TILE].map(|z| grid.position(UVec2::new(0, z)).y);
            let chunks: Vec<&Chunk> = (chunks.iter())
                .filter(|chunk| {
                    let reach = chunk.strip + BANK_M + 2.0 * grid.step_m;
                    chunk.extent.max.y + reach > rows[0] && chunk.extent.min.y - reach < rows[1]
                })
                .collect();
            let mut changed = DirtyRect::EMPTY;
            for x in (0..tiles.side).filter(|x| tiles.marked[(z * tiles.side + x) as usize]) {
                let min = UVec2::new(x, z) * TILE;
                let max = (min + TILE).min(UVec2::splat(samples));
                grid.tile(&chunks, min, max, |at, height| {
                    band[(at.y - min.y) as usize * row + at.x as usize] = height;
                });
                changed = changed.union(DirtyRect { min, max });
            }
            changed
        });
    rects.reduce(|| DirtyRect::EMPTY, DirtyRect::union)
}

/// The natural relief and its grid.
struct Grid<'a> {
    natural: &'a [f32],
    samples: u32,
    step_m: f32,
    origin: Vec2,
}

impl<'a> Grid<'a> {
    fn new(map: &TerrainMap, natural: &'a [f32]) -> Self {
        Self {
            natural,
            samples: map.samples(),
            step_m: map.step_m,
            origin: map.position(0, 0),
        }
    }

    fn natural(&self, at: UVec2) -> f32 {
        self.natural[(at.y * self.samples + at.x) as usize]
    }

    fn position(&self, at: UVec2) -> Vec2 {
        self.origin + at.as_vec2() * self.step_m
    }

    /// Calls `write` with each sample from `min` to `max` and its height.
    fn tile(&self, chunks: &[&Chunk], min: UVec2, max: UVec2, mut write: impl FnMut(UVec2, f32)) {
        // One more sample on each side, for the cells that the tile is a part of.
        let low = min.saturating_sub(UVec2::ONE);
        let high = (max + 1).min(UVec2::splat(self.samples));
        let extent = Extent {
            min: self.position(low),
            max: self.position(high - 1),
        };
        let mut near: Vec<(&Chunk, f32)> = chunks
            .iter()
            .map(|&chunk| (chunk, chunk.extent.distance(&extent)))
            .filter(|(chunk, distance)| *distance < chunk.strip + BANK_M)
            .collect();
        let each = |low: UVec2, high: UVec2| {
            (low.y..high.y).flat_map(move |z| (low.x..high.x).map(move |x| UVec2::new(x, z)))
        };
        let (bottom, top) = each(low, high).fold((f32::MAX, f32::MIN), |(bottom, top), at| {
            let height = self.natural(at);
            (bottom.min(height), top.max(height))
        });
        // Most of what is in reach is too far to change the ground, which was not that much
        // higher or lower. The fill of one road can be what another cuts into.
        let highest = near.iter().map(|(chunk, _)| chunk.high).fold(top, f32::max);
        near.retain(|(chunk, distance)| {
            let bank = bank(distance - chunk.strip, chunk.slope);
            chunk.low + bank < highest || chunk.high - bank > bottom
        });
        let mut pieces = Vec::new();
        for (chunk, _) in &near {
            chunk.pieces(&extent, [bottom, highest], &mut pieces);
        }
        // Where no piece is, no deck is either.
        if pieces.is_empty() {
            each(min, max).for_each(|at| write(at, self.natural(at)));
            return;
        }

        let width = (high.x - low.x) as usize;
        let heights: Vec<f32> = each(low, high)
            .map(|at| {
                let p = self.position(at);
                let (mut floor, mut ceiling) = (f32::MIN, f32::MAX);
                // The lowest road that needs this sample to be its ground, and the nearest
                // one that would like it to be.
                let mut under: Option<f32> = None;
                let mut beside: Option<(f32, f32)> = None;
                for piece in &pieces {
                    piece.nearest(p, |distance, height, section| {
                        if distance <= needed(section, self.step_m) {
                            under = Some(under.map_or(height, |lowest| lowest.min(height)));
                        }
                        let edge = distance - section.half - section.shoulder;
                        if distance <= strip(section, self.step_m)
                            && beside.is_none_or(|(nearest, _)| edge < nearest)
                        {
                            beside = Some((edge, height));
                        }
                        let bank = bank(distance - strip(section, self.step_m), section.slope);
                        floor = floor.max(height - bank);
                        ceiling = ceiling.min(height + bank);
                    });
                }
                // Where two roads need different heights the lower one has its way, so that no
                // ground stands on it. Elsewhere a road keeps what it stands on, however deep
                // another one is dug beside it.
                under
                    .or(beside.map(|(_, height)| height))
                    .unwrap_or_else(|| self.natural(at).max(floor).min(ceiling))
            })
            .collect();

        // How far each cell has to go down to stay under the deck: along a curve that
        // climbs, the triangles between the samples cut the corners.
        let cells_wide = width - 1;
        let mut excess = vec![0.0f32; cells_wide * (high.y - low.y - 1) as usize];
        for (chunk, distance) in &near {
            if *distance > chunk.strip {
                continue;
            }
            chunk.deck(|p, y| {
                let q = (p - self.position(low)) / self.step_m;
                if q.cmplt(Vec2::ZERO).any() {
                    return;
                }
                let cell = q.as_uvec2();
                if cell.cmpge(high - low - 1).any() {
                    return;
                }
                let at = cell.y as usize * width + cell.x as usize;
                let corners = [at, at + 1, at + width, at + width + 1].map(|i| heights[i]);
                let ground = highest_in_cell(corners, q - cell.as_vec2());
                let worst = &mut excess[cell.y as usize * cells_wide + cell.x as usize];
                *worst = worst.max(ground - (y - CLEAR_M));
            });
        }
        for at in each(min, max) {
            let q = at - low;
            let mut down = 0.0f32;
            for (x, z) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let cell = q.wrapping_sub(UVec2::new(x, z));
                if cell.cmplt(high - low - 1).all() {
                    down = down.max(excess[cell.y as usize * cells_wide + cell.x as usize]);
                }
            }
            write(at, heights[q.y as usize * width + q.x as usize] - down);
        }
    }
}

impl Chunk<'_> {
    /// Calls `visit` with places all over the deck and their heights.
    fn deck(&self, mut visit: impl FnMut(Vec2, f32)) {
        let Part::Road(line, range) = &self.part else {
            return;
        };
        for station in &line.stations[range.start..=range.end] {
            let half = station.section.half;
            let count = (2.0 * half / ACROSS_M).ceil().max(1.0) as usize;
            for i in 0..=count {
                let across = half * (2.0 * i as f32 / count as f32 - 1.0);
                visit(station.at + station.side() * across, station.y);
            }
        }
    }
}

/// The highest that the ground can be drawn at a place of a cell: `corners` are its samples
/// at (0, 0), (1, 0), (0, 1) and (1, 1), and either diagonal can cut it in two.
pub fn highest_in_cell([h00, h10, h01, h11]: [f32; 4], Vec2 { x: u, y: v }: Vec2) -> f32 {
    // Diagonal from (0, 0) to (1, 1).
    let first = if u >= v {
        h00 + u * (h10 - h00) + v * (h11 - h10)
    } else {
        h00 + u * (h11 - h01) + v * (h01 - h00)
    };
    // Diagonal from (1, 0) to (0, 1).
    let second = if u + v <= 1.0 {
        h00 + u * (h10 - h00) + v * (h01 - h00)
    } else {
        h11 + (1.0 - u) * (h01 - h11) + (1.0 - v) * (h10 - h11)
    };
    first.max(second)
}
