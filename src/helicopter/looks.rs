//! What stands for the helicopter: where the model of its entity goes, and the boxes and
//! tubes of a Huey for an entity that has none. Both are in the fuselage: +X right, +Y
//! up, -Z forward, the origin at the center of mass.

use super::{spec, Helicopter};
use crate::{
    ecs::id::ModelId,
    models::{
        model::{Bone, Model},
        shapes::{Axis, Builder},
    },
    scene::ModelInstance,
};
use glam::{Mat4, Quat, Vec3};
use std::sync::LazyLock;

/// The hub of the main rotor in the fuselage, forward of the center of mass as the mast
/// leans.
pub fn hub() -> Vec3 {
    Quat::from_rotation_x(-spec::MAST_TILT) * (Vec3::Y * spec::HUB_UP_M)
}

/// Where the tail rotor turns, on the left of the fin.
fn tail_hub() -> Vec3 {
    spec::station(479.4, 137.5, -0.38)
}

/// From the space of the fuselage to the world.
pub fn matrix(helicopter: &Helicopter) -> Mat4 {
    let pose = helicopter.fuselage();
    Mat4::from_rotation_translation(pose.rotation, pose.position)
}

/// How the main rotor has turned from the axis of the mast, in the fuselage: its disc
/// leans with the cyclic.
pub fn main_turn(helicopter: &Helicopter) -> Quat {
    let (right, forward) = helicopter.disc();
    Quat::from_rotation_x(-spec::MAST_TILT)
        * Quat::from_rotation_z(-right)
        * Quat::from_rotation_x(-forward)
        // Counterclockwise seen from above.
        * Quat::from_rotation_y(helicopter.azimuths().0)
}

/// From the space of a model to that of the fuselage. The model may face any way in its
/// file: `turn` radians about its up axis bring its nose to -Z. `min` and `max` are its
/// box, and `scale` that of its entity. Its lowest point goes where the skids are, and
/// `mast`, the place of the bone of its main rotor, under the hub; without one the nose
/// and the middle of its box go where those of the helicopter are.
pub fn fit([min, max]: [Vec3; 2], mast: Option<Vec3>, turn: f32, scale: Vec3) -> Mat4 {
    let turned = Mat4::from_quat(Quat::from_rotation_y(turn)) * Mat4::from_scale(scale);
    let corners = (0..8).map(|i| {
        let pick = |bit: usize, axis: usize| if i & bit == 0 { min[axis] } else { max[axis] };
        turned.transform_point3(Vec3::new(pick(1, 0), pick(2, 1), pick(4, 2)))
    });
    let (low, high) = corners.fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(low, high), corner| (low.min(corner), high.max(corner)),
    );
    let mut center = Vec3::new(
        0.5 * (low.x + high.x),
        low.y - spec::SKID_BOTTOM_Y,
        low.z - spec::NOSE_Z,
    );
    if let Some(mast) = mast {
        let mast = turned.transform_point3(mast);
        center.x = mast.x - hub().x;
        center.z = mast.z - hub().z;
    }
    Mat4::from_translation(-center) * turned
}

/// The place of the bone of the main rotor in a model, if it has one.
pub fn mast(bones: &[Bone]) -> Option<Vec3> {
    let bone = bones
        .iter()
        .find(|bone| super::rig::is_main_rotor(&bone.name))?;
    Some(bone.rest.w_axis.truncate())
}

struct Parts {
    body: ModelId,
    rotor: ModelId,
    tail: ModelId,
}

static PARTS: LazyLock<Parts> = LazyLock::new(|| Parts {
    body: ModelId::random(),
    rotor: ModelId::random(),
    tail: ModelId::random(),
});

