//! The camera that follows a vehicle: the mouse turns it around, and it comes back behind
//! once the mouse is left alone.

use super::Vehicle;
use crate::camera::{Camera, LOOK_SENSITIVITY};
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// From the camera to what it looks at, unless another distance is asked for.
pub const DISTANCE_M: f32 = 7.0;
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
    yaw: f32,
    pitch: f32,
    /// Seconds since the mouse last moved.
    idle: f32,
    height: f32,
}

impl Chase {
    /// `distance` is that from the camera to what it looks at.
    pub fn new(vehicle: &Vehicle, yaw: f32, distance: f32) -> Self {
        Self {
            distance,
            yaw,
            pitch: START_PITCH,
            idle: IDLE_SECONDS,
            height: vehicle.position().y,
        }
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
            self.yaw += mouse.x * LOOK_SENSITIVITY;
            self.pitch = (self.pitch - mouse.y * LOOK_SENSITIVITY).clamp(MIN_PITCH, MAX_PITCH);
            return;
        }
        self.idle += seconds;
        if self.idle < IDLE_SECONDS || vehicle.speed() < RETURN_SPEED {
            return;
        }
        if let Some(behind) = vehicle.yaw() {
            let turn = (behind - self.yaw + PI).rem_euclid(TAU) - PI;
            self.yaw += turn * ease(RETURN_RATE, seconds);
        }
    }

    /// Puts `camera` in its place. `lowest` is how low the eyes may go there.
    pub fn place(
        &self,
        camera: &mut Camera,
        vehicle: &Vehicle,
        water: f32,
        lowest: impl Fn(Vec2) -> f32,
    ) {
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
