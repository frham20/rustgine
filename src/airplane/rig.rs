//! Moves the parts of the model of the airplane that have bones, found by their names:
//! `propeller` (or `prop`), `aileron`, `elevator`, `rudder` and `tail wheel`. Each turns
//! about its own place: the model must have its bones on the shaft and on the hinges.
//! The others follow the bone that they hang from. `cockpit camera` does not move: it is
//! where the eyes of the pilot are.

use super::{spec, Airplane};
use crate::models::model::{words, Bone};
use glam::{Mat4, Quat, Vec3};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Propeller,
    Aileron,
    Elevator,
    Rudder,
    /// It steers with the rudder.
    TailWheel,
}

fn part(name: &str) -> Option<Part> {
    let words = words(name);
    let has = |word: &str| words.iter().any(|w| w == word);
    if has("propeller") || has("prop") {
        Some(Part::Propeller)
    } else if has("aileron") {
        Some(Part::Aileron)
    } else if has("elevator") {
        Some(Part::Elevator)
    } else if has("rudder") {
        Some(Part::Rudder)
    } else if has("tailwheel") || has("tail") && has("wheel") {
        Some(Part::TailWheel)
    } else {
        None
    }
}

/// Where the eyes of the pilot are in the body, if the model says it.
pub fn eye(bones: &[Bone], fit: Mat4) -> Option<Vec3> {
    let bone = bones
        .iter()
        .find(|bone| words(&bone.name) == ["cockpit", "camera"])?;
    Some(fit.transform_point3(bone.rest.w_axis.truncate()))
}

/// How a part at `at` is turned, in the space of the body. An aileron is that of the side
/// where it is, whatever its name says.
fn turn(part: Part, at: Vec3, airplane: &Airplane) -> Quat {
    let surfaces = airplane.surfaces();
    match part {
        // Clockwise seen from the cockpit.
        Part::Propeller => Quat::from_rotation_z(-airplane.propeller()),
        // The stick to the right raises the right one and lowers the left one.
        Part::Aileron => Quat::from_rotation_x(-at.x.signum() * surfaces.roll * spec::AILERON.0),
        Part::Elevator => Quat::from_rotation_x(-surfaces.pitch * spec::ELEVATOR.0),
        Part::Rudder | Part::TailWheel => Quat::from_rotation_y(surfaces.yaw * spec::RUDDER.0),
    }
}

/// The pose of a model with these bones, which `fit` places in the space of the body: a
/// matrix for the model, then one for each bone. None for a model with no part to move.
pub fn pose(bones: &[Bone], fit: Mat4, airplane: &Airplane) -> Option<Arc<[Mat4]>> {
    let parts: Vec<Option<Part>> = bones.iter().map(|bone| part(&bone.name)).collect();
    if parts.iter().all(Option::is_none) {
        return None;
    }
    let back = fit.inverse();
    let mut pose = vec![Mat4::IDENTITY];
    // Whether a bone, or one above it, has made its turn.
    let mut turned: Vec<bool> = Vec::with_capacity(bones.len());
    for (bone, &part) in bones.iter().zip(&parts) {
        let parent = bone.parent.map(|parent| parent as usize);
        let carried = parent.map_or(Mat4::IDENTITY, |parent| pose[parent + 1]);
        let done = parent.is_some_and(|parent| turned[parent]);
        turned.push(done || part.is_some());
        let own = part.filter(|_| !done).map_or(Mat4::IDENTITY, |part| {
            let at = fit.transform_point3(bone.rest.w_axis.truncate());
            let about = Mat4::from_translation(at)
                * Mat4::from_quat(turn(part, at, airplane))
                * Mat4::from_translation(-at);
            back * about * fit
        });
        pose.push(carried * own);
    }
    Some(pose.into())
}
