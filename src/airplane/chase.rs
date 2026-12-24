//! The camera behind the airplane: it looks the way that the airplane goes, level with
//! the horizon, so that the bank and the angle of the nose are seen.

use super::Airplane;
use crate::camera::Camera;
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// From the camera to what it looks at, unless another distance is asked for.
pub const DISTANCE_M: f32 = 18.0;
/// What it looks at is this high above the center of mass.
const TARGET_M: f32 = 1.5;
/// How much the camera looks down on the way of the airplane, in radians.
const TILT: f32 = 0.1;
/// The camera looks no farther up or down than this.
const MAX_PITCH: f32 = 1.2;
/// How fast it turns after the airplane, a part of what is left per second.
const TURN_RATE: f32 = 3.0;
/// The camera stays this far above what the airplane would hit.
const CLEARANCE_M: f32 = 1.5;

pub struct Chase {
    distance: f32,
    yaw: f32,
    pitch: f32,
}

impl Chase {
    /// Behind an airplane that flies level. `distance` is that from the camera to what it
    /// looks at.
    pub fn new(airplane: &Airplane, distance: f32) -> Self {
        Self {
            distance,
            yaw: airplane.yaw(),
            pitch: 0.0,
        }
    }

    pub fn update(&mut self, seconds: f32, airplane: &Airplane) {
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
        (camera.yaw, camera.pitch) = (self.yaw, self.pitch - TILT);
        camera.eye = target - camera.forward() * self.distance;
        let lowest = ground(Vec2::new(camera.eye.x, camera.eye.z)) + CLEARANCE_M;
        if camera.eye.y < lowest {
            camera.eye.y = lowest;
            camera.look_along(target - camera.eye);
        }
    }
}
