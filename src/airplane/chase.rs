//! The camera behind the airplane: it looks the way that the airplane goes, level with
//! the horizon, so that the bank and the angle of the nose are seen. The mouse can turn
//! it around the airplane for a while.

use super::Airplane;
use crate::camera::{Camera, LOOK_SENSITIVITY};
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// From the camera to what it looks at, unless another distance is asked for.
pub const DISTANCE_M: f32 = 18.0;
/// What it looks at is this high above the center of mass.
const TARGET_M: f32 = 1.5;
/// How much the camera looks down on the way of the airplane, in radians.
const TILT: f32 = 0.1;
/// The camera that follows looks no farther up or down than this, and the one that is
/// turned around the airplane than that.
const MAX_PITCH: f32 = 1.2;
const MAX_LOOK_PITCH: f32 = 1.4;
/// How fast it turns after the airplane, a part of what is left per second.
const TURN_RATE: f32 = 3.0;
/// How fast it comes back behind once the mouse lets go of it.
const RETURN_RATE: f32 = 6.0;
/// The camera stays this far above what the airplane would hit.
const CLEARANCE_M: f32 = 1.5;

pub struct Chase {
    distance: f32,
    yaw: f32,
    pitch: f32,
    /// How far the mouse has turned it from where it follows: in yaw and in pitch.
    around: Vec2,
}

impl Chase {
    /// Behind an airplane that flies level. `distance` is that from the camera to what it
    /// looks at.
    pub fn new(airplane: &Airplane, distance: f32) -> Self {
        Self {
            distance,
            yaw: airplane.yaw(),
            pitch: 0.0,
            around: Vec2::ZERO,
        }
    }

    /// `mouse` is how far the mouse moved, in pixels, while it turns the camera around
    /// the airplane; without it the camera comes back behind.
    pub fn update(&mut self, seconds: f32, airplane: &Airplane, mouse: Option<Vec2>) {
        match mouse {
            Some(mouse) => {
                let turned = self.around + Vec2::new(mouse.x, -mouse.y) * LOOK_SENSITIVITY;
                // The short way back is never more than half a turn.
                self.around.x = (turned.x + PI).rem_euclid(TAU) - PI;
                self.around.y =
                    (self.pitch + turned.y).clamp(-MAX_LOOK_PITCH, MAX_LOOK_PITCH) - self.pitch;
            }
            None => self.around *= (-RETURN_RATE * seconds).exp(),
        }
        let way = airplane.velocity().normalize_or_zero();
        let ease = 1.0 - (-TURN_RATE * seconds).exp();
        // Near the vertical the way has no yaw to speak of: the camera keeps its own.
        if Vec2::new(way.x, way.z).length() > 0.25 {
            let turn = (way.x.atan2(-way.z) - self.yaw + PI).rem_euclid(TAU) - PI;
            self.yaw = (self.yaw + turn * ease).rem_euclid(TAU);
        }
        let pitch = way.y.clamp(-1.0, 1.0).asin().clamp(-MAX_PITCH, MAX_PITCH);
        self.pitch += (pitch - self.pitch) * ease;
    }

    /// Puts `camera` in its place. `ground` is the height of what is under it.
    pub fn place(&self, camera: &mut Camera, airplane: &Airplane, ground: impl Fn(Vec2) -> f32) {
        let target = airplane.pose().position + Vec3::Y * TARGET_M;
        camera.yaw = (self.yaw + self.around.x).rem_euclid(TAU);
        camera.pitch = (self.pitch - TILT + self.around.y).clamp(-MAX_LOOK_PITCH, MAX_LOOK_PITCH);
        camera.eye = target - camera.forward() * self.distance;
        let lowest = ground(Vec2::new(camera.eye.x, camera.eye.z)) + CLEARANCE_M;
        if camera.eye.y < lowest {
            camera.eye.y = lowest;
            camera.look_along(target - camera.eye);
        }
    }
}
