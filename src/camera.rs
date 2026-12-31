use crate::{
    ecs::{component::Camera as EntityCamera, id::EntityId, world::World},
    terrain::floor::Floor,
};
use glam::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use std::f32::consts::TAU;

/// The turn of a camera, in radians, for each pixel that the mouse moves.
pub const LOOK_SENSITIVITY: f32 = 0.0025;
const PITCH_LIMIT: f32 = 89.0_f32.to_radians();
/// What one notch of the wheel leaves of the distance to a pivot, and the metres that it
/// takes besides, without which the camera would never arrive.
const APPROACH_FACTOR: f32 = 0.85;
const APPROACH_STEP_M: f32 = 0.05;
/// The farthest that the wheel goes from a pivot.
const MAX_ORBIT_M: f32 = 50_000.0;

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
    /// The turn about the view, right side down, which only the cockpit of Play uses.
    pub roll: f32,
    /// The eyes are in a seat, which holds them where they are however low that is:
    /// `keep_above` leaves them.
    pub seated: bool,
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
            roll: 0.0,
            seated: false,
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
        seen.roll = 0.0;
        seen.seated = false;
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

    /// Sees as a head turned by `head`, whose front is -Z and whose top is +Y: it looks
    /// ahead of it, with the roll that keeps the horizon where that head sees it.
    pub fn look_as(&mut self, head: Quat) {
        self.look_along(head * Vec3::NEG_Z);
        let right = Vec3::new(self.yaw.cos(), 0.0, self.yaw.sin());
        let up = right.cross(self.forward());
        let top = head * Vec3::Y;
        self.roll = top.dot(right).atan2(top.dot(up));
    }

    pub fn forward(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        Vec3::new(sin_yaw * cos_pitch, sin_pitch, -cos_yaw * cos_pitch)
    }

    /// Lifts the camera to the lowest place for the eyes, if the ground has
    /// come up to it, either by flying into it or by an edit under it.
    pub fn keep_above(&mut self, floor: &Floor) {
        if self.seated {
            return;
        }
        let lowest = floor.eye_level(Vec2::new(self.eye.x, self.eye.z));
        self.eye.y = self.eye.y.max(lowest);
    }

    pub fn view(&self) -> Mat4 {
        let forward = self.forward();
        let up = match self.roll {
            0.0 => Vec3::Y,
            roll => Quat::from_axis_angle(forward, roll) * Vec3::Y,
        };
        Mat4::look_to_rh(self.eye, forward, up)
    }

    pub fn update(&mut self, movement: Vec2, mouse: Vec2, seconds: f32, boost: bool) {
        self.turn(mouse);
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

    /// Turns the camera about itself, by a movement of the mouse in pixels.
    pub fn turn(&mut self, mouse: Vec2) {
        if mouse != Vec2::ZERO {
            self.yaw = (self.yaw + mouse.x * LOOK_SENSITIVITY).rem_euclid(TAU);
            self.pitch = (self.pitch - mouse.y * LOOK_SENSITIVITY).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        }
    }

    /// Turns around `pivot`, by a movement of the mouse in pixels. The pivot keeps its
    /// distance and its place in the view. The ground holds the camera up.
    pub fn orbit(&mut self, pivot: Vec3, mouse: Vec2, floor: &Floor) {
        let before = *self;
        let distance = self.eye.distance(pivot);
        let seen = self.axes().transpose() * (pivot - self.eye);
        self.turn(mouse);
        self.eye = pivot - self.axes() * seen;
        if !self.climb(pivot, distance, floor) {
            *self = before;
        }
    }

    /// Goes toward `pivot` by notches of the wheel, or away from it if they are negative,
    /// and stops on it. The ground holds the camera up.
    pub fn approach(&mut self, pivot: Vec3, notches: f32, floor: &Floor) {
        let before = *self;
        let away = self.eye - pivot;
        let distance = away.length();
        let wanted = approached(distance, notches).min(MAX_ORBIT_M.max(distance));
        self.eye = pivot + away.normalize_or(-self.forward()) * wanted;
        if !self.climb(pivot, wanted, floor) {
            *self = before;
        }
    }

    /// Brings an eye that is too low up to the lowest place for it, on the sphere of radius
    /// `distance` around `pivot`, and turns the view down as much, so that the pivot stays
    /// in sight. Returns whether the sphere goes that high.
    fn climb(&mut self, pivot: Vec3, distance: f32, floor: &Floor) -> bool {
        // On a slope the ground changes with each climb. What is left is for `keep_above`.
        for _ in 0..8 {
            let lowest = floor.eye_level(Vec2::new(self.eye.x, self.eye.z));
            if self.eye.y >= lowest {
                break;
            }
            let rise = (lowest - pivot.y) / distance;
            // Also when the distance is zero.
            if rise.is_nan() || rise > PITCH_LIMIT.sin() {
                return false;
            }
            let away = self.eye - pivot;
            let flat = Vec2::new(away.x, away.z).normalize_or_zero();
            let climbed = rise.asin();
            self.pitch -= climbed - (away.y / distance).clamp(-1.0, 1.0).asin();
            self.pitch = self.pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT);
            let flat = flat * (climbed.cos() * distance);
            self.eye = Vec3::new(pivot.x + flat.x, lowest, pivot.z + flat.y);
        }
        true
    }

    /// Slides in the plane of the view so that what is in it follows the mouse, which moved
    /// by so many metres, right and down.
    pub fn slide(&mut self, moved: Vec2) {
        let axes = self.axes();
        self.eye += axes.y_axis * moved.y - axes.x_axis * moved.x;
    }

    /// Whether `point` is in a view `aspect` times as wide as it is high. The place of the
    /// camera is.
    pub fn sees(&self, point: Vec3, aspect: f32) -> bool {
        let seen = self.axes().transpose() * (point - self.eye);
        let depth = -seen.z;
        let half_height = 0.5 * self.view_height(depth);
        seen.length() < 1e-3
            || depth > 0.0 && seen.y.abs() < half_height && seen.x.abs() < half_height * aspect
    }

    /// The height of what the view shows at `depth` metres in front of the camera.
    pub fn view_height(&self, depth: f32) -> f32 {
        2.0 * depth * (0.5 * self.lens.fov_deg.to_radians()).tan()
    }

    /// The directions to the right of the view, to its top and toward the eye.
    fn axes(&self) -> Mat3 {
        let forward = self.forward();
        let right = Vec3::new(self.yaw.cos(), 0.0, self.yaw.sin());
        Mat3::from_cols(right, right.cross(forward), -forward)
    }

    /// In metres per second.
    pub fn speed(&self, boost: bool) -> f32 {
        self.speed_kmh / 3.6 * if boost { 2.0 } else { 1.0 }
    }
}

