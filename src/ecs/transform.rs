//! Where an entity is: a position in metres, a rotation and a scale for each
//! axis, in the engine's axes (Y up, forward is -Z).

use glam::{EulerRot, Mat4, Quat, Vec3};

/// The smallest scale of an axis, which keeps the matrix invertible.
pub const MIN_SCALE: f32 = 0.001;
pub const MAX_SCALE: f32 = 10_000.0;
/// The farthest that an entity may be from the origin, in metres.
pub const MAX_POSITION_M: f32 = 1.0e6;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Transform {
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Self = Self {
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    pub fn at(position: Vec3) -> Self {
        Self {
            position,
            ..Self::IDENTITY
        }
    }

    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.position)
    }

    /// The transform that a matrix of this kind makes. A matrix that mirrors or
    /// shears is brought to the nearest transform that does not.
    pub fn from_matrix(matrix: Mat4) -> Self {
        let (scale, rotation, position) = matrix.to_scale_rotation_translation();
        Self {
            position,
            rotation,
            scale,
        }
        .sanitized()
    }

    /// The same transform with every number finite and in range.
    pub fn sanitized(self) -> Self {
        let finite = |vector: Vec3, fallback: Vec3| {
            if vector.is_finite() {
                vector
            } else {
                fallback
            }
        };
        let rotation = if self.rotation.is_finite() && self.rotation.length_squared() > 1e-12 {
            self.rotation.normalize()
        } else {
            Quat::IDENTITY
        };
        Self {
            position: finite(self.position, Vec3::ZERO)
                .clamp(Vec3::splat(-MAX_POSITION_M), Vec3::splat(MAX_POSITION_M)),
            rotation,
            scale: finite(self.scale, Vec3::ONE)
                .clamp(Vec3::splat(MIN_SCALE), Vec3::splat(MAX_SCALE)),
        }
    }

    /// The rotation as yaw, pitch and roll in degrees, with the signs of
    /// `Camera`: yaw 0 faces -Z and turns toward +X, a positive pitch looks up,
    /// a positive roll leans to the right. Yaw is 0 to 360, pitch -90 to 90.
    pub fn euler_deg(&self) -> [f32; 3] {
        let (about_y, about_x, about_z) = self.rotation.to_euler(EulerRot::YXZ);
        // Rounded to ten-thousandths of a degree, which also turns -0 into 0.
        let tidy = |degrees: f32| (degrees * 1.0e4).round() / 1.0e4 + 0.0;
        let yaw = tidy((-about_y).to_degrees().rem_euclid(360.0));
        [
            if yaw >= 360.0 { 0.0 } else { yaw },
            tidy(about_x.to_degrees()),
            tidy((-about_z).to_degrees()),
        ]
    }

    pub fn set_euler_deg(&mut self, [yaw, pitch, roll]: [f32; 3]) {
        self.rotation = Quat::from_euler(
            EulerRot::YXZ,
            -yaw.to_radians(),
            pitch.to_radians(),
            -roll.to_radians(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The angles follow the camera: yaw 90 faces +X, pitch 90 looks up.
    #[test]
    fn the_angles_are_those_of_the_camera() {
        let mut transform = Transform::IDENTITY;
        transform.set_euler_deg([90.0, 0.0, 0.0]);
        assert!((transform.rotation * Vec3::NEG_Z).abs_diff_eq(Vec3::X, 1e-5));
        transform.set_euler_deg([0.0, 45.0, 0.0]);
        assert!((transform.rotation * Vec3::NEG_Z).y > 0.7);
        transform.set_euler_deg([30.0, -20.0, 10.0]);
        let [yaw, pitch, roll] = transform.euler_deg();
        assert!(
            (yaw - 30.0).abs() < 1e-3 && (pitch + 20.0).abs() < 1e-3 && (roll - 10.0).abs() < 1e-3
        );
    }
}
