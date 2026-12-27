//! The two views of the airplane. Behind it, the camera looks the way that the airplane
//! goes, level with the horizon, so that the bank and the angle of the nose are seen. In
//! the cockpit, it is the eyes of the pilot, which turn with all of the airplane. The mouse
//! can look around for a while.

use super::Airplane;
use crate::camera::{Camera, LOOK_SENSITIVITY};
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// From the camera to what it looks at, unless another distance is asked for.
pub const DISTANCE_M: f32 = 18.0;
/// The eyes of the pilot in the body, in the rear cockpit, for a model that does not say
/// where they are.
pub const PILOT_EYE: Vec3 = Vec3::new(0.0, 0.95, 1.25);
/// The farthest that the pilot turns their head.
const MAX_HEAD_YAW: f32 = 2.6;
/// What the camera behind looks at is this high above the center of mass.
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
    pub cockpit: bool,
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
            cockpit: false,
            yaw: airplane.yaw(),
            pitch: 0.0,
            around: Vec2::ZERO,
        }
    }

    /// `mouse` is how far the mouse moved, in pixels, while it looks around; without it
    /// the view comes back ahead.
    pub fn update(&mut self, seconds: f32, airplane: &Airplane, mouse: Option<Vec2>) {
        match mouse {
            Some(mouse) => {
                let turned = self.around + Vec2::new(mouse.x, -mouse.y) * LOOK_SENSITIVITY;
                // In the cockpit the view turns from the airplane, behind it from the
                // way that the camera follows.
                let base = if self.cockpit { 0.0 } else { self.pitch };
                self.around.x = if self.cockpit {
                    turned.x.clamp(-MAX_HEAD_YAW, MAX_HEAD_YAW)
                } else {
                    // The short way back is never more than half a turn.
                    (turned.x + PI).rem_euclid(TAU) - PI
                };
                self.around.y = (base + turned.y).clamp(-MAX_LOOK_PITCH, MAX_LOOK_PITCH) - base;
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

    /// Puts `camera` in its place. `eye` is that of the pilot in the body, and `ground`
    /// the height of what is under a place.
    pub fn place(
        &self,
        camera: &mut Camera,
        airplane: &Airplane,
        eye: Vec3,
        ground: impl Fn(Vec2) -> f32,
    ) {
        let pose = airplane.pose();
        if self.cockpit {
            let head = pose.rotation
                * Quat::from_rotation_y(-self.around.x)
                * Quat::from_rotation_x(self.around.y);
            camera.eye = pose.position + pose.rotation * eye;
            camera.look_along(head * Vec3::NEG_Z);
            // The turn about the view that keeps the horizon where the pilot sees it.
            let right = Vec3::new(camera.yaw.cos(), 0.0, camera.yaw.sin());
            let up = right.cross(camera.forward());
            let top = head * Vec3::Y;
            camera.roll = top.dot(right).atan2(top.dot(up));
            return;
        }
        let target = pose.position + Vec3::Y * TARGET_M;
        camera.roll = 0.0;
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
