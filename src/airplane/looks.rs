//! What stands for the airplane: where the model of its entity goes, and the boxes of a
//! biplane for an entity that has none.

use super::{spec, Airplane};
use crate::{
    ecs::id::ModelId,
    models::{
        model::Model,
        shapes::{Axis, Builder},
    },
    scene::ModelInstance,
};
use glam::{Mat4, Quat, Vec3};
use std::sync::LazyLock;

/// From the space of a model to that of the body. The model may face any way in its file:
/// `turn` radians about its up axis bring its nose to -Z. `min` and `max` are its box,
/// and `scale` that of its entity. The nose, the wheels and the middle of the box go where
/// those of the airplane are, whatever the size of the model.
pub fn fit([min, max]: [Vec3; 2], turn: f32, scale: Vec3) -> Mat4 {
    let turned = Mat4::from_quat(Quat::from_rotation_y(turn)) * Mat4::from_scale(scale);
    let corners = (0..8).map(|i| {
        let pick = |bit: usize, axis: usize| if i & bit == 0 { min[axis] } else { max[axis] };
        turned.transform_point3(Vec3::new(pick(1, 0), pick(2, 1), pick(4, 2)))
    });
    let (low, high) = corners.fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(low, high), corner| (low.min(corner), high.max(corner)),
    );
    let center = Vec3::new(
        0.5 * (low.x + high.x),
        low.y - spec::WHEEL_BOTTOM_Y,
        low.z - spec::NOSE_Z,
    );
    Mat4::from_translation(-center) * turned
}

/// From the space of the body to the world.
pub fn matrix(airplane: &Airplane) -> Mat4 {
    let pose = airplane.pose();
    Mat4::from_rotation_translation(pose.rotation, pose.position)
}

struct Parts {
    body: ModelId,
    propeller: ModelId,
}

static PARTS: LazyLock<Parts> = LazyLock::new(|| Parts {
    body: ModelId::random(),
    propeller: ModelId::random(),
});

/// In the space of the body.
fn body(id: ModelId) -> Model {
    let mut b = Builder::default();
    let lower = spec::LOWER_WING_Y;
    let upper = spec::LOWER_WING_Y + spec::GAP_M;
    b.material("Fuselage", [0.02, 0.05, 0.22], 0.0, 0.35);
    b.block([-0.55, -0.65, -1.25], [0.55, 0.55, 1.6]);
    b.block([-0.35, -0.4, 1.6], [0.35, 0.4, 4.0]);
    b.block(
        [-0.18, -0.2, 4.0],
        [0.18, 0.3, spec::NOSE_Z + spec::LENGTH_M],
    );
    b.material("Wings", [0.75, 0.52, 0.02], 0.0, 0.4);
    let half = 0.5 * spec::SPAN_M;
    b.block([-half, upper, -0.8], [half, upper + 0.12, 0.75]);
    b.block([-half + 0.2, lower, -0.35], [half - 0.2, lower + 0.12, 1.2]);
    b.block([-1.97, -0.15, 4.45], [1.97, -0.07, 6.0]);
    b.block([-0.04, 0.2, 5.0], [0.04, -spec::WHEEL_BOTTOM_Y - 0.8, 6.0]);
    b.material("Struts", [0.05, 0.05, 0.055], 0.6, 0.5);
    b.pair([3.0, lower, 0.1], [3.08, upper, 0.25]);
    b.pair([0.6, 0.5, -0.4], [0.66, upper, -0.3]);
    b.pair(
        [1.05, spec::WHEEL_BOTTOM_Y + 0.4, -0.65],
        [1.11, lower, -0.55],
    );
    b.material("Engine", [0.12, 0.12, 0.13], 0.8, 0.4);
    let nose = Vec3::new(0.0, 0.0, spec::NOSE_Z + 0.15);
    b.cylinder(nose, Axis::Z, 0.6, 0.62);
    b.material("Rubber", [0.012, 0.012, 0.013], 0.0, 0.9);
    for x in [-1.27, 1.03] {
        let hub = Vec3::new(x, spec::WHEEL_BOTTOM_Y + 0.4, -0.6);
        b.cylinder(hub, Axis::X, 0.24, 0.4);
    }
    b.finish(id)
}

/// The shaft is along Z, through the origin.
fn propeller(id: ModelId) -> Model {
    let mut b = Builder::default();
    b.material("Blades", [0.35, 0.35, 0.37], 0.7, 0.35);
    let radius = spec::PROP_RADIUS_M;
    b.block([-0.1, -radius, -0.03], [0.1, radius, 0.03]);
    b.cylinder(Vec3::Z * -0.12, Axis::Z, 0.24, 0.14);
    b.finish(id)
}

/// Makes a model, with this identity.
type Make = fn(ModelId) -> Model;

/// The models of the parts, for the renderer to load, with how to make each.
pub fn models() -> [(ModelId, Make); 2] {
    [(PARTS.body, body), (PARTS.propeller, propeller)]
}

/// The parts of the airplane where they are now.
pub fn instances(airplane: &Airplane) -> [ModelInstance; 2] {
    let shown = |model, world| ModelInstance {
        model,
        world,
        cast_shadows: true,
        pose: None,
        moving: true,
    };
    let body = matrix(airplane);
    // Clockwise seen from the cockpit.
    let turned = Mat4::from_translation(Vec3::Z * (spec::NOSE_Z + 0.05))
        * Mat4::from_rotation_z(-airplane.propeller());
    [
        shown(PARTS.body, body),
        shown(PARTS.propeller, body * turned),
    ]
}
