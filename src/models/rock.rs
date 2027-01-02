//! The shape of a model that is a rock, for what runs into a copy of it: the height of its
//! top over a grid, as its mesh has it. A rock is a model whose mesh is closed, where a
//! bush or a tuft of grass is made of cards, which are not.

use super::model::Level;
use glam::{Vec2, Vec3};
use std::collections::HashMap;

/// The cells of the grid along each of its sides.
const CELLS: usize = 48;
/// A mesh with fewer of its edges than this part on one triangle alone is closed.
const OPEN: f32 = 0.1;
/// Corners that are this close are the same one.
const WELD_M: f32 = 1e-3;

#[derive(Clone, PartialEq, Debug)]
pub struct Rock {
    /// The corner of the grid where x and z are the lowest, and the size of a cell.
    low: Vec2,
    cell: Vec2,
    /// The height of the top at each corner of the cells, row after row along x, that of
    /// the lowest point of the mesh where the mesh is not over it.
    tops: Vec<f32>,
    /// How far the mesh goes from the vertical through the origin.
    pub radius: f32,
    /// The height of its highest point.
    pub highest: f32,
    /// The corners of the box that it is, if it was set by hand as one, for its edges
    /// to be shown: bit `axis` of a place says on which side of the box it is.
    pub corners: Option<[Vec3; 8]>,
}

impl Rock {
    /// It, `margin` metres wider and taller, or tighter if the margin is negative.
    pub fn grown(&self, margin: f32) -> Self {
        let factor = |size: f32| ((size + margin) / size.max(1e-3)).max(0.05);
        let (across, up) = (factor(self.radius), factor(self.highest));
        Self {
            low: self.low * across,
            cell: self.cell * across,
            // What is under the origin stays.
            tops: (self.tops.iter())
                .map(|&top| if top > 0.0 { top * up } else { top })
                .collect(),
            radius: self.radius * across,
            highest: self.highest * up,
            corners: None,
        }
    }

    /// The height of its top over a place of the map plane of its model, if it is there.
    pub fn top(&self, at: Vec2) -> Option<f32> {
        let place = (at - self.low) / self.cell;
        let inside = 0.0..CELLS as f32;
        if !inside.contains(&place.x) || !inside.contains(&place.y) {
            return None;
        }
        let (x, z) = (place.x as usize, place.y as usize);
        let part = place.fract();
        let row = |z: usize| {
            let first = z * (CELLS + 1) + x;
            self.tops[first] + (self.tops[first + 1] - self.tops[first]) * part.x
        };
        Some(row(z) + (row(z + 1) - row(z)) * part.y)
    }
}

/// The shape of the model whose finest level is `level`, if its mesh is closed.
#[cfg(test)]
pub fn find(level: &Level) -> Option<Rock> {
    relief(level).filter(|_| closed(level))
}

/// The height of the top of the mesh of `level`, closed or not.
pub fn relief(level: &Level) -> Option<Rock> {
    if level.indices.is_empty() {
        return None;
    }
    let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
    let mut radius: f32 = 0.0;
    for vertex in &level.vertices {
        let at = Vec3::from(vertex.position);
        (low, high) = (low.min(at), high.max(at));
        radius = radius.max(Vec2::new(at.x, at.z).length());
    }
    // A cell of nothing around the mesh, where the top comes down to its lowest.
    let size = Vec2::new(high.x - low.x, high.z - low.z).max(Vec2::splat(1e-3));
    let cell = size / (CELLS - 2) as f32;
    let corner = Vec2::new(low.x, low.z) - cell;
    let mut tops = vec![low.y; (CELLS + 1) * (CELLS + 1)];
    for triangle in level.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|i| Vec3::from(level.vertices[i as usize].position));
        raise(
            &mut tops,
            [a, b, c].map(|v| {
                let at = (Vec2::new(v.x, v.z) - corner) / cell;
                Vec3::new(at.x, v.y, at.y)
            }),
        );
    }
    Some(Rock {
        low: corner,
        cell,
        tops,
        radius,
        highest: high.y,
        corners: None,
    })
}

/// Raises the corners of the grid that are under a triangle, whose x and z are in cells.
fn raise(tops: &mut [f32], [a, b, c]: [Vec3; 3]) {
    let flat = |v: Vec3| Vec2::new(v.x, v.z);
    let (first, second) = (flat(b) - flat(a), flat(c) - flat(a));
    let area = first.perp_dot(second);
    // A triangle that stands on its edge is under no corner.
    if area.abs() < 1e-6 {
        return;
    }
    let low = flat(a).min(flat(b)).min(flat(c)).max(Vec2::ZERO);
    let high = flat(a)
        .max(flat(b))
        .max(flat(c))
        .min(Vec2::splat(CELLS as f32));
    for z in low.y.ceil() as usize..=high.y.floor() as usize {
        for x in low.x.ceil() as usize..=high.x.floor() as usize {
            let to = Vec2::new(x as f32, z as f32) - flat(a);
            let (u, v) = (to.perp_dot(second) / area, first.perp_dot(to) / area);
            if u >= -1e-4 && v >= -1e-4 && u + v <= 1.0 + 1e-4 {
                let height = a.y + (b.y - a.y) * u + (c.y - a.y) * v;
                let top = &mut tops[z * (CELLS + 1) + x];
                *top = top.max(height);
            }
        }
    }
}

/// Whether the mesh has next to no edge on one triangle alone.
pub fn closed(level: &Level) -> bool {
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
pub mod tests {
    use super::*;
    use crate::models::model::Vertex;

    /// A box of corners at ±`half`, closed, or without its lid.
    pub fn block(half: Vec3, closed: bool) -> Level {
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
        // The lid is the last one.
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
        assert!((rock.radius - 10.0_f32.sqrt()).abs() < 1e-3 && rock.highest == 2.0);
        assert_eq!(rock.top(Vec2::new(0.5, -2.5)), Some(2.0));
        assert_eq!(rock.top(Vec2::new(1.2, 0.0)), None);
    }
}
