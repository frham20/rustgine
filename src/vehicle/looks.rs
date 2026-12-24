//! What the Jeep looks like in a scene without a player: boxes and cylinders, for the body,
//! the wheels and the parts of the suspension.

use super::{spec, Vehicle};
use crate::{
    ecs::id::ModelId,
    models::model::{bounds, Distances, Level, Material, Model, Part, Vertex, MAX_LEVELS},
    scene::ModelInstance,
};
use glam::{Mat4, Quat, Vec3};
use std::{f32::consts::TAU, sync::LazyLock};

/// The sides of a cylinder.
const SIDES: usize = 32;
const LUGS: usize = 18;
const SPOKES: usize = 5;
/// Where the suspension holds to the body, on the right: the top of the spring and the
/// inner end of the arm. Along the vehicle, both are at the axle.
const SPRING_TOP: [f32; 2] = [0.52, 0.18];
const ARM_INNER: [f32; 2] = [0.40, -0.33];
/// How far inside the hub they end.
const HUB_INNER_M: f32 = 0.16;
const SPRING_RADIUS_M: f32 = 0.055;
const ARM_RADIUS_M: f32 = 0.035;

/// The models of the parts, which are the same for the whole run.
struct Parts {
    body: ModelId,
    wheel: ModelId,
    /// A cylinder of radius 1 along Y from 0 to 1, stretched between two points.
    link: ModelId,
}

static PARTS: LazyLock<Parts> = LazyLock::new(|| Parts {
    body: ModelId::random(),
    wheel: ModelId::random(),
    link: ModelId::random(),
});

#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
    Z,
}

/// Gathers the triangles of the shapes, a material at a time.
#[derive(Default)]
struct Builder {
    level: Level,
    materials: Vec<Material>,
}

