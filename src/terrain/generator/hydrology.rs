//! Depression filling, runoff direction and accumulation, rivers and lakes.

use super::{
    erosion::{noise, Hollows, LAKE_AREA_M2},
    Progress,
};
use crate::{
    rivers::{
        build::{self, Node, Streams, NONE},
        network::{RiverNetwork, Style},
    },
    terrain::{map::TerrainMap, math::smoothstep, water::DRY},
};
use glam::{UVec2, Vec2};
use rayon::prelude::*;
use std::{cmp::Reverse, collections::BinaryHeap, f32::consts::TAU, sync::Arc};

/// Offsets of the eight neighbours of a sample, straight ones first.
pub(super) const NEIGHBOURS: [(isize, isize); 8] = [
    (-1, 0),
    (1, 0),
    (0, -1),
    (0, 1),
    (-1, -1),
    (1, -1),
    (-1, 1),
    (1, 1),
];

/// The samples on the edge of a grid of `n` per side, without its corners, each with the one
/// inside it.
pub(super) fn edges(n: usize) -> impl Iterator<Item = (usize, usize)> {
    (1..n - 1).flat_map(move |i| {
        [
            (i, n + i),
            ((n - 1) * n + i, (n - 2) * n + i),
            (i * n, i * n + 1),
            (i * n + n - 1, i * n + n - 2),
        ]
    })
}

/// How water leaves every sample. The edges of the map are the outlets, and a
/// hollow overflows at its lowest rim, so every path ends on an edge.
pub(in crate::terrain) struct Drainage {
    /// All samples, each one after the sample that it drains into.
    pub order: Vec<u32>,
    /// The neighbour that each sample drains into; itself for an outlet.
    pub receiver: Vec<u32>,
    /// The elevation of the water surface if every hollow were full.
    pub filled: Vec<f32>,
}

impl Drainage {
    /// The number of samples that drain through each sample, itself included.
    pub fn accumulate(&self) -> Vec<f32> {
        let mut area = vec![1.0f32; self.order.len()];
        for &i in self.order.iter().rev() {
            let r = self.receiver[i as usize];
            if r != i {
                area[r as usize] += area[i as usize];
            }
        }
        area
    }
}

