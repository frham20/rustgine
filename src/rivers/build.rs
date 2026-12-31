//! Makes rivers out of streams that are known node by node: those that the generator finds
//! along the runoff, and those that a map saved before rivers were splines had. A river goes
//! from a source down its main stream; the others end on a point of the river that they
//! join.

use super::network::{
    Height, Path, PathId, Point, PointId, RiverNetwork, Style, FACTOR, MAX_POINTS, MAX_RIVERS,
};
use crate::splines::curve::nearest;
use glam::Vec2;
use std::collections::BTreeMap;

pub const NONE: usize = usize::MAX;
/// A source stream shorter than this that only joins another one is left out.
const LEAST_M: f32 = 100.0;
/// The most between two points of a river.
const APART_M: f32 = 250.0;

/// How far aside of the straight line between two points a stream may run, as a share of
/// its width and in cells, whichever is more. A river that strays further from the floor of
/// its valley stands over lower ground, and its water spills beside it.
const ASIDE_WIDTHS: f32 = 0.25;
const ASIDE_CELLS: f32 = 0.75;
/// How far that line may pass over the height of the stream, where its water would spill.
const OVER_M: f32 = 0.5;
/// How far under it, where the channel is only dug deeper: for the streams of the generator,
/// whose valleys are wide, so that there are fewer points to move.
pub const EASY_UNDER_M: f32 = 2.0;
/// The same for the channels that are in the relief of an older map, which a river has to
/// stay in.
pub const CLOSE_UNDER_M: f32 = 0.5;

/// A place of a stream.
#[derive(Clone, Copy)]
pub struct Node {
    pub at: Vec2,
    /// The level of the water, if it has to be that one rather than rest on the ground.
    pub level: Option<f32>,
    /// The height of the stream there, by which the points that are kept are chosen.
    pub height: f32,
    pub width: f32,
    pub depth: f32,
    /// How much land drains through it: the main stream is the one with the most.
    pub area: f32,
}

/// Streams that join on their way down.
pub struct Streams {
    pub nodes: Vec<Node>,
    /// The node that each runs into, or `NONE`.
    pub down: Vec<usize>,
    /// Where each node that runs into none goes on: a lake, the sea or the edge of the map.
    pub ends: Vec<Option<Node>>,
}

/// The rivers of `streams`, whose nodes are about `spacing_m` apart. `style` gives what the
/// rivers have in common and their width, from their mouths; their depth is set here.
/// `under_m` is how far under its stream a river may pass between two of its points.
pub fn network(
    streams: &Streams,
    spacing_m: f32,
    under_m: f32,
    style: impl Fn(&Node) -> Style,
) -> RiverNetwork {
    let Streams { nodes, down, ends } = streams;
    let count = nodes.len();
    // The main stream above each node, and how many run into it.
    let mut up = vec![NONE; count];
    let mut inflows = vec![0u32; count];
    for k in 0..count {
        let d = down[k];
        if d != NONE {
            inflows[d] += 1;
            if up[d] == NONE || nodes[k].area > nodes[up[d]].area {
                up[d] = k;
            }
        }
    }
    // A place of a chain: a node, or where the node before it ends.
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Key {
        Node(usize),
        End(usize),
    }
    let node_of = |key: Key| match key {
        Key::Node(k) => nodes[k],
        Key::End(k) => ends[k].expect("a chain only ends where there is an end"),
    };
    let mut chains: Vec<(f32, Vec<Key>)> = (0..count)
        .filter(|&k| inflows[k] == 0)
        .filter_map(|source| {
            let mut chain = vec![Key::Node(source)];
            let mut length = 0.0;
            let mut junctions = false;
            let mut k = source;
            let mouth = loop {
                let d = down[k];
                if d == NONE {
                    if ends[k].is_some() {
                        chain.push(Key::End(k));
                    }
                    break k;
                }
                length += nodes[k].at.distance(nodes[d].at);
                chain.push(Key::Node(d));
                if up[d] != k {
                    break k;
                }
                junctions |= inflows[d] > 1;
                k = d;
            };
            let stub = down[mouth] != NONE && !junctions && length < LEAST_M;
            (!stub && chain.len() > 1).then_some((nodes[mouth].area, chain))
        })
        .collect();
    // The largest first: they are named first, and kept if there are too many.
    chains.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    chains.truncate(MAX_RIVERS);
    // The nodes that another chain ends on have to be points of the one they are in.
    let mut joined = vec![false; count];
    for (_, chain) in &chains {
        if let Some(&Key::Node(last)) = chain.last() {
            joined[last] = true;
        }
    }
    let mut points: Vec<(PointId, Point)> = Vec::new();
    let mut ids: BTreeMap<Key, PointId> = BTreeMap::new();
    let mut paths = Vec::new();
    let mut next = 0u32;
    for (_, chain) in chains {
        let places: Vec<Node> = chain.iter().map(|&key| node_of(key)).collect();
        let mut kept = vec![false; places.len()];
        let mut from = 0;
        for i in 0..places.len() {
            let anchor =
                i == 0 || i + 1 == places.len() || matches!(chain[i], Key::Node(k) if joined[k]);
            if anchor {
                kept[i] = true;
                simplify(&places, from, i, spacing_m, under_m, &mut kept);
                from = i;
            }
        }
        // The mouth is the last node: its river is as wide as it is there.
        let mouth = (chain.iter().rev())
            .find_map(|&key| match key {
                Key::Node(k) if !(joined[k] && down[k] != NONE) => Some(nodes[k]),
                _ => None,
            })
            .unwrap_or(places[places.len() - 1]);
        let mut style = style(&mouth);
        // A river can end on a sill or a shallow: its depth is the median one along it, so
        // that the setting says how deep it is, and a change of it stays in proportion.
        let mut depths: Vec<f32> = places.iter().map(|place| place.depth).collect();
        depths.sort_by(f32::total_cmp);
        style.depth_m = depths[depths.len() / 2];
        let style = style.clamped();
        if points.len() + kept.iter().filter(|&&kept| kept).count() > MAX_POINTS {
            break;
        }
        let mut through: Vec<PointId> = Vec::new();
        for (&key, node) in
            (chain.iter().zip(&places).zip(&kept)).filter_map(|(pair, &kept)| kept.then_some(pair))
        {
            let id = *ids.entry(key).or_insert_with(|| {
                next += 1;
                let height = node.level.map_or(Height::Auto, Height::Fixed);
                let mut point = Point::new(node.at, height);
                point.width = (node.width / style.width_m).clamp(FACTOR.0, FACTOR.1);
                point.depth = (node.depth / style.depth_m).clamp(FACTOR.0, FACTOR.1);
                points.push((PointId(next), point));
                PointId(next)
            });
            if through.last() != Some(&id) {
                through.push(id);
            }
        }
        if through.len() > 1 {
            paths.push((style, through));
        }
    }
    let mut used = std::collections::BTreeSet::new();
    let paths: Vec<Path<Style>> = paths
        .into_iter()
        .enumerate()
        .map(|(i, (style, through))| {
            used.extend(through.iter().copied());
            next += 1;
            Path {
                id: PathId(next),
                name: format!("River {}", i + 1),
                style,
                points: through,
            }
        })
        .collect();
    points.retain(|(id, _)| used.contains(id));
    RiverNetwork::from_parts(points, paths).expect("the rivers of streams are sound")
}

