use crate::{
    ecs::{component::Camera as EntityCamera, id::EntityId, world::World},
    terrain::floor::Floor,
};
use glam::{Mat4, Vec2, Vec3, Vec4};
use std::f32::consts::TAU;

const LOOK_SENSITIVITY: f32 = 0.0025;
const PITCH_LIMIT: f32 = 89.0_f32.to_radians();

pub fn frustum_planes(view_projection: Mat4) -> [Vec4; 6] {
    let rows = view_projection.transpose();
    let (x, y, z, w) = (rows.x_axis, rows.y_axis, rows.z_axis, rows.w_axis);
    // The far plane of an infinite projection is no plane at all: it keeps
    // everything, at any distance.
    let unit = |plane: Vec4| match plane.truncate().length() {
        length if length > 1e-6 => plane / length,
        _ => Vec4::new(0.0, 0.0, 0.0, 1.0),
    };
    [w + x, w - x, w + y, w - y, z, w - z].map(unit)
}

/// How a camera sees: the vertical field of view and the near plane. There is no
/// far plane.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Lens {
    pub fov_deg: f32,
    pub near_m: f32,
}

impl Lens {
    /// The lens of the editor's camera and of the runtime's.
    pub const EDITOR: Self = Self {
        fov_deg: 56.0,
        near_m: 0.12,
    };

    /// Reverse depth with no far plane, so that `D32_FLOAT` keeps its precision
    /// for world-space reconstruction on distant terrain.
    pub fn projection(self, aspect: f32) -> Mat4 {
        Mat4::perspective_infinite_reverse_rh(self.fov_deg.to_radians(), aspect, self.near_m)
    }
}

#[derive(Clone, Copy)]
pub struct Camera {
    pub eye: Vec3,
    pub speed_kmh: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub lens: Lens,
}

impl Camera {
    /// Stands near the southern end of a map of `side` metres whose middle is at
    /// `ground`, looking north across it, over the map and not past its edge.
    pub fn start(side: f32, ground: f32) -> Self {
        Self {
            eye: Vec3::new(0.0, ground + 40.0, 0.35 * side),
            yaw: 0.0,
            pitch: -0.06,
            speed_kmh: 50.0,
            lens: Lens::EDITOR,
        }
    }

    /// This camera as the camera entity `id` sees: at its place in the world,
    /// looking where it looks (yaw and pitch; the roll is dropped), with its field of
    /// view and near plane. The speed is kept. `None` if the entity is not a camera.
    pub fn through(&self, world: &World, id: EntityId) -> Option<Self> {
        let lens = world.get::<EntityCamera>(id)?;
        let mut seen = *self;
        seen.eye = world.world_matrix(id)?.w_axis.truncate();
        seen.look_along(world.world_rotation(id)? * Vec3::NEG_Z);
        seen.lens = Lens {
            fov_deg: lens.fov_deg,
            near_m: lens.near_m,
        };
        Some(seen)
    }

    /// Looks along `direction`, which is not straight up or down in any case that
    /// matters: the turn about the view axis is dropped.
    pub fn look_along(&mut self, direction: Vec3) {
        let direction = direction.normalize_or_zero();
        if direction == Vec3::ZERO {
            return;
        }
        self.pitch = direction.y.asin().clamp(-PITCH_LIMIT, PITCH_LIMIT);
        self.yaw = direction.x.atan2(-direction.z).rem_euclid(TAU);
    }

    /// Looks over a square map of `side` metres around the origin, whose lake
    /// or lowest ground is at `ground`, from above its southern end.
    pub fn frame(&mut self, side: f32, ground: f32) {
        // The clouds start at 1,500 m, so large maps are seen from no higher
        // and no farther than medium ones. Shading ground through the clouds
        // costs several times more than through clear air.
        let span = side.min(6_000.0);
        let target = Vec3::new(0.0, ground, 0.04 * span);
        self.eye = target + Vec3::new(-0.10, 0.23, 0.56) * span;
        self.eye.y = self.eye.y.min(1_380.0);
        let toward = (target - self.eye).normalize();
        self.yaw = toward.x.atan2(-toward.z).rem_euclid(TAU);
        self.pitch = toward.y.asin();
        self.speed_kmh = Self::speed_for(side);
    }