/// Priority flood from the edges, then steepest descent to a flooded neighbour.
/// The result does not depend on the number of threads.
pub(in crate::terrain) fn drainage(heights: &[f32], samples: u32) -> Drainage {
    let n = samples as usize;
    let count = heights.len();
    assert_eq!(count, n * n);
    let (low, high) = heights
        .par_iter()
        .fold(
            || (f32::MAX, f32::MIN),
            |(low, high), &h| (low.min(h), high.max(h)),
        )
        .reduce(|| (f32::MAX, f32::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));

    // A queue of buckets by elevation, a few millimetres apart, which is much
    // faster than a binary heap on large maps.
    const BUCKETS: usize = 1 << 20;
    const NONE: u32 = u32::MAX;
    let scale = (BUCKETS - 1) as f32 / (high - low).max(1.0);
    let bucket = |h: f32| (((h - low) * scale) as usize).min(BUCKETS - 1);
    let mut head = vec![NONE; BUCKETS];
    let mut tail = vec![NONE; BUCKETS];
    let mut next = vec![NONE; count];
    let mut push = |i: usize, b: usize, next: &mut [u32], head: &mut [u32]| {
        if head[b] == NONE {
            head[b] = i as u32;
        } else {
            next[tail[b] as usize] = i as u32;
        }
        tail[b] = i as u32;
    };
    // The sample that the flood reached each sample from.
    let mut parent = vec![NONE; count];
    let mut filled = vec![0.0f32; count];
    for z in 0..n {
        let stride = if z == 0 || z == n - 1 { 1 } else { n - 1 };
        for x in (0..n).step_by(stride) {
            let i = z * n + x;
            parent[i] = i as u32;
            filled[i] = heights[i];
            push(i, bucket(heights[i]), &mut next, &mut head);
        }
    }
    // Ground at or below the level of the flood is crossed lowest first, and
    // in a fixed random order where it is flat, so that water follows the
    // bottom of a hollow instead of a straight line.
    let mut sunken = BinaryHeap::new();
    let mut order = Vec::with_capacity(count);
    let mut current = 0;
    let around = NEIGHBOURS.map(|(dx, dz)| dz * n as isize + dx);
    while order.len() < count {
        let c = if let Some(Reverse((_, _, i))) = sunken.pop() {
            i as usize
        } else {
            while head[current] == NONE {
                current += 1;
            }
            let c = head[current] as usize;
            head[current] = next[c];
            c
        };
        order.push(c as u32);
        let level = filled[c];
        // The flood starts from the whole edge: what is beyond it, or on the edge across the
        // map where a row ends, has a parent already.
        for offset in around {
            let i = c.wrapping_add_signed(offset);
            if parent.get(i).is_none_or(|&parent| parent != NONE) {
                continue;
            }
            parent[i] = c as u32;
            filled[i] = heights[i].max(level);
            if heights[i] <= level {
                let tie = unit_hash(i as u32).to_bits();
                sunken.push(Reverse((ordered(heights[i]), tie, i as u32)));
            } else {
                push(i, bucket(filled[i]).max(current), &mut next, &mut head);
            }
        }
    }

    // Position of each sample in the order, reusing the queue links.
    let mut rank = next;
    for (position, &i) in order.iter().enumerate() {
        rank[i as usize] = position as u32;
    }
    let receiver = (0..count)
        .into_par_iter()
        .map(|c| {
            let outlet = parent[c] == c as u32;
            // Inside a hollow the water follows the flood back to the rim.
            if outlet || filled[c] > heights[c] {
                return parent[c];
            }
            let (x, z) = ((c % n) as isize, (c / n) as isize);
            let mut best = (0.0, parent[c]);
            for (k, (dx, dz)) in NEIGHBOURS.into_iter().enumerate() {
                let i = ((z + dz) * n as isize + x + dx) as usize;
                if rank[i] >= rank[c] {
                    continue;
                }
                let distance = if k < 4 { 1.0 } else { std::f32::consts::SQRT_2 };
                // A fixed jitter breaks up the straight lines that eight
                // directions draw across even slopes.
                let jitter = 0.7 + 0.6 * unit_hash(c as u32 * 8 + k as u32);
                let slope = (heights[c] - filled[i]) / distance * jitter;
                if slope > best.0 {
                    best = (slope, i as u32);
                }
            }
            best.1
        })
        .collect();
    Drainage {
        order,
        receiver,
        filled,
    }
}

/// An integer that sorts like the number.
fn ordered(value: f32) -> i32 {
    let bits = value.to_bits() as i32;
    bits ^ (((bits >> 31) as u32) >> 1) as i32
}

fn unit_hash(value: u32) -> f32 {
    let mut h = value.wrapping_mul(0x9E37_79B1);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EB_CA77);
    h ^= h >> 13;
    (h >> 8) as f32 / (1 << 24) as f32
}

/// The settings of the rivers.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RiverParams {
    /// Scale of the beds and of the valley floors, up to 3. 0 carves nothing.
    pub size: f32,
    /// The catchment at which a stream begins, in square kilometres. Smaller
    /// gives a denser network. 0.02 to 2.
    pub source_km2: f32,
}

impl Default for RiverParams {
    fn default() -> Self {
        Self {
            size: 1.0,
            source_km2: 0.1,
        }
    }
}

impl RiverParams {
    /// The catchment at which a stream begins, in square metres.
    pub(in crate::terrain) fn source_m2(&self) -> f32 {
        self.source_km2.max(0.01) * 1e6
    }

    /// The width and depth of the channel of a river with `catchment` square
    /// metres of runoff. Wider and deeper than real streams of that catchment,
    /// which would not show on a grid of several metres.
    pub(in crate::terrain) fn channel(&self, catchment: f32) -> (f32, f32) {
        let size = self.size.min(3.0);
        let km2 = catchment / 1e6;
        // Streams begin as shallow grooves.
        let ramp = 0.35 + 0.65 * smoothstep(1.0, 4.0, catchment / self.source_m2());
        let width = size * (6.0 + 10.0 * km2.sqrt());
        (width, size * ramp * (1.2 + 2.2 * km2.powf(0.35)))
    }
}

