//! The shape of a model that is a rock, for what runs into a copy of it: the 26 planes
//! that close it in, facing the faces, edges and corners of a cube. A rock is a model
//! whose mesh is closed, where a bush or a tuft of grass is made of cards, which are not.

use super::model::Level;
use glam::{Vec2, Vec3};
use std::collections::HashMap;

pub const SIDES: usize = 26;
/// A mesh with fewer of its edges than this part on one triangle alone is closed.
const OPEN: f32 = 0.1;
/// Corners that are this close are the same one.
const WELD_M: f32 = 1e-3;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rock {
    /// How far the mesh goes from the origin each of the ways.
    pub planes: [f32; SIDES],
    /// How far it goes from the vertical through the origin.
    pub radius: f32,
}

/// The ways that the planes face.
pub fn ways() -> [Vec3; SIDES] {
    // The 27 places of a cube of three, without its middle, which is the 14th.
    std::array::from_fn(|i| {
        let place = i + usize::from(i >= 13);
        let at = |step: usize| (place / step % 3) as f32 - 1.0;
        Vec3::new(at(1), at(3), at(9)).normalize()
    })
}

/// The shape of the model whose finest level is `level`, if its mesh is closed.
pub fn find(level: &Level) -> Option<Rock> {
    if level.indices.is_empty() || !closed(level) {
        return None;
    }
    let ways = ways();
    let mut planes = [f32::MIN; SIDES];
    let mut radius: f32 = 0.0;
    for vertex in &level.vertices {
        let at = Vec3::from(vertex.position);
        radius = radius.max(Vec2::new(at.x, at.z).length());
        for (plane, way) in planes.iter_mut().zip(ways) {
            *plane = plane.max(way.dot(at));
        }
    }
    Some(Rock { planes, radius })
}

fn closed(level: &Level) -> bool {
    // A mesh has its corners once for each place of a picture that they show.
    let mut known: HashMap<[i32; 3], u32> = HashMap::new();
    let welded: Vec<u32> = (level.vertices.iter())
        .map(|vertex| {
            let key = (Vec3::from(vertex.position) / WELD_M).round().as_ivec3();
            let next = known.len() as u32;
            *known.entry(key.to_array()).or_insert(next)
        })
        .collect();
    let mut edges: HashMap<[u32; 2], u32> = HashMap::new();
    for triangle in level.indices.as_chunks::<3>().0 {
        let corners = triangle.map(|index| welded[index as usize]);
        for i in 0..3 {
            let (a, b) = (corners[i], corners[(i + 1) % 3]);
            if a != b {
                *edges.entry([a.min(b), a.max(b)]).or_default() += 1;
            }
        }
    }
    let open = edges.values().filter(|&&count| count == 1).count();
    (open as f32) < OPEN * edges.len() as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::model::Vertex;

    /// A box of corners at ±`half`, closed, or without its lid.
    fn block(half: Vec3, closed: bool) -> Level {
        let vertices = (0..8)
            .map(|bits| {
                let side = |axis: usize| if bits >> axis & 1 == 0 { -1.0 } else { 1.0 };
                Vertex {
                    position: (half * Vec3::new(side(0), side(1), side(2))).to_array(),
                    normal: [0.0; 3],
                    uv: [0.0; 2],
                }
            })
            .collect();
        let sides = [
            [0, 4, 6, 2],
            [1, 3, 7, 5],
            [0, 1, 5, 4],
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [2, 6, 7, 3],
        ];
        let indices = sides[..if closed { 6 } else { 5 }]
            .iter()
            .flat_map(|&[a, b, c, d]| [a, b, c, a, c, d])
            .collect();
        Level {
            vertices,
            indices,
            ..Level::default()
        }
    }

    #[test]
    fn only_a_closed_mesh_is_a_rock() {
        let half = Vec3::new(1.0, 2.0, 3.0);
        assert!(find(&block(half, false)).is_none());
        let rock = find(&block(half, true)).unwrap();
        assert!((rock.radius - 10.0_f32.sqrt()).abs() < 1e-3);
        for (plane, way) in rock.planes.iter().zip(ways()) {
            assert!((plane - way.abs().dot(half)).abs() < 1e-3);
        }
    }
}
