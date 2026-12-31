//! Boxes and cylinders, for the models that the program makes itself: the Jeep and the
//! biplane of Play, when no model of the library stands for them.

use super::model::{bounds, Distances, Level, Material, Model, Part, Vertex, MAX_LEVELS};
use crate::ecs::id::ModelId;
use glam::{Mat4, Vec3};
use std::f32::consts::TAU;

/// The sides of a cylinder.
const SIDES: usize = 32;

#[derive(Clone, Copy)]
pub enum Axis {
    X,
    Y,
    Z,
}

/// Gathers the triangles of the shapes, a material at a time.
#[derive(Default)]
pub struct Builder {
    level: Level,
    materials: Vec<Material>,
}

impl Builder {
    /// What is added next is made of this. The color is linear.
    pub fn material(&mut self, name: &str, color: [f32; 3], metal: f32, roughness: f32) {
        self.level.parts.push(Part {
            material: self.materials.len() as u32,
            first: self.level.indices.len() as u32,
            count: 0,
        });
        self.materials.push(Material {
            name: name.into(),
            color,
            metal,
            roughness,
            ..Default::default()
        });
    }

    /// What is added next is a pane of this, which covers what is behind it by `opacity`.
    pub fn glass(&mut self, name: &str, color: [f32; 3], roughness: f32, opacity: f32) {
        self.material(name, color, 0.0, roughness);
        if let Some(material) = self.materials.last_mut() {
            material.transparent = true;
            material.opacity = opacity;
        }
    }

    /// A flat face, whose corners turn counterclockwise seen from outside.
    fn face(&mut self, corners: &[Vec3], normals: impl Fn(usize) -> Vec3) {
        let first = self.level.vertices.len() as u32;
        for (i, corner) in corners.iter().enumerate() {
            self.level.vertices.push(Vertex {
                position: corner.to_array(),
                normal: normals(i).to_array(),
                uv: [0.0; 2],
            });
        }
        for i in 1..corners.len() as u32 - 1 {
            self.level.indices.extend([first, first + i, first + i + 1]);
        }
        if let Some(part) = self.level.parts.last_mut() {
            part.count += 3 * (corners.len() as u32 - 2);
        }
    }

    /// A box between two corners, placed by `at`.
    pub fn block_at(&mut self, at: Mat4, min: Vec3, max: Vec3) {
        let (middle, half) = (0.5 * (min + max), 0.5 * (max - min));
        for axis in 0..3 {
            for side in [-1.0, 1.0] {
                let mut normal = Vec3::ZERO;
                normal[axis] = side;
                let mut a = Vec3::ZERO;
                a[(axis + 1) % 3] = 1.0;
                let b = normal.cross(a);
                let corners = [-a - b, a - b, a + b, b - a]
                    .map(|c| at.transform_point3(middle + (normal + c) * half));
                let normal = at.transform_vector3(normal);
                self.face(&corners, |_| normal);
            }
        }
    }

    pub fn block(&mut self, min: [f32; 3], max: [f32; 3]) {
        self.block_at(Mat4::IDENTITY, min.into(), max.into());
    }

    /// The same box on the left and on the right.
    pub fn pair(&mut self, min: [f32; 3], max: [f32; 3]) {
        self.block(min, max);
        self.block([-max[0], min[1], min[2]], [-min[0], max[1], max[2]]);
    }

    /// A cylinder from `from`, along an axis.
    pub fn cylinder(&mut self, from: Vec3, axis: Axis, length: f32, radius: f32) {
        // The three are right-handed, the first along the axis.
        let [along, u, v] = match axis {
            Axis::X => [Vec3::X, Vec3::Y, Vec3::Z],
            Axis::Y => [Vec3::Y, Vec3::Z, Vec3::X],
            Axis::Z => [Vec3::Z, Vec3::X, Vec3::Y],
        };
        let out = |i: usize| {
            let (sin, cos) = (TAU * i as f32 / SIDES as f32).sin_cos();
            u * cos + v * sin
        };
        let far = along * length;
        for i in 0..SIDES {
            let (a, b) = (out(i), out(i + 1));
            let (p, q) = (from + a * radius, from + b * radius);
            self.face(&[p, q, q + far, p + far], |corner| [a, b, b, a][corner]);
        }
        let ring: Vec<Vec3> = (0..SIDES).map(|i| from + out(i) * radius).collect();
        let end: Vec<Vec3> = ring.iter().map(|&p| p + far).collect();
        self.face(&end, |_| along);
        let start: Vec<Vec3> = ring.into_iter().rev().collect();
        self.face(&start, |_| -along);
    }

    pub fn finish(self, id: ModelId) -> Model {
        let (min, max) = bounds(&self.level);
        Model {
            id,
            source: String::new(),
            warnings: Vec::new(),
            distances: Distances {
                ends_m: [0.0; MAX_LEVELS - 1],
                hide_m: None,
                cast_shadows: true,
                shadow_lod_bias: 0,
            },
            min,
            max,
            bones: Vec::new(),
            levels: vec![self.level],
            materials: self.materials,
            pictures: Vec::new(),
            made_levels: 0,
        }
    }
}