/// Carves the river valleys into the eroded map, lays their alluvium on its `sediment` and
/// returns their rivers, whose channels the map digs from them. The hollows of at least
/// `lake_depth_m` and two hectares are the lakes; water stops in no other place above the
/// water level.
pub fn route(
    map: &mut TerrainMap,
    sediment: &mut [f32],
    rivers: &RiverParams,
    lake_depth_m: f32,
    progress: &Progress,
) -> RiverNetwork {
    if progress.is_cancelled() {
        return RiverNetwork::default();
    }
    let start = progress.fraction();
    let advance = |part: f32| {
        progress.set(start + (1.0 - start) * part);
        !progress.is_cancelled()
    };
    let (n, cell, water) = (map.samples() as usize, map.step_m, map.water_level);
    let flow = drainage(&map.heights, map.samples());
    let lakes = lake_levels(&flow, &map.heights, n, cell, lake_depth_m);
    if !advance(0.35) {
        return RiverNetwork::default();
    }
    let mut network = RiverNetwork::default();
    if rivers.size > 0.0 {
        let (mut reaches, streams) = trace(&flow, &map.heights, &lakes, rivers, n, cell, water);
        let guard = guard_lakes(&lakes, n);
        sink(&mut reaches, &map.heights, n, cell);
        carve(
            Arc::make_mut(&mut map.heights).as_mut_slice(),
            sediment,
            &reaches,
            &guard,
            n,
            cell,
        );
        network = rivers_of(rivers, map, &streams);
    }
    if !advance(0.55) {
        return RiverNetwork::default();
    }

    // Where a bed is uneven, or a floor now lies under its river, water would
    // stop: fill those places, with a slight fall towards the outlet.
    let flow = drainage(&map.heights, map.samples());
    let z = Arc::make_mut(&mut map.heights);
    for &c in &flow.order {
        let c = c as usize;
        let r = flow.receiver[c] as usize;
        // Under the water level there is nothing to drain, unless the hollow
        // rises above it: that would be a pit with a puddle in it.
        if r == c || lakes[c] != DRY || (z[c] < water && flow.filled[c] <= water) {
            continue;
        }
        let floor = z[r] + 0.001 * (0.2 + 1.6 * unit_hash(c as u32));
        if z[c] < floor {
            sediment[c] += floor - z[c];
            z[c] = floor;
        }
    }
    map.rivers = Some(*rivers);
    network
}

/// The rivers that follow the streams of the generator, on the valleys that it carved.
fn rivers_of(params: &RiverParams, map: &TerrainMap, streams: &Streams) -> RiverNetwork {
    // The size sets how wide the gravel is, too.
    let shore = 2.0 * params.size.min(3.0);
    build::network(streams, map.step_m, |mouth| Style {
        width_m: mouth.width,
        depth_m: mouth.depth,
        bank_m: GENERATED_BANK_M,
        shore_m: (0.15 * mouth.width).min(shore),
        ..Style::default()
    })
}

/// The surface of the lake over every sample, or `DRY`.
fn lake_levels(flow: &Drainage, z: &[f32], n: usize, cell: f32, depth: f32) -> Vec<f32> {
    let hollows = Hollows::find(flow, z, n);
    let mut lakes = vec![DRY; z.len()];
    for hollow in 0..hollows.count() {
        let members = hollows.members(hollow);
        let deepest = members
            .iter()
            .fold(0.0f32, |deepest, &i| deepest.max(flow.filled[i] - z[i]));
        if deepest >= depth && members.len() as f32 * cell * cell >= LAKE_AREA_M2 {
            for &i in members {
                lakes[i] = flow.filled[i];
            }
        }
    }
    lakes
}

/// How far under the surface of a lake the floor of the valley that leaves it is cut.
const OUTFLOW_CUT_M: f32 = 0.8;
/// How high the banks of a generated river stand above its water.
const GENERATED_BANK_M: f32 = 0.4;
/// The most that a bed is dug under the ground of its course to bring it under its
/// banks, in depths of its channel.
const MAX_DIG: f32 = 3.0;