    /// Moves so that a view `aspect` times as wide as it is high shows the whole sphere
    /// around `center`. It keeps looking the same way, unless the ground is in the way.
    pub fn frame_sphere(&mut self, center: Vec3, radius: f32, aspect: f32, floor: &Floor) {
        /// The room left around the sphere.
        const MARGIN: f32 = 1.1;
        let half_height = (0.5 * self.lens.fov_deg.to_radians()).tan();
        let half_angle = (half_height * aspect.min(1.0)).atan();
        let distance = MARGIN * radius / half_angle.sin();
        let mut away = -self.forward();
        // Each lift off the ground changes the distance, which the next turn restores.
        for _ in 0..8 {
            self.eye = center + away * distance;
            let wanted = self.eye.y;
            self.keep_above(floor);
            if self.eye.y == wanted {
                break;
            }
            away = (self.eye - center).normalize_or(away);
            self.look_along(-away);
        }
    }

    /// A comfortable flying speed over a square map of `side` metres.
    pub fn speed_for(side: f32) -> f32 {
        (side * 0.12).clamp(100.0, 2_000.0)
    }

    pub fn forward(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        Vec3::new(sin_yaw * cos_pitch, sin_pitch, -cos_yaw * cos_pitch)
    }

    /// Lifts the camera to the lowest place for the eyes, if the ground has
    /// come up to it, either by flying into it or by an edit under it.
    pub fn keep_above(&mut self, floor: &Floor) {
        let lowest = floor.eye_level(Vec2::new(self.eye.x, self.eye.z));
        self.eye.y = self.eye.y.max(lowest);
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
        let speed = self.speed(boost);
        self.eye += (right * movement.x + self.forward() * movement.y) * (speed * seconds);
    }

    /// Moves straight up, or down when `amount` is negative.
    pub fn rise(&mut self, amount: f32, seconds: f32, boost: bool) {
        self.eye.y += amount * self.speed(boost) * seconds;
    }

    /// In metres per second.
    fn speed(&self, boost: bool) -> f32 {
        self.speed_kmh / 3.6 * if boost { 2.0 } else { 1.0 }
    }
}

/// The direction of the world ray through a point of a perspective view, given
/// in normalized device coordinates.
pub fn view_ray(view_projection: Mat4, ndc: Vec2) -> Vec3 {
    // The first two rows are the camera's right and up axes, scaled by the
    // projection, and the last one is its forward axis.
    let rows = view_projection.transpose();
    let [right, up, forward] = [rows.x_axis, rows.y_axis, rows.w_axis].map(Vec4::truncate);
    (forward + right * (ndc.x / right.length_squared()) + up * (ndc.y / up.length_squared()))
        .normalize()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ecs::transform::Transform;

    /// An entity turned by yaw, pitch and roll looks where the camera with the same
    /// yaw and pitch looks, whatever the roll.
    #[test]
    fn an_entity_looks_where_a_camera_of_the_same_angles_looks() {
        for (yaw, pitch, roll) in [(30.0, 20.0, 0.0), (300.0, -45.0, 25.0), (0.0, 0.0, -90.0)] {
            let mut transform = Transform::IDENTITY;
            transform.set_euler_deg([yaw, pitch, roll]);
            let mut camera = Camera::start(1000.0, 0.0);
            camera.look_along(transform.rotation * Vec3::NEG_Z);
            assert!((camera.yaw.to_degrees() - yaw).abs() < 1e-2, "{yaw}");
            assert!((camera.pitch.to_degrees() - pitch).abs() < 1e-2, "{pitch}");
        }
    }
}
