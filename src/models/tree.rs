//! What of a model that stands like a tree is solid, found in its mesh, for what runs into
//! a copy of it. A trunk is a ring that a level plane cuts out of the mesh: a leaf, a card
//! or a wall gives a line that does not close, or one that is not the ring of a trunk. The
//! crown is how far from the middle the mesh reaches at each height.

use super::model::Level;
use glam::{Vec2, Vec3};
use std::{collections::HashMap, f32::consts::TAU};

/// The height that the trunks are looked for at, in metres above the origin, and the two
/// around it that tell which way they lean.
const HEIGHT_M: f32 = 1.0;
const LEAN_M: [f32; 2] = [0.5, 1.5];
/// A model that is lower than this is no tree. A ring thinner than the least radius is a
/// branch, one thicker than the most, or than a tenth of the height, is no trunk, and
/// neither is one this far from the origin.
const LEAST_HEIGHT_M: f32 = 3.0;
const LEAST_RADIUS_M: f32 = 0.08;
const MOST_RADIUS_M: f32 = 1.2;
const SLENDER: f32 = 10.0;
const MOST_AWAY_M: f32 = 2.0;
/// The most trunks of one model, the thickest.
const MOST: usize = 4;
/// The part of the height of the model that a trunk goes up to.
const TOP: f32 = 0.8;
/// The slices that the height of a crown is cut into, and the part of the points of a
/// slice that are within its radius: a little less than the foliage reaches.
pub const SLICES: usize = 12;
const WITHIN: f32 = 0.75;
/// Points of a cut that are this close are the same one.
const WELD_M: f32 = 1e-4;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Trunk {
    /// Where its axis meets the level of the origin, along X and Z.
    pub foot: Vec2,
    /// How far its axis goes aside for each metre up.
    pub lean: Vec2,
    pub radius: f32,
    /// How far above the origin it starts and ends.
    pub base: f32,
    pub height: f32,
}

/// The foliage, around the vertical through the origin.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Crown {
    /// How far above the origin it goes.
    pub height: f32,
    /// For each slice of that height, from the origin up.
    pub radii: [f32; SLICES],
}

/// What is solid of a model.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Tree {
    pub trunks: Vec<Trunk>,
    /// Only of a model that has a trunk.
    pub crown: Option<Crown>,
}

/// A closed line of a cut that is about round.
#[derive(Clone, Copy)]
struct Ring {
    middle: Vec2,
    radius: f32,
}

/// What is solid of the model whose finest level is `level` and that reaches `top` metres
/// above its origin.
pub fn find(level: &Level, top: f32) -> Tree {
    let trunks = trunks(level, top);
    let crown = (!trunks.is_empty()).then(|| crown(level, top));
    Tree { trunks, crown }
}

/// How far the mesh reaches from the middle at each height.
fn crown(level: &Level, top: f32) -> Crown {
    let mut slices: [Vec<f32>; SLICES] = Default::default();
    for vertex in &level.vertices {
        let [x, y, z] = vertex.position;
        if (0.0..=top).contains(&y) {
            let slice = ((y / top * SLICES as f32) as usize).min(SLICES - 1);
            slices[slice].push(Vec2::new(x, z).length());
        }
    }
    let radii = slices.map(|mut away| {
        if away.is_empty() {
            return 0.0;
        }
        let at = (WITHIN * (away.len() - 1) as f32).round() as usize;
        *away.select_nth_unstable_by(at, f32::total_cmp).1
    });
    Crown { height: top, radii }
}

fn trunks(level: &Level, top: f32) -> Vec<Trunk> {
    if top < LEAST_HEIGHT_M {
        return Vec::new();
    }
    let mut found = rings(level, HEIGHT_M);
    found.retain(|ring| {
        (LEAST_RADIUS_M..=MOST_RADIUS_M).contains(&ring.radius)
            && ring.radius * SLENDER <= top
            && ring.middle.length() <= MOST_AWAY_M
    });
    found.sort_by(|a, b| b.radius.total_cmp(&a.radius));
    // A ring within a thicker one is the same trunk, such as its bark and a collar.
    let mut kept: Vec<Ring> = Vec::new();
    for ring in found {
        if kept.len() < MOST
            && (kept.iter()).all(|other| other.middle.distance(ring.middle) > other.radius)
        {
            kept.push(ring);
        }
    }
    let around = LEAN_M.map(|height| rings(level, height));
    kept.into_iter()
        .map(|ring| {
            let near = |rings: &[Ring]| {
                rings
                    .iter()
                    .map(|other| (other.middle.distance(ring.middle), other.middle))
                    .filter(|&(away, _)| away < ring.radius + 0.25)
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, middle)| middle)
            };
            let lean = match (near(&around[0]), near(&around[1])) {
                (Some(low), Some(high)) => (high - low) / (LEAN_M[1] - LEAN_M[0]),
                _ => Vec2::ZERO,
            };
            Trunk {
                foot: ring.middle - lean * HEIGHT_M,
                lean,
                radius: ring.radius,
                base: 0.0,
                height: TOP * top,
            }
        })
        .collect()
}