impl Builder {
    /// What is added next is made of this. The color is linear.
    fn material(&mut self, name: &str, color: [f32; 3], metal: f32, roughness: f32) {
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
    fn block_at(&mut self, at: Mat4, min: Vec3, max: Vec3) {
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

    fn block(&mut self, min: [f32; 3], max: [f32; 3]) {
        self.block_at(Mat4::IDENTITY, min.into(), max.into());
    }

    /// The same box on the left and on the right.
    fn pair(&mut self, min: [f32; 3], max: [f32; 3]) {
        self.block(min, max);
        self.block([-max[0], min[1], min[2]], [-min[0], max[1], max[2]]);
    }

    /// A cylinder from `from`, along an axis.
    fn cylinder(&mut self, from: Vec3, axis: Axis, length: f32, radius: f32) {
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

    fn finish(self, id: ModelId) -> Model {
        let (min, max) = bounds(&self.level);
        Model {
            id,
            source: String::new(),
            warnings: Vec::new(),
            distances: Distances {
                ends_m: [0.0; MAX_LEVELS - 1],
                hide_m: None,
            },
            min,
            max,
            bones: Vec::new(),
            levels: vec![self.level],
            materials: self.materials,
            pictures: Vec::new(),
        }
    }
}

fn rubber(builder: &mut Builder) {
    builder.material("Rubber", [0.012, 0.012, 0.013], 0.0, 0.9);
}

/// In the space of the body. The front is at -2.16 and the spare wheel ends at 2.62.
fn body(id: ModelId) -> Model {
    let mut b = Builder::default();
    b.material("Paint", [0.50, 0.085, 0.012], 0.0, 0.35);
    // The hood and the engine bay, narrow between the wheels.
    b.block([-0.62, -0.15, -2.02], [0.62, 0.42, -0.78]);
    // The doors, then the tub between and over the rear wheels.
    b.block([-0.78, -0.27, -0.78], [0.78, 0.42, 1.02]);
    b.block([-0.62, -0.20, 1.02], [0.62, 0.42, 2.14]);
    b.pair([0.60, 0.26, 1.02], [0.78, 0.42, 2.14]);
    // The posts around the four doors, and the rail that they hold.
    for z in [-0.48, 0.32, 1.06, 2.04] {
        b.pair([0.66, 0.42, z], [0.72, 1.04, z + 0.08]);
    }
    b.block([-0.72, 0.98, -0.48], [0.72, 1.05, 2.12]);
    b.material("Black", [0.02, 0.02, 0.022], 0.0, 0.6);
    // The hard top, the fenders, the bumpers and the steps.
    b.block([-0.72, 1.05, -0.48], [0.72, 1.118, 2.12]);
    b.pair([0.62, 0.22, -1.96], [0.94, 0.27, -0.84]);
    b.pair([0.62, 0.22, 1.04], [0.94, 0.27, 2.14]);
    b.block([-0.84, -0.26, -2.16], [0.84, -0.06, -2.00]);
    b.block([-0.80, -0.22, 2.12], [0.80, -0.04, 2.27]);
    b.pair([0.76, -0.36, -0.80], [0.86, -0.30, 1.05]);
    // The seven slots of the grille.
    for slot in -3..=3 {
        let x = 0.085 * slot as f32;
        b.block([x - 0.025, 0.02, -2.03], [x + 0.025, 0.32, -2.0]);
    }
    b.material("Glass", [0.015, 0.02, 0.025], 0.0, 0.08);
    b.block([-0.67, 0.42, -0.44], [0.67, 0.98, 2.09]);
    b.material("Frame", [0.05, 0.05, 0.055], 0.6, 0.5);
    b.pair([0.34, -0.39, -2.05], [0.46, -0.27, 2.15]);
    b.block([-0.40, -0.40, -0.55], [0.40, -0.28, 0.75]);
    b.material("Lamps", [0.85, 0.83, 0.75], 0.0, 0.15);
    for x in [-0.44, 0.44] {
        b.cylinder(Vec3::new(x, 0.19, -2.05), Axis::Z, 0.05, 0.10);
    }
    b.material("Tail lamps", [0.45, 0.01, 0.01], 0.0, 0.2);
    b.pair([0.64, 0.10, 2.10], [0.76, 0.30, 2.18]);
    rubber(&mut b);
    let spare = Vec3::new(0.0, 0.27, 2.62 - spec::TIRE_WIDTH_M);
    b.cylinder(spare, Axis::Z, spec::TIRE_WIDTH_M, spec::TIRE_RADIUS_M);
    b.finish(id)
}

/// The axle is along X, through the origin.
fn wheel(id: ModelId) -> Model {
    let mut b = Builder::default();
    let half = 0.5 * spec::TIRE_WIDTH_M;
    let lug = 0.015;
    let around = |i: usize, count: usize| Mat4::from_rotation_x(TAU * i as f32 / count as f32);
    rubber(&mut b);
    b.cylinder(
        Vec3::X * -half,
        Axis::X,
        2.0 * half,
        spec::TIRE_RADIUS_M - lug,
    );
    for i in 0..LUGS {
        b.block_at(
            around(i, LUGS),
            Vec3::new(-half, spec::TIRE_RADIUS_M - 0.05, -0.035),
            Vec3::new(half, spec::TIRE_RADIUS_M, 0.035),
        );
    }
    b.material("Rim", [0.05, 0.05, 0.055], 0.5, 0.4);
    let rim = half + 0.004;
    b.cylinder(Vec3::X * -rim, Axis::X, 2.0 * rim, 0.225);
    b.material("Spokes", [0.60, 0.60, 0.62], 0.7, 0.35);
    let spoke = half + 0.016;
    b.cylinder(Vec3::X * -spoke, Axis::X, 2.0 * spoke, 0.06);
    for i in 0..SPOKES {
        b.block_at(
            around(i, SPOKES),
            Vec3::new(-spoke, 0.03, -0.024),
            Vec3::new(spoke, 0.21, 0.024),
        );
    }
    b.finish(id)
}

fn link(id: ModelId) -> Model {
    let mut b = Builder::default();
    b.material("Suspension", [0.45, 0.45, 0.47], 0.6, 0.4);
    b.cylinder(Vec3::ZERO, Axis::Y, 1.0, 1.0);
    b.finish(id)
}

/// Makes a model, with this identity.
type Make = fn(ModelId) -> Model;

/// The models of the parts, for the renderer to load, with how to make each.
pub fn models() -> [(ModelId, Make); 3] {
    [(PARTS.body, body), (PARTS.wheel, wheel), (PARTS.link, link)]
}

/// A link between two points.
fn between(from: Vec3, to: Vec3, radius: f32) -> Mat4 {
    let along = to - from;
    let length = along.length().max(1e-3);
    Mat4::from_scale_rotation_translation(
        Vec3::new(radius, length, radius),
        Quat::from_rotation_arc(Vec3::Y, along / length),
        from,
    )
}

/// The parts of the vehicle where they are now.
pub fn instances(vehicle: &Vehicle) -> Vec<ModelInstance> {
    let shown = |model, world| ModelInstance {
        model,
        world,
        cast_shadows: true,
        pose: None,
    };
    let body = vehicle.matrix();
    let mut parts = vec![shown(PARTS.body, body)];
    for wheel in &vehicle.wheels {
        let hub = wheel.rest + Vec3::Y * wheel.travel;
        let turned = Quat::from_rotation_y(wheel.steer) * Quat::from_rotation_x(-wheel.angle);
        let placed = Mat4::from_rotation_translation(turned, hub);
        parts.push(shown(PARTS.wheel, body * placed));
        let side = hub.x.signum();
        let inner = hub - Vec3::X * (side * HUB_INNER_M);
        for ([x, y], radius) in [(SPRING_TOP, SPRING_RADIUS_M), (ARM_INNER, ARM_RADIUS_M)] {
            let held = Vec3::new(side * x, y, hub.z);
            parts.push(shown(PARTS.link, body * between(held, inner, radius)));
        }
    }
    parts
}
