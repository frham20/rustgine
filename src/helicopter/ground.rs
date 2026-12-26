//! The skids on the ground, and what else of the helicopter must not touch it. In the
//! space of the world.

use glam::{Vec2, Vec3};

/// Each place of the skids: a spring and a damper, then a rubber that holds it where it
/// came down until the friction gives way.
const SPRING_N_M: f32 = 120_000.0;
const DAMPER_N_S_M: f32 = 7_700.0;
const GRIP_N_M: f32 = 100_000.0;
const GRIP_DAMPER_N_S_M: f32 = 6_000.0;
/// Steel on earth.
const FRICTION: f32 = 0.5;
/// The half width over which the slope of the ground is read.
const SLOPE_M: f32 = 0.5;

/// What is under a place: the height of the ground or of the water over it, and whether
/// it is water.
#[derive(Clone, Copy)]
pub struct Under {
    pub height: f32,
    pub water: bool,
}

/// The place of a skid and the speed of the helicopter there.
pub struct Point {
    pub at: Vec3,
    pub velocity: Vec3,
}

#[derive(Default)]
pub struct Touch {
    pub force: Vec3,
    /// About the center of mass.
    pub torque: Vec3,
    /// The force that holds the helicopter up.
    pub lifting: f32,
    /// The speed at which a skid that was in the air met the ground, in m/s.
    pub impact: f32,
    /// A skid is in the water.
    pub wet: bool,
}

/// What the skids at `points` take from the ground. `anchors` are the places where each
/// came down, and `center` that of the center of mass.
pub fn skids(
    points: &[Point],
    anchors: &mut [Option<Vec3>],
    center: Vec3,
    under: &impl Fn(Vec2) -> Under,
) -> Touch {
    let mut touch = Touch::default();
    for (point, anchor) in points.iter().zip(anchors) {
        let at = Vec2::new(point.at.x, point.at.z);
        let ground = under(at);
        let depth = ground.height - point.at.y;
        if depth <= 0.0 {
            *anchor = None;
            continue;
        }
        touch.wet |= ground.water;
        let slope =
            |step: Vec2| (under(at + step).height - under(at - step).height) / (2.0 * SLOPE_M);
        let normal =
            Vec3::new(-slope(Vec2::X * SLOPE_M), 1.0, -slope(Vec2::Y * SLOPE_M)).normalize();
        let closing = -point.velocity.dot(normal);
        let pressed = (SPRING_N_M * depth * normal.y + DAMPER_N_S_M * closing).max(0.0);
        let held = *anchor.get_or_insert_with(|| {
            touch.impact = touch.impact.max(closing);
            point.at
        });
        let flat = |v: Vec3| v - normal * v.dot(normal);
        let mut grip = -GRIP_N_M * flat(point.at - held) - GRIP_DAMPER_N_S_M * flat(point.velocity);
        let most = FRICTION * pressed;
        if grip.length() > most {
            grip = grip.normalize_or_zero() * most;
            // It slides: the place where it holds comes along.
            *anchor = Some(point.at + grip / GRIP_N_M);
        }
        let force = normal * pressed + grip;
        touch.force += force;
        touch.torque += (point.at - center).cross(force);
        touch.lifting += force.y;
    }
    touch
}