/// Keeps the places between `from` and `to` that the straight line between those two, in
/// plan and in height, is too far from.
fn simplify(
    places: &[Node],
    from: usize,
    to: usize,
    spacing_m: f32,
    under_m: f32,
    kept: &mut [bool],
) {
    let mut open = vec![(from, to)];
    while let Some((from, to)) = open.pop() {
        if to <= from + 1 {
            continue;
        }
        let (a, b) = (places[from], places[to]);
        let worst = (from + 1..to)
            .map(|i| {
                let place = places[i];
                let (t, away) = nearest(a.at, b.at, place.at);
                let plan = (ASIDE_WIDTHS * place.width).max(ASIDE_CELLS * spacing_m);
                let height = a.height + (b.height - a.height) * t;
                let over = height - place.height;
                let error = (away / plan).max(over / OVER_M).max(-over / under_m);
                (i, error)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let Some((mut split, error)) = worst else {
            continue;
        };
        if error <= 1.0 {
            if a.at.distance(b.at) <= APART_M {
                continue;
            }
            split = (from + to) / 2;
        }
        kept[split] = true;
        open.push((from, split));
        open.push((split, to));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A river that ends on a shallow keeps its own depth as its setting, and every point
    /// stays as deep as the stream was there.
    #[test]
    fn the_depth_of_a_river_is_not_that_of_a_shallow_mouth() {
        let depths = [1.5, 2.0, 2.4, 2.2, 0.3];
        let nodes = (depths.iter().enumerate())
            .map(|(i, &depth)| Node {
                at: Vec2::new(300.0 * i as f32, 0.0),
                level: None,
                height: 0.0,
                width: 10.0,
                depth,
                area: (i + 1) as f32,
            })
            .collect();
        let streams = Streams {
            nodes,
            down: vec![1, 2, 3, 4, NONE],
            ends: vec![None; 5],
        };
        let network = network(&streams, 4.0, EASY_UNDER_M, |_| Style::default());
        let river = &network.paths()[0];
        assert_eq!(river.style.depth_m, 2.0);
        for id in &river.points {
            let point = network.points()[id];
            let was = depths[(point.position.x / 300.0).round() as usize];
            assert!((river.style.depth_m * point.depth - was).abs() < 1e-5);
        }
    }

    /// A generated river does not cut across a bend that leaves its valley floor.
    #[test]
    fn a_bend_of_a_stream_keeps_its_point() {
        let spacing = 8.0;
        let nodes = [(0.0, 0.0), (100.0, spacing), (200.0, 0.0)]
            .into_iter()
            .enumerate()
            .map(|(i, (x, z))| Node {
                at: Vec2::new(x, z),
                level: None,
                height: 0.0,
                width: 10.0,
                depth: 1.0,
                area: (i + 1) as f32,
            })
            .collect();
        let streams = Streams {
            nodes,
            down: vec![1, 2, NONE],
            ends: vec![None; 3],
        };
        let network = network(&streams, spacing, EASY_UNDER_M, |_| Style::default());
        assert_eq!(network.paths()[0].points.len(), 3);
    }
}
