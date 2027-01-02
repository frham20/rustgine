//! How the preview looks at a tree: what it draws, the light on it and the
//! camera that turns round it.

use crate::camera::approached;
use glam::{Vec2, Vec3};

/// How the preview draws the tree.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ViewMode {
    #[default]
    Lit,
    /// The lit tree under the edges of its triangles.
    Wireframe,
    /// The trunk and the branches as lines.
    Skeleton,
}

const SUN_AZIMUTH_DEG: f32 = 140.0;
const SUN_ELEVATION_DEG: f32 = 42.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ViewSettings {
    pub mode: ViewMode,
    /// Whether the ground is drawn under the tree.
    pub ground: bool,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            mode: ViewMode::Lit,
            ground: true,
        }
    }
}

impl ViewSettings {
    /// The direction toward the Sun, which the preview does not let move.
    pub fn sun(&self) -> Vec3 {
        let (azimuth, elevation) = (SUN_AZIMUTH_DEG.to_radians(), SUN_ELEVATION_DEG.to_radians());
        Vec3::new(
            elevation.cos() * azimuth.cos(),
            elevation.sin(),
            elevation.cos() * azimuth.sin(),
        )
    }
}

/// A camera that turns round a point.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct OrbitCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: Vec3,
}

/// The vertical field of view of the camera, in radians.
pub const FOV_Y: f32 = 30.0 * std::f32::consts::PI / 180.0;
const MIN_PITCH: f32 = -0.05;
const MAX_PITCH: f32 = 1.45;
const MAX_DISTANCE: f32 = 400.0;
/// The target counts as at least this far when the camera slides.
const MIN_SLIDE_DEPTH: f32 = 1.0;

impl OrbitCamera {
    /// A camera that sees a tree of `height` metres whole. A shrub wider than it is tall
    /// gives its `width`.
    pub fn framing(height: f32, width: f32) -> Self {
        Self {
            yaw: 0.6,
            pitch: 0.18,
            distance: (height * 0.58).max(width * 0.6) / (FOV_Y * 0.5).tan(),
            target: Vec3::new(0.0, height * 0.48, 0.0),
        }
    }

    pub fn turn(&mut self, yaw: f32, pitch: f32) {
        self.yaw += yaw;
        self.pitch = (self.pitch + pitch).clamp(MIN_PITCH, MAX_PITCH);
        self.keep_above_ground();
    }

    /// Goes toward the target by notches of the wheel, or away from it if they are
    /// negative, and stops on it.
    pub fn approach(&mut self, notches: f32) {
        self.distance = approached(self.distance, notches).min(MAX_DISTANCE);
        self.keep_above_ground();
    }

    /// Slides with the target, so that what is around it follows the mouse, which moved by
    /// `moved` heights of the view, right and down.
    pub fn slide(&mut self, moved: Vec2) {
        let (_, right, up) = self.basis();
        let height = 2.0 * self.distance.max(MIN_SLIDE_DEPTH) * (FOV_Y * 0.5).tan();
        self.target += (up * moved.y - right * moved.x) * height;
        self.target.y = self.target.y.max(0.0);
        self.keep_above_ground();
    }

    /// The ground is at zero, and so is the lowest target.
    fn keep_above_ground(&mut self) {
        if self.distance > self.target.y {
            self.pitch = self.pitch.max(-(self.target.y / self.distance).asin());
        }
    }

    pub fn eye(&self) -> Vec3 {
        self.target + self.distance * self.away()
    }

    /// The direction from the target to the eye.
    fn away(&self) -> Vec3 {
        Vec3::new(
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
            self.pitch.cos() * self.yaw.cos(),
        )
    }

    /// The directions forward, right and up of the camera.
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        // Also when the eye is on the target.
        let forward = -self.away();
        let right = forward.cross(Vec3::Y).normalize();
        (forward, right, right.cross(forward))
    }
}
