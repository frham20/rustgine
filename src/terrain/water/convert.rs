//! The rivers of a map saved before rivers were splines. Its channels are dug into its
//! relief, and its water was found along the runoff: splines are laid along the same
//! courses, at the same levels, so that the map keeps the look that it had. The old
//! channels stay in its natural relief.

use super::{Relief, DRY, LAKE_DEPTH_M, LAKE_FREEBOARD_M};
use crate::{
    rivers::{
        build::{self, Node, Streams, NONE},
        network::{RiverNetwork, Style},
    },
    terrain::{
        generator::{
            erosion::{Hollows, LAKE_AREA_M2},
            hydrology::{drainage, Drainage, RiverParams},
        },
        map::TerrainMap,
    },
};
use glam::Vec2;
use rayon::prelude::*;

/// How high the water stood over the ground at a lake that a river left, at most.
const OUTLET_DEPTH_M: f32 = 0.4;
/// How far under its banks the water of those rivers stood.
const BANK_M: f32 = 0.15;
/// What such a river keeps of depth over a sill of its bed, where its banks allow.
const SILL_DEPTH_M: f32 = 0.1;

/// The splines of the rivers of `map`, which has `settings` and whose natural relief is
/// that with their channels.
pub fn rivers_of(map: &TerrainMap, settings: &RiverParams) -> RiverNetwork {
    if settings.size <= 0.0 {
        return RiverNetwork::default();
    }
    let relief = Relief::new(map, map.natural_shared().clone());
    let flow = drainage(relief.coarse(), relief.samples as u32);
    let area = flow.accumulate();
    let lakes = lake_levels(&relief, settings, &flow, &area);
    let streams = streams(&relief, settings, &flow, &area, &lakes);
    let shore = 0.4 * settings.size.min(3.0);
    build::network(&streams, relief.step_m, build::CLOSE_UNDER_M, |mouth| {
        Style {
            width_m: mouth.width,
            bank_m: BANK_M,
            shore_m: shore * mouth.width.min(20.0) * 0.5,
            ..Style::default()
        }
    })
}

/// The level of the lake over each sample of the coarse grid, or `DRY`.
fn lake_levels(relief: &Relief, settings: &RiverParams, flow: &Drainage, area: &[f32]) -> Vec<f32> {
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
        let outflow = members
            .iter()
            .map(|&i| flow.receiver[i] as usize)
            .filter(|&r| hollows.of(r) != Some(hollow))
            .map(|r| area[r] * cell * cell)
            .fold(0.0f32, f32::max);
        let lift = if outflow >= settings.source_m2() {
            (0.5 * settings.channel(outflow).1).min(OUTLET_DEPTH_M)
        } else {
            -LAKE_FREEBOARD_M
        };
        for &i in members {
            level[i] = flow.filled[i] + lift;
        }
    }
    level
}

/// The courses along the runoff, with the level of the water down them.
fn streams(
    relief: &Relief,
    rivers: &RiverParams,
    flow: &Drainage,
    area: &[f32],
    lakes: &[f32],
) -> Streams {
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
        .filter(|&i| catchment(i) >= source && lakes[i] == DRY && z[i] >= sea - 2.0)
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
                crest(1.0).min(crest(-1.0)) - BANK_M,
            )
        })
        .collect();

    // A river that leaves a lake starts at its level.
    let mut fed = vec![DRY; count];
    for (i, &level) in lakes.iter().enumerate() {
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

    let origin = Vec2::splat(0.5 * fine * (relief.fine_samples - 1) as f32);
    let world = |p: Vec2| p * fine - origin;
    let mut ends: Vec<Option<Node>> = vec![None; count];
    let nodes_of: Vec<Node> = (0..count)
        .map(|k| {
            let (width, _) = channels[k];
            Node {
                at: world(course[k]),
                level: Some(level[k]),
                height: level[k],
                width,
                depth: (level[k] - banks[k].0).max(0.3),
                area: area[nodes[k]],
            }
        })
        .collect();
    for k in 0..count {
        let r = flow.receiver[nodes[k]] as usize;
        if down[k] != NONE || r == nodes[k] {
            continue;
        }
        let at = if lakes[r] != DRY {
            lakes[r]
        } else {
            level[k].min((z[r] + 0.5 * channels[k].1).max(sea))
        };
        ends[k] = Some(Node {
            at: world(position(r)),
            level: Some(at),
            height: at,
            ..nodes_of[k]
        });
    }
    Streams {
        nodes: nodes_of,
        down,
        ends,
    }
}