/// Olive drab, open doors, and a cockpit that can be seen out of.
fn body(id: ModelId) -> Model {
    let mut b = Builder::default();
    b.material("Olive", [0.045, 0.055, 0.02], 0.0, 0.55);
    // The nose, then the floors, the roofs and the back of the cabin.
    b.block([-0.55, -0.95, -3.55], [0.55, -0.4, -3.1]);
    b.block([-1.0, -1.2, -3.1], [1.0, -0.5, -2.6]);
    b.block([-1.2, -1.2, -2.6], [1.2, -0.95, -1.2]);
    b.block([-1.3, -1.2, -1.2], [1.3, -0.95, 1.2]);
    b.block([-1.2, 0.85, -2.5], [1.2, 1.0, -1.2]);
    b.block([-1.3, 0.85, -1.2], [1.3, 1.05, 1.3]);
    b.block([-1.3, -1.2, 1.2], [1.3, 0.85, 1.4]);
    // The frames of the windows and of the doors.
    b.pair([1.14, -0.95, -2.65], [1.2, -0.4, -2.55]);
    b.pair([1.1, -0.4, -2.6], [1.16, 0.9, -2.52]);
    b.block([-0.015, -0.1, -2.65], [0.015, 0.9, -2.62]);
    b.pair([1.22, -0.95, -1.24], [1.3, 0.9, -1.16]);
    // The deck of the transmission and of the engine, the rear of the fuselage and the
    // boom.
    b.block([-0.65, 1.05, -0.9], [0.65, 1.45, 1.9]);
    b.block([-1.0, -0.95, 1.4], [1.0, 1.05, 2.4]);
    b.block([-0.65, -0.6, 2.4], [0.65, 0.85, 3.4]);
    b.block([-0.38, -0.25, 3.4], [0.38, 0.6, 5.2]);
    b.block([-0.3, -0.05, 5.2], [0.3, 0.55, 6.9]);
    b.block([-0.22, 0.12, 6.9], [0.22, 0.52, 8.6]);
    // The fin, swept back, and the stabilizers.
    let fin = Mat4::from_translation(Vec3::new(0.0, 0.3, 8.25)) * Mat4::from_rotation_x(0.45);
    b.block_at(
        fin,
        Vec3::new(-0.07, 0.0, -0.35),
        Vec3::new(0.07, 2.4, 0.35),
    );
    b.pair([0.2, 0.22, 5.9], [1.34, 0.28, 6.4]);
    b.block([-0.03, -0.45, 8.5], [0.03, 0.15, 9.1]);
    // The mast leans forward.
    b.material("Mast", [0.08, 0.08, 0.085], 0.8, 0.35);
    b.block_at(
        Mat4::from_rotation_x(-spec::MAST_TILT),
        Vec3::new(-0.07, 1.3, -0.07),
        Vec3::new(0.07, spec::HUB_UP_M, 0.07),
    );
    b.cylinder(Vec3::new(0.0, 1.25, 1.9), Axis::Z, 0.75, 0.24);
    b.material("Interior", [0.015, 0.015, 0.016], 0.0, 0.8);
    b.block([-0.75, -0.55, -2.72], [0.75, -0.12, -2.55]);
    b.block([-0.14, -0.95, -2.55], [0.14, -0.55, -1.7]);
    b.pair([0.28, -0.95, -1.55], [0.74, -0.5, -1.15]);
    b.pair([0.28, -0.5, -1.25], [0.74, 0.25, -1.15]);
    b.material("Skids", [0.02, 0.02, 0.022], 0.6, 0.5);
    let axis = spec::SKID_BOTTOM_Y + 0.05;
    for side in [-spec::SKID_HALF_TRACK_M, spec::SKID_HALF_TRACK_M] {
        b.cylinder(Vec3::new(side, axis, -1.9), Axis::Z, 3.4, 0.05);
        for back in [-1.1, 0.8] {
            b.block(
                [side - 0.04, axis, back - 0.04],
                [side + 0.04, -1.3, back + 0.04],
            );
        }
    }
    let across = 2.0 * spec::SKID_HALF_TRACK_M;
    for back in [-1.1, 0.8] {
        let from = Vec3::new(-spec::SKID_HALF_TRACK_M, -1.32, back);
        b.cylinder(from, Axis::X, across, 0.055);
    }
    b.finish(id)
}

/// The two blades along X with their coning, the hub at the origin, and the stabilizer
/// bar across them with its weights.
fn rotor(id: ModelId) -> Model {
    let mut b = Builder::default();
    b.material("Blades", [0.02, 0.022, 0.018], 0.0, 0.5);
    let radius = spec::ROTOR_RADIUS_M;
    for side in [0.0, std::f32::consts::PI] {
        let blade = Mat4::from_rotation_y(side) * Mat4::from_rotation_z(spec::CONING);
        b.block_at(
            blade,
            Vec3::new(0.35, -0.025, -0.265),
            Vec3::new(radius - 0.35, 0.025, 0.265),
        );
    }
    b.material("Tips", [0.7, 0.5, 0.02], 0.0, 0.4);
    for side in [0.0, std::f32::consts::PI] {
        let blade = Mat4::from_rotation_y(side) * Mat4::from_rotation_z(spec::CONING);
        b.block_at(
            blade,
            Vec3::new(radius - 0.35, -0.027, -0.267),
            Vec3::new(radius, 0.027, 0.267),
        );
    }
    b.material("Hub", [0.1, 0.1, 0.105], 0.8, 0.35);
    b.block([-0.4, -0.09, -0.14], [0.4, 0.09, 0.14]);
    b.cylinder(Vec3::Y * -0.14, Axis::Y, 0.36, 0.11);
    b.block([-0.025, -0.3, -1.35], [0.025, -0.25, 1.35]);
    for back in [-1.45, 1.23] {
        b.cylinder(Vec3::new(0.0, -0.275, back), Axis::Z, 0.22, 0.07);
    }
    b.finish(id)
}

/// The shaft is along X, through the origin.
fn tail(id: ModelId) -> Model {
    let mut b = Builder::default();
    b.material("Blades", [0.3, 0.3, 0.32], 0.5, 0.4);
    let radius = spec::TAIL_ROTOR_RADIUS_M;
    b.block([-0.015, -radius, -0.105], [0.015, radius, 0.105]);
    b.cylinder(Vec3::X * -0.1, Axis::X, 0.35, 0.09);
    b.finish(id)
}

/// Makes a model, with this identity.
type Make = fn(ModelId) -> Model;

/// The models of the parts, for the renderer to load, with how to make each.
pub fn models() -> [(ModelId, Make); 3] {
    [(PARTS.body, body), (PARTS.rotor, rotor), (PARTS.tail, tail)]
}

/// The parts of the helicopter where they are now.
pub fn instances(helicopter: &Helicopter) -> [ModelInstance; 3] {
    let shown = |model, world| ModelInstance {
        model,
        world,
        cast_shadows: true,
        pose: None,
        moving: true,
    };
    let body = matrix(helicopter);
    let rotor = Mat4::from_rotation_translation(main_turn(helicopter), hub());
    let tail =
        Mat4::from_rotation_translation(Quat::from_rotation_x(helicopter.azimuths().1), tail_hub());
    [
        shown(PARTS.body, body),
        shown(PARTS.rotor, body * rotor),
        shown(PARTS.tail, body * tail),
    ]
}
