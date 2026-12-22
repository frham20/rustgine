//! Where a ray meets a model, for the clicks in the editor.

use super::model::Level;
use glam::Vec3;
use rayon::prelude::*;

/// A level with fewer triangles is taken for a stand-in, such as crossed cards, which
/// has not the outline of the model.
const MIN_TRIANGLES: usize = 200;
/// Triangles that a thread looks at in one go.
const CHUNK: usize = 1 << 14;

/// The triangles of a model that a ray is held against.
pub struct Solid {
    corners: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
}

impl Solid {
    /// The triangles of the coarsest level that has the shape of the model.
    pub fn new(levels: &[Level]) -> Self {
        let level = levels
            .iter()
            .rev()
            .find(|level| level.triangles() >= MIN_TRIANGLES)
            .unwrap_or(&levels[0]);
        Self {
            corners: level.vertices.iter().map(|v| v.position.into()).collect(),
            triangles: level.indices.as_chunks::<3>().0.to_vec(),
        }
    }

    /// How far along the ray the first triangle is, in lengths of `direction`.
    pub fn hit(&self, origin: Vec3, direction: Vec3) -> Option<f32> {
        self.triangles
            .par_chunks(CHUNK)
            .filter_map(|some| {
                some.iter()
                    .filter_map(|corners| {
                        let corners = corners.map(|corner| self.corners[corner as usize]);
                        meet(corners, origin, direction)
                    })
                    .min_by(f32::total_cmp)
            })
            .min_by(f32::total_cmp)
    }
}

/// Where a ray meets a triangle, from either side (Möller and Trumbore).
fn meet([a, b, c]: [Vec3; 3], origin: Vec3, direction: Vec3) -> Option<f32> {
    let (ab, ac) = (b - a, c - a);
    let across = direction.cross(ac);
    let size = ab.dot(across);
    if size == 0.0 {
        return None;
    }
    let from_a = origin - a;
    let u = from_a.dot(across) / size;
    let up = from_a.cross(ab);
    let v = direction.dot(up) / size;
    let t = ac.dot(up) / size;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::model::Vertex;

    #[test]
    fn a_ray_meets_the_nearest_triangle() {
        let at = |x: f32, y: f32, z: f32| Vertex {
            position: [x, y, z],
            normal: [0.0; 3],
            uv: [0.0; 2],
        };
        let level = Level {
            vertices: [-5.0, -2.0]
                .iter()
                .flat_map(|&z| [at(0.0, 0.0, z), at(1.0, 0.0, z), at(0.0, 1.0, z)])
                .collect(),
            indices: (0..6).collect(),
            parts: Vec::new(),
        };
        let solid = Solid::new(&[level]);
        let ahead = |x, y| solid.hit(Vec3::new(x, y, 0.0), Vec3::NEG_Z * 2.0);
        assert_eq!(ahead(0.25, 0.25), Some(1.0));
        assert_eq!(ahead(0.8, 0.8), None);
        assert_eq!(solid.hit(Vec3::new(0.25, 0.25, 0.0), Vec3::Z), None);
    }
}
