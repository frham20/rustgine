//! Turns the rotors of the model of the helicopter that have bones, found by their names:
//! `main rotor` (or any `rotor` that is not the tail's) and `tail rotor`. Each turns about
//! its own place, so its bone must be on its shaft. The other bones follow the one that
//! they hang from, as a stabilizer bar under the main rotor does.

use super::{looks, spec, Helicopter};
use crate::models::model::{words, Bone};
use glam::{Mat4, Quat};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Main,
    Tail,
}

fn part(name: &str) -> Option<Part> {
    let words = words(name);
    let has = |word: &str| words.iter().any(|w| w == word);
    match (has("rotor"), has("tail")) {
        (true, false) => Some(Part::Main),
        (true, true) => Some(Part::Tail),
        _ => None,
    }
}

pub fn is_main_rotor(name: &str) -> bool {
    part(name) == Some(Part::Main)
}

/// How a part is turned, in the space of the fuselage.
fn turn(part: Part, helicopter: &Helicopter) -> Quat {
    match part {
        // The model rests with its rotor on the mast, which leans in the fuselage.
        Part::Main => looks::main_turn(helicopter) * Quat::from_rotation_x(spec::MAST_TILT),
        Part::Tail => Quat::from_rotation_x(helicopter.azimuths().1),
    }
}

/// The pose of a model with these bones, which `fit` places in the fuselage: a matrix for
/// the model, then one for each bone. None for a model with no rotor to turn.
pub fn pose(bones: &[Bone], fit: Mat4, helicopter: &Helicopter) -> Option<Arc<[Mat4]>> {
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
                * Mat4::from_quat(turn(part, helicopter))
                * Mat4::from_translation(-at);
            back * about * fit
        });
        pose.push(carried * own);
    }
    Some(pose.into())
}