/// The lowest that carving may take every sample: lake beds stay as they are, and
/// the ground around a lake keeps its water in, but for the channels that cross it.
fn guard_lakes(lakes: &[f32], n: usize) -> Vec<f32> {
    const RIM: usize = 3;
    let mut guard = vec![DRY; lakes.len()];
    let mut ring: Vec<usize> = (0..lakes.len()).filter(|&i| lakes[i] != DRY).collect();
    for &i in &ring {
        guard[i] = lakes[i];
    }
    for _ in 0..RIM {
        let mut next = Vec::new();
        for &i in &ring {
            // A lake never touches the edge, but its rim may.
            let (x, z) = (i % n, i / n);
            for (dx, dz) in NEIGHBOURS {
                let (nx, nz) = (x as isize + dx, z as isize + dz);
                if nx < 0 || nz < 0 || nx >= n as isize || nz >= n as isize {
                    continue;
                }
                let j = nz as usize * n + nx as usize;
                if guard[j] == DRY {
                    guard[j] = guard[i];
                    next.push(j);
                }
            }
        }
        ring = next;
    }
    guard
        .par_iter_mut()
        .zip(lakes)
        .filter(|(_, &lake)| lake != DRY)
        .for_each(|(guard, _)| *guard = f32::MAX);
    guard
}

/// A short straight stretch of river. Positions are in samples, the rest in
/// metres.
struct Reach {
    from: Vec2,
    to: Vec2,
    bed_from: f32,
    bed_to: f32,
    half_width: f32,
    depth: f32,
    /// Half the width of the flat floor of the valley.
    floor: f32,
    /// The reach that this one runs into, if any.
    down: Option<usize>,
    /// What holds the bed up at its start, whatever its banks ask for.
    least: f32,
}

impl Reach {
    /// The deepest cut beside the channel.
    fn cap(&self) -> f32 {
        1.5 + 2.2 * self.depth
    }

    /// The distance at which the river no longer shapes the ground.
    fn extent(&self, cell: f32) -> f32 {
        self.floor + (6.0 * cell).max(4.0 * self.cap())
    }
}

/// The height at a place given in samples of a grid of `n` per side.
fn bilinear(z: &[f32], n: usize, p: Vec2) -> f32 {
    let p = p.clamp(Vec2::ZERO, Vec2::splat((n - 1) as f32));
    let (x, row) = ((p.x as usize).min(n - 2), (p.y as usize).min(n - 2));
    let (u, v) = (p.x - x as f32, p.y - row as f32);
    let near = z[row * n + x] + u * (z[row * n + x + 1] - z[row * n + x]);
    let far = z[(row + 1) * n + x] + u * (z[(row + 1) * n + x + 1] - z[(row + 1) * n + x]);
    near + v * (far - near)
}

