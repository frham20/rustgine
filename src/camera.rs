use glam::{Mat4, Vec2, Vec3, Vec4};
use std::f32::consts::TAU;

const LOOK_SENSITIVITY: f32 = 0.0025;
const PITCH_LIMIT: f32 = 89.0_f32.to_radians();

pub fn frustum_planes(view_projection: Mat4) -> [Vec4; 6] {
    let rows = view_projection.transpose();
    let (x, y, z, w) = (rows.x_axis, rows.y_axis, rows.z_axis, rows.w_axis);
    [w + x, w - x, w + y, w - y, z, w - z].map(|plane| plane / plane.truncate().length())
}

pub struct Camera {
    pub eye: Vec3,
    pub speed_kmh: f32,
    pub draw_distance: f32,
    yaw: f32,
    pitch: f32,
}

impl Camera {
    pub fn alpine_overlook() -> Self {
        let p = crate::terrain::alpine::OVERLOOK;
        Self {
            eye: Vec3::new(p.x, crate::terrain::alpine::height(p) + 3.5, p.y),
            yaw: -0.39,
            pitch: -0.14,
            speed_kmh: 50.0,
            draw_distance: 18_000.0,
        }
    }

    fn forward(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        Vec3::new(sin_yaw * cos_pitch, sin_pitch, -cos_yaw * cos_pitch)
    }

    pub fn view(&self) -> Mat4 {
        Mat4::look_to_rh(self.eye, self.forward(), Vec3::Y)
    }

    pub fn update(&mut self, movement: Vec2, mouse: Vec2, seconds: f32, boost: bool) {
        if mouse != Vec2::ZERO {
            self.yaw = (self.yaw + mouse.x * LOOK_SENSITIVITY).rem_euclid(TAU);
            self.pitch = (self.pitch - mouse.y * LOOK_SENSITIVITY).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        }
        let movement = movement.clamp_length_max(1.0);
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let right = Vec3::new(cos_yaw, 0.0, sin_yaw);
        let speed = self.speed_kmh / 3.6 * if boost { 2.0 } else { 1.0 };
        self.eye += (right * movement.x + self.forward() * movement.y) * (speed * seconds);
    }
}
