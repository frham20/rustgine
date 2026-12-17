//! How the preview looks at a tree: what it draws, the light on it and the
//! camera that turns round it.

use glam::Vec3;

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

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ViewSettings {
    pub mode: ViewMode,
    pub sun_azimuth_deg: f32,
    pub sun_elevation_deg: f32,
    /// Whether the ground is drawn under the tree.
    pub ground: bool,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            mode: ViewMode::Lit,
            sun_azimuth_deg: 140.0,
            sun_elevation_deg: 42.0,
            ground: true,
        }
    }
}

impl ViewSettings {
    /// The direction toward the Sun.
    pub fn sun(&self) -> Vec3 {
        let (azimuth, elevation) = (
            self.sun_azimuth_deg.to_radians(),
            self.sun_elevation_deg.to_radians(),
        );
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

impl OrbitCamera {
    /// A camera that sees a tree of `height` metres whole.
    pub fn framing(height: f32) -> Self {
        Self {
            yaw: 0.6,
            pitch: 0.18,
            distance: height * 0.58 / (FOV_Y * 0.5).tan(),
            target: Vec3::new(0.0, height * 0.48, 0.0),
        }
    }

    pub fn turn(&mut self, yaw: f32, pitch: f32) {
        self.yaw += yaw;
        self.pitch = (self.pitch + pitch).clamp(MIN_PITCH, MAX_PITCH);
    }

    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance * factor).clamp(1.0, 400.0);
    }

    pub fn eye(&self) -> Vec3 {
        self.target
            + self.distance
                * Vec3::new(
                    self.pitch.cos() * self.yaw.sin(),
                    self.pitch.sin(),
                    self.pitch.cos() * self.yaw.cos(),
                )
    }

    /// The directions forward, right and up of the camera.
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let forward = (self.target - self.eye()).normalize();
        let right = forward.cross(Vec3::Y).normalize();
        (forward, right, right.cross(forward))
    }
}