/// The rings that the plane at `height` cuts out of the triangles of `level`.
fn rings(level: &Level, height: f32) -> Vec<Ring> {
    let corner = |index: u32| Vec3::from(level.vertices[index as usize].position);
    // The points of the cut, each once, and the pieces of line between them.
    let mut points: Vec<Vec2> = Vec::new();
    let mut known: HashMap<[i32; 2], usize> = HashMap::new();
    let mut pieces: Vec<[usize; 2]> = Vec::new();
    for triangle in level.indices.as_chunks::<3>().0 {
        let corners = triangle.map(corner);
        let mut ends = [0; 2];
        let mut count = 0;
        for i in 0..3 {
            let (mut a, mut b) = (corners[i], corners[(i + 1) % 3]);
            if (a.y < height) == (b.y < height) {
                continue;
            }
            // From the lower one, so that both triangles of an edge get the same point.
            if a.y > b.y {
                std::mem::swap(&mut a, &mut b);
            }
            let cut = a.lerp(b, (height - a.y) / (b.y - a.y));
            let point = Vec2::new(cut.x, cut.z);
            let key = (point / WELD_M).round().as_ivec2().to_array();
            ends[count] = *known.entry(key).or_insert_with(|| {
                points.push(point);
                points.len() - 1
            });
            count += 1;
        }
        if count == 2 && ends[0] != ends[1] {
            pieces.push(ends);
        }
    }
    // The lines that the pieces make, each known by one of its points.
    let mut line: Vec<usize> = (0..points.len()).collect();
    fn root(line: &mut [usize], mut point: usize) -> usize {
        while line[point] != point {
            line[point] = line[line[point]];
            point = line[point];
        }
        point
    }
    let mut ends = vec![0_u32; points.len()];
    for &[a, b] in &pieces {
        let (first, second) = (root(&mut line, a), root(&mut line, b));
        line[first] = second;
        ends[a] += 1;
        ends[b] += 1;
    }
    let mut lines: HashMap<usize, Vec<[usize; 2]>> = HashMap::new();
    for &piece in &pieces {
        lines
            .entry(root(&mut line, piece[0]))
            .or_default()
            .push(piece);
    }
    lines
        .into_values()
        .filter(|pieces| pieces.len() >= 3)
        .filter(|pieces| pieces.iter().flatten().all(|&point| ends[point] >= 2))
        .filter_map(|pieces| {
            let halves = || {
                pieces.iter().map(|&[a, b]| {
                    let (a, b) = (points[a], points[b]);
                    ((a + b) * 0.5, a.distance(b))
                })
            };
            let length: f32 = halves().map(|(_, long)| long).sum();
            let middle = halves().map(|(at, long)| at * long).sum::<Vec2>() / length;
            let radius = halves()
                .map(|(at, long)| at.distance(middle) * long)
                .sum::<f32>()
                / length;
            // About as far from its middle all around, and no longer than such a ring.
            let round: f32 = halves()
                .filter(|(at, _)| (0.6 * radius..1.4 * radius).contains(&at.distance(middle)))
                .map(|(_, long)| long)
                .sum();
            (round >= 0.8 * length && length <= 1.4 * TAU * radius)
                .then_some(Ring { middle, radius })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::model::Vertex;

    /// Adds to `level` a tube of 12 sides from 0 to `top` whose axis leaves `foot` and
    /// goes `lean` aside for each metre up.
    fn tube(level: &mut Level, foot: Vec2, lean: Vec2, radius: f32, top: f32) {
        let first = level.vertices.len() as u32;
        let sides = 12;
        for i in 0..sides {
            let (sin, cos) = (TAU * i as f32 / sides as f32).sin_cos();
            let low = foot + radius * Vec2::new(cos, sin);
            let high = low + lean * top;
            level
                .vertices
                .extend([vertex(low.x, 0.0, low.y), vertex(high.x, top, high.y)]);
        }
        level.indices.extend((0..sides).flat_map(|i| {
            let (a, b) = (first + 2 * i, first + 2 * ((i + 1) % sides));
            [a, b, a + 1, b, b + 1, a + 1]
        }));
    }

    fn vertex(x: f32, y: f32, z: f32) -> Vertex {
        Vertex {
            position: [x, y, z],
            normal: [0.0; 3],
            uv: [0.0; 2],
        }
    }

    #[test]
    fn the_trunks_and_the_crown_of_a_tree_are_found() {
        let mut level = Level::default();
        tube(
            &mut level,
            Vec2::new(0.4, 0.0),
            Vec2::new(0.1, 0.0),
            0.2,
            12.0,
        );
        tube(&mut level, Vec2::new(-0.4, 0.1), Vec2::ZERO, 0.3, 12.0);
        // A card such as a leaf, which closes no ring.
        let card = level.vertices.len() as u32;
        level.vertices.extend([
            vertex(1.5, 0.0, -1.0),
            vertex(1.5, 3.0, -1.0),
            vertex(1.5, 0.0, 1.0),
        ]);
        level.indices.extend([card, card + 1, card + 2]);
        let tree = find(&level, 15.0);
        let trunks = tree.trunks;
        // The crown reaches as far as most of the mesh at each height, none where
        // there is nothing.
        let radii = tree.crown.unwrap().radii;
        assert!(radii[0] > 0.3 && radii[5] == 0.0, "{radii:?}");
        assert_eq!(trunks.len(), 2);
        let (thick, thin) = (trunks[0], trunks[1]);
        assert!((thick.radius - 0.3).abs() < 0.02 && (thin.radius - 0.2).abs() < 0.02);
        assert!(thick.foot.distance(Vec2::new(-0.4, 0.1)) < 0.01);
        assert!(thin.foot.distance(Vec2::new(0.4, 0.0)) < 0.01);
        assert!(thin.lean.distance(Vec2::new(0.1, 0.0)) < 0.01);
        assert_eq!(thin.height, TOP * 15.0);
        // A low rock, and a wall all around, are no trees.
        let mut rock = Level::default();
        tube(&mut rock, Vec2::ZERO, Vec2::ZERO, 1.0, 2.0);
        assert_eq!(find(&rock, 2.0), Tree::default());
        let mut wall = Level::default();
        tube(&mut wall, Vec2::ZERO, Vec2::ZERO, 3.0, 8.0);
        assert_eq!(find(&wall, 8.0), Tree::default());
    }
}
