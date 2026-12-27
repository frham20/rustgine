//! What the bones of the model of the helicopter do, found by their names:
//!
//! - `mast` turns with the rotor, and `main_rotor` also leans with its disc;
//! - `tail_rotor` turns;
//! - `elevator`, the horizontal stabilizer, follows the stick;
//! - `cockpit_camera` is where the eyes of the pilot are.
//!
//! Each turns about its own place, so its bone must be on its shaft or its hinge. The
//! other bones follow the one that they hang from, as the blades do.

use super::{looks, spec, Helicopter};
use crate::models::model::{words, Bone};
use glam::{Mat4, Quat, Vec3};
use std::sync::Arc;

/// A mast shorter than this does not say which way it stands.
const LEAST_MAST_M: f32 = 0.1;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Mast,
    Main,
    Tail,
    Elevator,
}

fn part(name: &str) -> Option<Part> {
    let words = words(name);
    let has = |word: &str| words.iter().any(|w| w == word);
    if has("rotor") {
        Some(if has("tail") { Part::Tail } else { Part::Main })
    } else if has("mast") {
        Some(Part::Mast)
    } else if has("elevator") {
        Some(Part::Elevator)
    } else {
        None
    }
}

/// The place of the first bone that is this part, in the space of the model.
fn place(bones: &[Bone], wanted: Part) -> Option<Vec3> {
    let bone = bones.iter().find(|bone| part(&bone.name) == Some(wanted))?;
    Some(bone.rest.w_axis.truncate())
}

/// The place of the main rotor, if the model has a bone for it.
pub fn hub(bones: &[Bone]) -> Option<Vec3> {
    place(bones, Part::Main)
}

/// Where the eyes of the pilot are in the fuselage, if the model says it.
pub fn eye(bones: &[Bone], fit: Mat4) -> Option<Vec3> {
    let bone = bones
        .iter()
        .find(|bone| words(&bone.name) == ["cockpit", "camera"])?;
    Some(fit.transform_point3(bone.rest.w_axis.truncate()))
}

/// How the mast of the model stands in the fuselage: from its bone to that of the rotor,
/// or without one leaning forward as that of a Huey.
fn shaft(bones: &[Bone], fit: Mat4) -> Quat {
    let along = place(bones, Part::Mast)
        .zip(hub(bones))
        .map(|(mast, hub)| fit.transform_point3(hub) - fit.transform_point3(mast))
        .filter(|along| along.length() > LEAST_MAST_M && along.y > 0.0);
    along.map_or(Quat::from_rotation_x(-spec::MAST_TILT), |along| {
        Quat::from_rotation_arc(Vec3::Y, along.normalize())
    })
}

/// The pose of a model with these bones, which `fit` places in the fuselage: a matrix for
/// the model, then one for each bone. None for a model with nothing to turn.
pub fn pose(bones: &[Bone], fit: Mat4, helicopter: &Helicopter) -> Option<Arc<[Mat4]>> {
    let parts: Vec<Option<Part>> = bones.iter().map(|bone| part(&bone.name)).collect();
    if parts.iter().all(Option::is_none) {
        return None;
    }
    let shaft = shaft(bones, fit);
    let back = fit.inverse();
    let mut pose = vec![Mat4::IDENTITY];
    // The part that moves each bone: its own, or that of a bone above it.
    let mut moved: Vec<Option<Part>> = Vec::with_capacity(bones.len());
    for (bone, &part) in bones.iter().zip(&parts) {
        let parent = bone.parent.map(|parent| parent as usize);
        let above = parent.and_then(|parent| moved[parent]);
        // A part under another only follows it, but the rotor on its mast.
        let own = part
            .filter(|&part| above.is_none() || (above == Some(Part::Mast) && part == Part::Main));
        moved.push(own.or(above));
        let Some(own) = own else {
            pose.push(parent.map_or(Mat4::IDENTITY, |parent| pose[parent + 1]));
            continue;
        };
        // In the space of the fuselage, from the model at rest.
        let turn = match own {
            Part::Mast => shaft * looks::spin(helicopter) * shaft.inverse(),
            Part::Main => {
                shaft * looks::lean(helicopter) * looks::spin(helicopter) * shaft.inverse()
            }
            Part::Tail => Quat::from_rotation_x(helicopter.azimuths().1),
            // Its leading edge comes up with the incidence.
            Part::Elevator => Quat::from_rotation_x(helicopter.elevator()),
        };
        let at = fit.transform_point3(bone.rest.w_axis.truncate());
        let about =
            Mat4::from_translation(at) * Mat4::from_quat(turn) * Mat4::from_translation(-at);
        pose.push(back * about * fit);
    }
    Some(pose.into())
}