/// Turns the drainage into river courses: samples with a large enough catchment,
/// linked downstream, with their staircase of grid steps smoothed out and with
/// meanders where the valley is flat.
fn trace(
    flow: &Drainage,
    z: &[f32],
    lakes: &[f32],
    params: &RiverParams,
    n: usize,
    cell: f32,
    water: f32,
) -> (Vec<Reach>, Streams) {
    let area = flow.accumulate();
    let source = params.source_m2();
    let size = params.size.min(3.0);
    let catchment = |i: usize| area[i] * cell * cell;
    let is_river = |i: usize| catchment(i) >= source && lakes[i] == DRY && z[i] >= water - 2.0;
    let position = |i: usize| Vec2::new((i % n) as f32, (i / n) as f32);

    // Downstream first, like the drainage order.
    let nodes: Vec<usize> = flow
        .order
        .iter()
        .map(|&i| i as usize)
        .filter(|&i| is_river(i))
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

    // A river leaving a lake must not drain it: `lip` is the lowest bed there.
    let mut lip = vec![DRY; count];
    let mut from_lake = vec![false; count];
    for (i, &level) in lakes.iter().enumerate() {
        let r = flow.receiver[i] as usize;
        if level != DRY && node_of[r] != NONE {
            lip[node_of[r]] = lip[node_of[r]].max(level - OUTFLOW_CUT_M);
            from_lake[node_of[r]] = true;
        }
    }
    for k in (0..count).rev() {
        let d = down[k];
        if d != NONE && z[nodes[d]] >= lip[k] {
            lip[d] = lip[d].max(lip[k]);
        }
    }

    let mut slope = vec![0.0f32; count];
    let mut half_width = vec![0.0f32; count];
    let mut depth = vec![0.0f32; count];
    let mut floor = vec![0.0f32; count];
    let mut flat = vec![0.0f32; count];
    for k in 0..count {
        let (i, d) = (nodes[k], down[k]);
        let r = flow.receiver[i] as usize;
        let distance = (position(i) - position(r)).length().max(1.0) * cell;
        // A river has no fall of its own where it leaves the map: take the
        // one above.
        let (above, below) = if r == i && up[k] != NONE {
            (nodes[up[k]], i)
        } else {
            (i, r)
        };
        let run = (position(above) - position(below)).length().max(1.0) * cell;
        let fall = (z[above] - z[below]).max(0.0) / run;
        slope[k] = if d == NONE {
            fall
        } else {
            slope[d] + (fall - slope[d]) * distance / (distance + 150.0)
        };
        flat[k] = 1.0 - smoothstep(0.01, 0.12, slope[k]);

        let km2 = catchment(i) / 1e6;
        let (width, channel_depth) = params.channel(catchment(i));
        depth[k] = channel_depth;
        half_width[k] = (0.5 * width).max(0.75 * cell);
        floor[k] = (0.5 * width + size * flat[k] * 45.0 * km2.powf(0.4)).max(half_width[k] + cell);
    }

    // Eight flow directions draw staircases: relax each course.
    let inner = |k: usize| up[k] != NONE && down[k] != NONE;
    let relax = |values: &[Vec2]| -> Vec<Vec2> {
        (0..count)
            .map(|k| {
                if inner(k) {
                    0.25 * (values[up[k]] + values[down[k]]) + 0.5 * values[k]
                } else {
                    values[k]
                }
            })
            .collect()
    };
    let mut course: Vec<Vec2> = nodes.iter().map(|&i| position(i)).collect();
    for _ in 0..8 {
        course = relax(&course);
    }

    // Meanders, in phase from the mouth upwards so that they are continuous.
    // Their length and width wander, so that no two bends are alike.
    let wander = |k: usize, size_m: f32, seed: u32| {
        let p = course[k] * cell / size_m;
        noise(p.x, p.y, seed)
    };
    let mut phase = vec![0.0f32; count];
    let mut offset = vec![Vec2::ZERO; count];
    for k in 0..count {
        let d = down[k];
        let width = 2.0 * half_width[k];
        phase[k] = if d == NONE {
            unit_hash(nodes[k] as u32)
        } else {
            let wavelength = (20.0 * width).max(30.0 * cell) * (0.5 + wander(k, 700.0, 0x6D));
            phase[d] + (course[k] - course[d]).length() * cell / wavelength
        };
        if !inner(k) {
            continue;
        }
        let normal = (course[down[k]] - course[up[k]]).perp().normalize_or_zero();
        let swing = (TAU * phase[k] + 4.0 * (wander(k, 500.0, 0xB3) - 0.5)).sin()
            * (0.1 + 1.5 * wander(k, 600.0, 0x1F));
        // Only rivers on nearly level ground wind, and streams too small to be
        // seen winding go straight.
        let calm = (1.0 - smoothstep(0.008, 0.05, slope[k]))
            * smoothstep(0.3, 2.0, catchment(nodes[k]) / 1e6);
        let reach = (2.0 * width + 2.0 * cell).min(0.7 * floor[k]) * calm;
        let wanted = normal * (swing * reach / cell);
        // A river does not climb the valley side to draw its curve.
        let z_here = z[nodes[k]];
        offset[k] = [1.0, 0.5]
            .into_iter()
            .map(|share| wanted * share)
            .find(|&shift| {
                let p = (course[k] + shift).round();
                let inside = p.min_element() >= 1.0 && p.max_element() <= (n - 2) as f32;
                let p = p.as_uvec2();
                let j = if inside {
                    p.y as usize * n + p.x as usize
                } else {
                    nodes[k]
                };
                inside && lakes[j] == DRY && z[j] <= z_here + 1.5 && z[j] >= z_here - 1.0
            })
            .unwrap_or(Vec2::ZERO);
    }
    for _ in 0..3 {
        offset = relax(&offset);
    }
    for (point, shift) in course.iter_mut().zip(&offset) {
        *point += *shift;
    }

    // The beds, from the mouths up.
    let mut bed = vec![0.0f32; count];
    // What holds a bed up, whatever its banks ask for.
    let mut least = vec![f32::MIN; count];
    for k in 0..count {
        let (i, d) = (nodes[k], down[k]);
        let r = flow.receiver[i] as usize;
        let distance = (position(i) - position(r)).length().max(1.0) * cell;
        let mut level = z[i] - depth[k];
        if d != NONE {
            // Tributaries grade down to the river that they join.
            level = level.min((bed[d] + 0.06 * distance).max(z[i] - 2.0 * depth[k]));
        }
        if z[i] >= lip[k] {
            least[k] = lip[k];
        }
        if lakes[r] != DRY {
            least[k] = least[k].max(z[i].min(lakes[r] - 1.0));
        }
        least[k] = least[k].max(z[i].min(water - 2.0));
        level = level.max(least[k]);
        if d != NONE {
            level = level.max(bed[d] + 0.001 * distance);
        }
        bed[k] = level;
    }
    let origin = Vec2::splat(0.5 * cell * (n - 1) as f32);
    let world = |p: Vec2| p * cell - origin;
    // What the rivers are made of: the water stands a bank under the floor of the valley.
    let streams = {
        let mut ends: Vec<Option<Node>> = vec![None; count];
        let nodes_of: Vec<Node> = (0..count)
            .map(|k| {
                let (width, channel) = params.channel(catchment(nodes[k]));
                let mut node = Node {
                    at: world(course[k]),
                    level: None,
                    height: bed[k] + depth[k],
                    width,
                    depth: (channel - GENERATED_BANK_M).max(0.4),
                    area: area[nodes[k]],
                };
                // The river that leaves a lake starts just under its surface, which so
                // stays where it is.
                if lip[k] > DRY && z[nodes[k]] >= lip[k] && from_lake[k] {
                    node.level = Some(lip[k] + OUTFLOW_CUT_M - 0.1);
                }
                node
            })
            .collect();
        for k in 0..count {
            if down[k] != NONE {
                continue;
            }
            let r = flow.receiver[nodes[k]] as usize;
            if r == nodes[k] {
                continue;
            }
            let level = if lakes[r] != DRY {
                Some(lakes[r] - 0.05)
            } else {
                (z[r] < water).then_some(water)
            };
            ends[k] = Some(Node {
                at: world(position(r)),
                level,
                height: level.unwrap_or(z[r]),
                ..nodes_of[k]
            });
        }
        Streams {
            nodes: nodes_of,
            down: down.clone(),
            ends,
        }
    };
    let reaches = (0..count)
        .map(|k| {
            let (i, d) = (nodes[k], down[k]);
            let (to, bed_to) = if d == NONE {
                // The edge of the map, or the lake or sea that the river enters.
                (position(flow.receiver[i] as usize), bed[k])
            } else {
                (course[d], bed[d])
            };
            Reach {
                from: course[k],
                to,
                bed_from: bed[k],
                bed_to,
                half_width: half_width[k],
                depth: depth[k],
                floor: floor[k],
                down: (d != NONE).then_some(d),
                least: least[k],
            }
        })
        .collect();
    (reaches, streams)
}

