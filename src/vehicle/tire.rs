//! A tire on the ground: where they touch, how hard they press, and the grip.

use super::spec;
use glam::{Vec2, Vec3};

/// Places along the wheel where the height of the ground is read.
const PROBES: usize = 9;
/// How far from the middle of the wheel they go, in radii.
const REACH: f32 = 0.95;
/// The distance across the tire over which the slope of the ground is measured.
const ACROSS_M: f32 = 0.2;
/// The distance that the tire rolls while its rubber takes the shape of a new slip.
const RELAXATION_M: f32 = 0.35;
/// The slips that grip the most: the share of the speed that the wheel turns too fast or
/// too slowly, and the tangent of the angle between its heading and its way.
const BEST_SLIP: f32 = 0.12;
const BEST_ANGLE: f32 = 0.14;
/// What is left of the grip when the tire slides, and how far past the best slip the
/// rubber is still followed.
const SLIDING: f32 = 0.8;
const MOST_SLIP: f32 = 4.0;
/// The damping of the rubber at rest, in seconds.
const DAMPING: f32 = 0.01;

/// The rubber where it touches the ground.
#[derive(Default)]
pub struct Tire {
    /// How far it is bent, forward and to the right: a spring that lets go as the tire
    /// rolls, so that it holds a vehicle that stands on a slope.
    bend: Vec2,
}

/// What the ground does to a tire.
pub struct Push {
    /// Where, which is the hub if they do not touch.
    pub at: Vec3,
    pub force: Vec3,
    /// The part of the force that is square to the ground.
    pub load: f32,
}

/// The place of the ground that is the nearest to the hub.
struct Contact {
    at: Vec3,
    normal: Vec3,
    /// How much the tire is squeezed.
    depth: f32,
}

fn touch(hub: Vec3, heading: Vec3, ground: &impl Fn(Vec2) -> f32) -> Option<Contact> {
    // The ground is cut along the wheel, by a vertical plane.
    let flat = Vec2::new(heading.x, heading.z).try_normalize()?;
    let middle = Vec2::new(hub.x, hub.z);
    // Along the cut, then up from the hub.
    let probe = |i: usize| {
        let s = (2.0 * i as f32 / (PROBES - 1) as f32 - 1.0) * REACH * spec::TIRE_RADIUS_M;
        Vec2::new(s, ground(middle + flat * s) - hub.y)
    };
    let mut before = probe(0);
    let mut nearest = Vec2::MAX;
    let mut below = f32::MAX;
    for i in 1..PROBES {
        let next = probe(i);
        let along = next - before;
        let t = (-before.dot(along) / along.length_squared()).clamp(0.0, 1.0);
        let place = before + along * t;
        if place.length_squared() < nearest.length_squared() {
            nearest = place;
        }
        if i == PROBES / 2 {
            below = next.y;
        }
        before = next;
    }
    let mut distance = nearest.length();
    let mut away = -nearest / distance.max(1e-4);
    if below > -0.25 * spec::TIRE_RADIUS_M {
        // The hub is in the ground, or nearly: the way out is up.
        nearest = Vec2::new(0.0, below);
        distance = -below;
        away = Vec2::Y;
    }
    let side = Vec2::new(-flat.y, flat.x);
    let at = middle + flat * nearest.x;
    let half = side * 0.5 * ACROSS_M;
    let lean = away.y * (ground(at + half) - ground(at - half)) / ACROSS_M;
    let normal = Vec3::new(
        flat.x * away.x - side.x * lean,
        away.y,
        flat.y * away.x - side.y * lean,
    );
    let length = normal.length();
    let depth = spec::TIRE_RADIUS_M - distance / length;
    (depth > 0.0).then(|| Contact {
        at: Vec3::new(at.x, hub.y + nearest.y, at.y),
        normal: normal / length,
        depth,
    })
}

/// The share of the grip that a slip gives, 1 being the best slip.
fn curve(slip: f32) -> f32 {
    let rise = 2.0 * slip / (1.0 + slip * slip);
    if slip < 1.0 {
        rise
    } else {
        SLIDING + (1.0 - SLIDING) * rise
    }
}

impl Tire {
    /// The push of the ground on a wheel whose hub goes at `moving`, headed along
    /// `heading` with `axle` on its right, and that turns at `spin`. It pushes sideways by at
    /// most `side_grip` for a unit of load.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        hub: Vec3,
        heading: Vec3,
        axle: Vec3,
        moving: Vec3,
        spin: f32,
        side_grip: f32,
        ground: &impl Fn(Vec2) -> f32,
        seconds: f32,
    ) -> Push {
        let contact = touch(hub, heading, ground);
        // On its side, a wheel does not roll on its tread.
        let frame = contact.and_then(|contact| {
            let forward = axle.cross(contact.normal);
            let forward = -forward.try_normalize()?;
            Some((forward, forward.cross(contact.normal), contact))
        });
        let Some((forward, right, contact)) = frame else {
            self.bend = Vec2::ZERO;
            return Push {
                at: hub,
                force: Vec3::ZERO,
                load: 0.0,
            };
        };
        let squeezing = -moving.dot(contact.normal);
        let load = spec::TIRE_STIFFNESS * contact.depth
            + spec::TIRE_DAMPING * squeezing
            + spec::RIM_STIFFNESS * (contact.depth - spec::TIRE_SQUEEZE_M).max(0.0);
        let load = load.max(0.0);

        let turning = spin * spec::TIRE_RADIUS_M;
        let going = moving.dot(forward);
        let sliding = Vec2::new(turning - going, -moving.dot(right));
        let rolling = turning.abs().max(going.abs());
        let best = Vec2::new(BEST_SLIP, BEST_ANGLE) * RELAXATION_M;
        self.bend = (self.bend + sliding * seconds) / (1.0 + rolling * seconds / RELAXATION_M);
        self.bend = (self.bend / best).clamp_length_max(MOST_SLIP) * best;
        let slip = (self.bend + sliding * (DAMPING / (1.0 + rolling))) / best;
        let size = slip.length();
        let most = Vec2::new(spec::GRIP, side_grip) * load;
        let grip = slip.normalize_or_zero() * curve(size) * most;
        Push {
            at: contact.at,
            force: contact.normal * load + forward * grip.x + right * grip.y,
            load,
        }
    }
}
