//! The two views of the vehicle. Behind it, the camera follows: the mouse turns it around,
//! and it comes back behind once the mouse is left alone. In the cockpit, it is the eyes of
//! the driver, which turn with all of the vehicle: the mouse turns their head, and they
//! look ahead again in the same way.

use super::Vehicle;
use crate::camera::{Camera, LOOK_SENSITIVITY};
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// From the camera to what it looks at, unless another distance is asked for.
pub const DISTANCE_M: f32 = 7.0;
/// The eyes of the driver in the body, on the left, for a model that does not say where
/// they are.
pub const DRIVER_EYE: Vec3 = Vec3::new(-0.38, 0.8, 0.18);
/// The farthest that the driver turns their head, and raises or lowers it.
const MAX_HEAD_YAW: f32 = 2.6;
const MAX_HEAD_PITCH: f32 = 1.2;
/// What it looks at is this high above the center of mass.
const TARGET_M: f32 = 0.6;
/// Radians, positive looking up.
const START_PITCH: f32 = -0.22;
const MIN_PITCH: f32 = -1.4;
const MAX_PITCH: f32 = 0.3;
/// The mouse is left alone after this long, and the camera then comes back behind a
/// vehicle that goes at least this fast, at this rate.
const IDLE_SECONDS: f32 = 1.5;
const RETURN_SPEED: f32 = 2.0;
const RETURN_RATE: f32 = 2.5;
/// How fast the camera follows the vehicle up and down, to leave out the shaking.
const HEIGHT_RATE: f32 = 9.0;
/// Closer than this it is there, so that the camera of a vehicle that stands is still.
const HEIGHT_THERE_M: f32 = 0.001;
/// The camera stays this far above the water.
const OVER_WATER_M: f32 = 0.5;

pub struct Chase {
    distance: f32,
    pub cockpit: bool,
    yaw: f32,
    pitch: f32,
    /// How far the driver has turned their head: in yaw and in pitch.
    head: Vec2,
    /// Seconds since the mouse last moved.
    idle: f32,
    height: f32,
}

impl Chase {
    /// `distance` is that from the camera to what it looks at.
    pub fn new(vehicle: &Vehicle, yaw: f32, distance: f32) -> Self {
        Self {
            distance,
            cockpit: false,
            yaw,
            pitch: START_PITCH,
            head: Vec2::ZERO,
            idle: IDLE_SECONDS,
            height: vehicle.position().y,
        }
    }

    /// Goes from a view to the other. The driver looks ahead when it comes to theirs.
    pub fn switch(&mut self) {
        self.cockpit = !self.cockpit;
        self.head = Vec2::ZERO;
    }

    /// `mouse` is its movement in pixels.
    pub fn update(&mut self, seconds: f32, mouse: Vec2, vehicle: &Vehicle) {
        let height = vehicle.position().y;
        self.height += (height - self.height) * ease(HEIGHT_RATE, seconds);
        if (height - self.height).abs() < HEIGHT_THERE_M {
            self.height = height;
        }
        if mouse != Vec2::ZERO {
            self.idle = 0.0;
        } else {
            self.idle += seconds;
        }
        let turned = mouse * LOOK_SENSITIVITY;
        let comes_back = self.idle >= IDLE_SECONDS && vehicle.speed() >= RETURN_SPEED;
        if self.cockpit {
            self.head.x = (self.head.x + turned.x).clamp(-MAX_HEAD_YAW, MAX_HEAD_YAW);
            self.head.y = (self.head.y - turned.y).clamp(-MAX_HEAD_PITCH, MAX_HEAD_PITCH);
            if comes_back {
                self.head -= self.head * ease(RETURN_RATE, seconds);
            }
            // So that the view behind is behind when it comes back to it.
            self.yaw = vehicle.yaw().unwrap_or(self.yaw);
        } else if mouse != Vec2::ZERO {
            self.yaw += turned.x;
            self.pitch = (self.pitch - turned.y).clamp(MIN_PITCH, MAX_PITCH);
        } else if let Some(behind) = vehicle.yaw().filter(|_| comes_back) {
            let turn = (behind - self.yaw + PI).rem_euclid(TAU) - PI;
            self.yaw += turn * ease(RETURN_RATE, seconds);
        }
    }

    /// Puts `camera` in its place. `eye` is that of the driver in the body, and `lowest`
    /// how low the camera behind may go there.
    pub fn place(
        &self,
        camera: &mut Camera,
        vehicle: &Vehicle,
        eye: Vec3,
        water: f32,
        lowest: impl Fn(Vec2) -> f32,
    ) {
        camera.seated = self.cockpit;
        if self.cockpit {
            let pose = vehicle.shown();
            camera.eye = pose.position + pose.rotation * eye;
            camera.look_as(
                pose.rotation
                    * Quat::from_rotation_y(-self.head.x)
                    * Quat::from_rotation_x(self.head.y),
            );
            return;
        }
        camera.roll = 0.0;
        let at = vehicle.position();
        let target = Vec3::new(at.x, self.height + TARGET_M, at.z);
        (camera.yaw, camera.pitch) = (self.yaw.rem_euclid(TAU), self.pitch);
        camera.eye = target - camera.forward() * self.distance;
        let lowest = lowest(Vec2::new(camera.eye.x, camera.eye.z)).max(water + OVER_WATER_M);
        if camera.eye.y < lowest {
            camera.eye.y = lowest;
            camera.look_along(target - camera.eye);
        }
    }
}

/// The part of the way that something goes in `seconds`, at so many times what is left
/// each second.
fn ease(rate: f32, seconds: f32) -> f32 {
    1.0 - (-rate * seconds).exp()
}