/// Brings each bed a whole channel under the lower of its banks in `z`, or the water of
/// its river would stand above the ground beside it. From the sources down, as no bed may
/// stand above one that drains into it. `reaches` are downstream first.
fn sink(reaches: &mut [Reach], z: &[f32], n: usize, cell: f32) {
    // Where the banks are looked for, in half widths of the bank from the course.
    const SIDES: [f32; 5] = [-1.0, -0.5, 0.0, 0.5, 1.0];
    for k in (0..reaches.len()).rev() {
        let reach = &reaches[k];
        let across = (reach.to - reach.from).perp().normalize_or_zero();
        let bank = (reach.half_width + cell) / cell;
        let lowest = SIDES
            .iter()
            .map(|side| bilinear(z, n, reach.from + across * (side * bank)))
            .fold(f32::MAX, f32::min);
        let dug = (lowest - reach.depth).max(bilinear(z, n, reach.from) - MAX_DIG * reach.depth);
        let bed = reach.bed_from.min(dug.max(reach.least));
        let down = reach.down;
        reaches[k].bed_from = bed;
        if let Some(d) = down {
            reaches[d].bed_from = reaches[d].bed_from.min(bed.max(reaches[d].least));
        }
    }
    for k in 0..reaches.len() {
        reaches[k].bed_to = match reaches[k].down {
            Some(d) => reaches[d].bed_from,
            None => reaches[k].bed_from,
        };
    }
}