/// What is left of a distance to a pivot after so many notches of the wheel toward it, or
/// away from it if they are negative.
pub fn approached(distance: f32, notches: f32) -> f32 {
    (distance * APPROACH_FACTOR.powf(notches) - APPROACH_STEP_M * notches).max(0.0)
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
    use crate::{ecs::transform::Transform, terrain::map::TerrainMap};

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
    /// Where the camera sees a point: to the right, up, and behind.
    fn seen(camera: &Camera, point: Vec3) -> Vec3 {
        camera.axes().transpose() * (point - camera.eye)
    }

    #[test]
    fn an_orbit_keeps_the_pivot_where_it_is_in_the_view() {
        let map = TerrainMap::default();
        let floor = Floor::new(&map);
        let mut camera = Camera::start(1000.0, 5_000.0);
        let pivot = camera.eye + camera.forward() * 50.0 + Vec3::new(8.0, 3.0, 0.0);
        let before = seen(&camera, pivot);
        for mouse in [Vec2::new(300.0, -120.0), Vec2::new(-900.0, 250.0)] {
            camera.orbit(pivot, mouse, &floor);
            assert!(seen(&camera, pivot).distance(before) < 1e-2);
        }
    }

    #[test]
    fn the_wheel_stops_on_the_pivot_and_comes_back() {
        let map = TerrainMap::default();
        let floor = Floor::new(&map);
        let mut camera = Camera::start(1000.0, 5_000.0);
        let pivot = camera.eye + camera.forward() * 50.0;
        for _ in 0..60 {
            camera.approach(pivot, 1.0, &floor);
        }
        assert_eq!(camera.eye, pivot);
        camera.approach(pivot, -1.0, &floor);
        assert!(seen(&camera, pivot).z < 0.0);
    }

    /// Near the ground the camera slides over it, still looking at the pivot.
    #[test]
    fn the_ground_holds_an_orbit_up_without_losing_the_pivot() {
        let map = TerrainMap::default();
        let floor = Floor::new(&map);
        let pivot = Vec3::new(0.0, floor.ground(Vec2::ZERO) + 0.5, 0.0);
        let mut camera = Camera::start(1000.0, 0.0);
        camera.eye = pivot + Vec3::new(0.0, 6.0, 8.0);
        camera.look_along(pivot - camera.eye);
        let looks_at_pivot = |camera: &Camera| {
            let toward = (pivot - camera.eye).normalize();
            assert!(toward.dot(camera.forward()) > 0.999, "{toward}");
            let lowest = floor.eye_level(Vec2::new(camera.eye.x, camera.eye.z));
            assert!(camera.eye.y > lowest - 0.1);
        };
        camera.orbit(pivot, Vec2::new(200.0, -2_000.0), &floor);
        assert!((camera.eye.distance(pivot) - 10.0).abs() < 1e-2);
        looks_at_pivot(&camera);
        for _ in 0..40 {
            camera.approach(pivot, 1.0, &floor);
            looks_at_pivot(&camera);
        }
        assert!(camera.eye.distance(pivot) < 3.0);
    }
}
