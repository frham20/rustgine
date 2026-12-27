//! The two views of the helicopter. Behind it, the camera turns with the nose and leans a
//! little with the fuselage. In the cockpit, it is the eyes of the pilot in the right
//! seat, which turn with all of the helicopter. The mouse can look around for a while.

use super::Helicopter;
use crate::camera::{Camera, LOOK_SENSITIVITY};
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// From the camera to what it looks at, unless another distance is asked for.
pub const DISTANCE_M: f32 = 18.0;
/// The eyes of the pilot in the fuselage, in the right seat, for a model that does not say
/// where they are.
pub const PILOT_EYE: Vec3 = Vec3::new(0.5, 0.35, -1.85);
/// What the camera behind looks at is this high above the center of mass.
const TARGET_M: f32 = 1.3;
/// How much it looks down, in radians, and how much of the pitch of the fuselage it
/// takes.
const TILT: f32 = 0.16;
const LEAN: f32 = 0.35;
const MAX_LOOK_PITCH: f32 = 1.4;
/// The farthest that the pilot turns their head.
const MAX_HEAD_YAW: f32 = 2.6;
/// How fast it turns after the helicopter, and comes back once the mouse lets go.
const TURN_RATE: f32 = 4.0;
const RETURN_RATE: f32 = 6.0;
/// The camera stays this far above what is under it.
const CLEARANCE_M: f32 = 1.5;

pub struct Chase {
    distance: f32,
    pub cockpit: bool,
    yaw: f32,
    pitch: f32,
    /// How far the mouse has turned it: in yaw and in pitch.
    around: Vec2,
}

impl Chase {
    pub fn new(helicopter: &Helicopter, distance: f32) -> Self {
        Self {
            distance,
            cockpit: false,
            yaw: helicopter.yaw(),
            pitch: 0.0,
            around: Vec2::ZERO,
        }
    }

    /// `mouse` is how far the mouse moved, in pixels, while it looks around; without it
    /// the view comes back ahead.
    pub fn update(&mut self, seconds: f32, helicopter: &Helicopter, mouse: Option<Vec2>) {
        match mouse {
            Some(mouse) => {
                let turned = self.around + Vec2::new(mouse.x, -mouse.y) * LOOK_SENSITIVITY;
                self.around.x = if self.cockpit {
                    turned.x.clamp(-MAX_HEAD_YAW, MAX_HEAD_YAW)
                } else {
                    (turned.x + PI).rem_euclid(TAU) - PI
                };
                self.around.y = turned.y.clamp(-MAX_LOOK_PITCH, MAX_LOOK_PITCH);
            }
            None => self.around *= (-RETURN_RATE * seconds).exp(),
        }
        let ease = 1.0 - (-TURN_RATE * seconds).exp();
        let turn = (helicopter.yaw() - self.yaw + PI).rem_euclid(TAU) - PI;
        self.yaw = (self.yaw + turn * ease).rem_euclid(TAU);
        let nose = helicopter.fuselage().rotation * Vec3::NEG_Z;
        let pitch = LEAN * nose.y.clamp(-1.0, 1.0).asin();
        self.pitch += (pitch - self.pitch) * ease;
    }

    /// Puts `camera` in its place. `eye` is that of the pilot in the fuselage, and `ground`
    /// the height of what is under a place.
    pub fn place(
        &self,
        camera: &mut Camera,
        helicopter: &Helicopter,
        eye: Vec3,
        ground: impl Fn(Vec2) -> f32,
    ) {
        let fuselage = helicopter.fuselage();
        if self.cockpit {
            let head = fuselage.rotation
                * Quat::from_rotation_y(-self.around.x)
                * Quat::from_rotation_x(self.around.y);
            camera.eye = fuselage.position + fuselage.rotation * eye;
            camera.look_along(head * Vec3::NEG_Z);
            // The turn about the view that keeps the horizon where the cabin sees it.
            let right = Vec3::new(camera.yaw.cos(), 0.0, camera.yaw.sin());
            let up = right.cross(camera.forward());
            let top = head * Vec3::Y;
            camera.roll = top.dot(right).atan2(top.dot(up));
            return;
        }
        let target = fuselage.position + Vec3::Y * TARGET_M;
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