/// Cuts the valley of every river with its flat floor, at the top of its channel, and its
/// sides, and lays alluvium on the floors. Each sample takes the lowest of what the reaches around it ask for, so
/// their order does not matter.
fn carve(
    z: &mut [f32],
    sediment: &mut [f32],
    reaches: &[Reach],
    guard: &[f32],
    n: usize,
    cell: f32,
) {
    const TILE: usize = 32;
    /// Rise per metre of the valley sides beyond the floor.
    const SIDE: f32 = 0.45;
    let tiles = n.div_ceil(TILE);
    let extent = |reach: &Reach| reach.extent(cell);
    let bounds = |reach: &Reach| {
        let margin = Vec2::splat(extent(reach) / cell);
        let last = Vec2::splat((n - 1) as f32);
        let low = (reach.from.min(reach.to) - margin).clamp(Vec2::ZERO, last);
        let high = (reach.from.max(reach.to) + margin).clamp(Vec2::ZERO, last);
        (low.ceil().as_uvec2(), high.floor().as_uvec2())
    };
    let mut bins = vec![Vec::new(); tiles * tiles];
    for (id, reach) in reaches.iter().enumerate() {
        let (low, high) = bounds(reach);
        let tile = |v: UVec2| (v.x as usize / TILE, v.y as usize / TILE);
        let ((x0, z0), (x1, z1)) = (tile(low), tile(high));
        for tz in z0..=z1 {
            for tx in x0..=x1 {
                bins[tz * tiles + tx].push(id);
            }
        }
    }

    let before = z.to_vec();
    z.par_chunks_mut(n * TILE)
        .zip(sediment.par_chunks_mut(n * TILE))
        .enumerate()
        .for_each(|(tz, (z, sediment))| {
            let first_row = tz * TILE;
            let rows = z.len() / n;
            let mut alluvium = vec![0.0f32; z.len()];
            for tx in 0..tiles {
                for &id in &bins[tz * tiles + tx] {
                    let reach = &reaches[id];
                    let (low, high) = bounds(reach);
                    let (cap, extent) = (reach.cap(), extent(reach));
                    let along = reach.to - reach.from;
                    let length = along.length_squared().max(1e-6);
                    let columns = (low.x as usize).max(tx * TILE)
                        ..=(high.x as usize).min((tx + 1) * TILE - 1);
                    for row in (low.y as usize).max(first_row)
                        ..=(high.y as usize).min(first_row + rows - 1)
                    {
                        for x in columns.clone() {
                            let p = Vec2::new(x as f32, row as f32);
                            let t = ((p - reach.from).dot(along) / length).clamp(0.0, 1.0);
                            let distance = (p - reach.from - along * t).length() * cell;
                            if distance > extent {
                                continue;
                            }
                            let bed = reach.bed_from + (reach.bed_to - reach.bed_from) * t;
                            let (half, depth) = (reach.half_width, reach.depth);
                            let channel = distance <= half;
                            // The floor, then the sides.
                            let rise = if channel {
                                depth
                            } else {
                                depth
                                    + 0.004 * (distance.min(reach.floor) - half)
                                    + SIDE * (distance - reach.floor).max(0.0)
                            };
                            let local = (row - first_row) * n + x;
                            let i = row * n + x;
                            let mut target = bed + rise;
                            if !channel {
                                let fade = 1.0 - smoothstep(reach.floor, extent, distance);
                                target = target.max(before[i] - cap * fade);
                            }
                            let kept = guard[i] - if channel { OUTFLOW_CUT_M } else { 0.0 };
                            z[local] = z[local].min(target.max(before[i].min(kept)));
                            if distance <= reach.floor && guard[i] != f32::MAX {
                                let share = 1.0 - 0.6 * distance / reach.floor;
                                alluvium[local] = alluvium[local].max(0.7 * depth * share);
                            }
                        }
                    }
                }
            }
            for (local, sediment) in sediment.iter_mut().enumerate() {
                let cut = before[first_row * n + local] - z[local];
                *sediment = (*sediment - cut).max(alluvium[local]);
            }
        });

    // The edges are the outlets, and must stay no higher than the ground inside.
    for (edge, inner) in edges(n) {
        if guard[edge] == DRY {
            z[edge] = z[edge].min(z[inner]);
        }
    }
}
