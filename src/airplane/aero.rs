//! The forces of the air and of the engine. Each surface (the parts of the wings, the
//! halves of the tail, the fin) meets the air that its own place meets, so the damping of
//! the turns, the adverse yaw, the stall of one wing and the spin come by themselves.

use super::spec;
use glam::Vec3;

/// Where the controls are: each from -1 to 1, the throttle from 0 to 1. `pitch` is
/// positive with the stick back (nose up), `roll` with the stick to the right and `yaw`
/// with the right pedal.
#[derive(Clone, Copy, Default, Debug)]
pub struct Surfaces {
    pub roll: f32,
    pub pitch: f32,
    pub yaw: f32,
}

/// The air around the airplane, as seen from the body.
pub struct Flow {
    /// The velocity of the center of mass and the rates of turn, in the space of the body.
    pub velocity: Vec3,
    pub rates: Vec3,
    /// In kg/m³.
    pub density: f32,
}

#[derive(Default)]
pub struct Load {
    pub force: Vec3,
    pub torque: Vec3,
    /// The part of the wing that has stalled, from 0 to 1.
    pub stalled: f32,
}

impl Load {
    fn add(&mut self, force: Vec3, at: Vec3) {
        self.force += force;
        self.torque += at.cross(force);
    }
}

/// A flat surface that lifts.
struct Surface {
    at: Vec3,
    /// The side that positive lift pushes to.
    normal: Vec3,
    area: f32,
    slope: f32,
    /// The angle of its chord to the body, less that of no lift.
    setting: f32,
    drag: f32,
    induced: f32,
    /// What a control adds to the angle of attack.
    control: f32,
}

/// The lift coefficient and the drag coefficient at an angle of attack, and how much of
/// the surface has stalled.
fn polar(surface: &Surface, angle: f32, max_lift: f32) -> (f32, f32, f32) {
    let stall = max_lift / surface.slope;
    let stalled = ((angle.abs() - stall) / 0.1).clamp(0.0, 1.0);
    let stalled = stalled * stalled * (3.0 - 2.0 * stalled);
    let attached = (surface.slope * angle).clamp(-max_lift, max_lift);
    let plate = 1.1 * (2.0 * angle).sin();
    let lift = attached + (plate - attached) * stalled;
    let broken = 1.4 * angle.sin().powi(2);
    let drag =
        surface.drag + surface.induced * attached * attached * (1.0 - stalled) + broken * stalled;
    (lift, drag, stalled)
}

/// Adds the force of a surface that meets air at `moving`, the velocity of its place
/// through the air. `downwash` turns the air. Returns the lift coefficient, the dynamic
/// pressure and how much has stalled.
fn meet(
    load: &mut Load,
    surface: &Surface,
    moving: Vec3,
    downwash: f32,
    density: f32,
) -> (f32, f32, f32) {
    let ahead = moving.dot(Vec3::NEG_Z);
    let across = moving.dot(surface.normal);
    let speed = ahead.hypot(across);
    if speed < 0.1 {
        return (0.0, 0.0, 0.0);
    }
    let angle = (-across).atan2(ahead) + surface.setting + surface.control - downwash;
    let (lift, drag, stalled) = polar(surface, angle, spec::WING_MAX_LIFT);
    let pressure = 0.5 * density * speed * speed;
    let lifting = (surface.normal * ahead - Vec3::NEG_Z * across) / speed;
    let dragging = -(Vec3::NEG_Z * ahead + surface.normal * across) / speed;
    let force = (lifting * lift + dragging * drag) * (pressure * surface.area);
    load.add(force, surface.at);
    (lift, pressure, stalled)
}

/// Adds the two wings, each half in two parts, the outer ones with the ailerons. Returns
/// their mean lift coefficient.
fn wings(load: &mut Load, flow: &Flow, controls: Surfaces) -> f32 {
    let half = 0.5 * spec::SPAN_M;
    let (throw, effect) = spec::AILERON;
    let area = spec::WING_AREA_M2 / 8.0;
    let mut mean = 0.0;
    for (y, z) in [
        (spec::LOWER_WING_Y, spec::WING_Z + 0.5 * spec::STAGGER_M),
        (
            spec::LOWER_WING_Y + spec::GAP_M,
            spec::WING_Z - 0.5 * spec::STAGGER_M,
        ),
    ] {
        for side in [-1.0, 1.0] {
            for (out, aileron) in [(0.25, 0.0), (0.75, 1.0)] {
                let at = Vec3::new(side * out * half, y + out * half * spec::DIHEDRAL.sin(), z);
                let surface = Surface {
                    at,
                    normal: Vec3::new(-side * spec::DIHEDRAL.sin(), spec::DIHEDRAL.cos(), 0.0),
                    area,
                    slope: spec::WING_SLOPE,
                    setting: spec::INCIDENCE - spec::ZERO_LIFT,
                    drag: spec::WING_DRAG,
                    induced: spec::INDUCED_DRAG,
                    control: -side * aileron * controls.roll * throw * effect,
                };
                let moving = flow.velocity + flow.rates.cross(at);
                let (lift, pressure, stalled) = meet(load, &surface, moving, 0.0, flow.density);
                load.torque.x += pressure * area * spec::CHORD_M * spec::WING_MOMENT;
                mean += lift / 8.0;
                load.stalled += stalled / 8.0;
            }
        }
    }
    mean
}

/// The tail and the fin, in the air that the wing turned down and the propeller pushes
/// back at `wash` m/s.
fn tail(load: &mut Load, flow: &Flow, controls: Surfaces, wing_lift: f32, wash: f32) {
    let downwash = spec::DOWNWASH * wing_lift;
    let pushed = Vec3::NEG_Z * wash;
    let (throw, effect) = spec::ELEVATOR;
    for side in [-1.0, 1.0] {
        let at = spec::TAIL_AT + Vec3::X * (0.9 * side);
        let surface = Surface {
            at,
            normal: Vec3::Y,
            area: 0.5 * spec::TAIL_AREA_M2,
            slope: spec::TAIL_SLOPE,
            setting: 0.0,
            drag: 0.01,
            induced: 0.1,
            // The stick back raises the elevator, which pushes the tail down.
            control: -controls.pitch * throw * effect,
        };
        let moving = flow.velocity + flow.rates.cross(at) + pushed;
        meet(load, &surface, moving, downwash, flow.density);
    }
    let (throw, effect) = spec::RUDDER;
    let fin = Surface {
        at: spec::FIN_AT,
        normal: Vec3::X,
        area: spec::FIN_AREA_M2,
        slope: spec::FIN_SLOPE,
        setting: 0.0,
        drag: 0.01,
        induced: 0.15,
        // The right pedal pushes the tail to the left.
        control: -controls.yaw * throw * effect,
    };
    let moving = flow.velocity + flow.rates.cross(spec::FIN_AT) + pushed;
    meet(load, &fin, moving, 0.0, flow.density);
}

/// What flows along and across the fuselage.
fn fuselage(load: &mut Load, flow: &Flow) {
    let half = 0.5 * flow.density;
    load.force -= flow.velocity * (half * spec::PARASITE_M2 * flow.velocity.length());
    let moving = flow.velocity + flow.rates.cross(spec::FUSELAGE_AT);
    let side = -half * spec::SIDE_AREA_M2 * moving.x * moving.x.abs();
    let belly = -half * spec::BELLY_AREA_M2 * moving.y * moving.y.abs();
    load.add(Vec3::new(side, belly, 0.0), spec::FUSELAGE_AT);
}

/// What the engine does.
pub struct Engine {
    pub thrust: f32,
    /// The speed that the air gains through the disc of the propeller.
    pub induced: f32,
    /// The torque on the shaft, in N·m.
    pub torque: f32,
    pub rpm: f32,
}

/// The engine at `throttle` (0 to 1) and `power`, a factor of its own, at `speed` m/s
/// ahead.
pub fn engine(throttle: f32, power: f32, speed: f32, density: f32) -> Engine {
    let rpm = spec::IDLE_RPM + (spec::MAX_RPM - spec::IDLE_RPM) * throttle;
    let part = spec::IDLE_POWER + (1.0 - spec::IDLE_POWER) * throttle;
    // The thin air of the heights gives the engine less to burn.
    let shaft = spec::POWER_W * power * part * (density / 1.225);
    let speed = speed.max(0.0);
    let (still, best) = spec::PROP_EFFICIENCY;
    let efficiency = still + (best - still) * (speed / spec::PROP_BEST_M_S).min(1.0);
    let disc = std::f32::consts::PI * spec::PROP_RADIUS_M.powi(2);
    // Momentum theory: the useful power is 2 ρ A v (V + v)². Newton's method comes down
    // to v from above.
    let wanted = efficiency * shaft / (2.0 * density * disc);
    let mut induced = wanted.cbrt();
    for _ in 0..6 {
        let through = speed + induced;
        induced -=
            (induced * through * through - wanted) / (through * (through + 2.0 * induced)).max(1.0);
    }
    Engine {
        thrust: 2.0 * density * disc * induced * (speed + induced),
        induced,
        torque: shaft / (rpm * std::f32::consts::PI / 30.0),
        rpm,
    }
}

/// All that acts on the airplane but its weight. `effects` is a factor of what the engine
/// and the propeller do besides pulling: the torque and the pull to the left.
pub fn load(flow: &Flow, controls: Surfaces, engine: &Engine, throttle: f32, effects: f32) -> Load {
    let mut load = Load::default();
    let wing_lift = wings(&mut load, flow, controls);
    // The slipstream narrows and about doubles the speed that the disc gave.
    tail(&mut load, flow, controls, wing_lift, 1.2 * engine.induced);
    fuselage(&mut load, flow);
    let ahead = -flow.velocity.z;
    let windmill = 0.5 * flow.density * spec::WINDMILL_M2 * (1.0 - throttle) * ahead * ahead.abs();
    load.force.z += windmill - engine.thrust;
    // The engine turns the propeller clockwise, and the airplane the other way.
    load.torque.z += effects * engine.torque;
    let attack = (-flow.velocity.y).atan2(ahead.max(1.0)).clamp(-0.35, 0.35);
    load.torque.y += effects * engine.thrust * (spec::SLIPSTREAM_YAW_M + spec::P_FACTOR_M * attack);
    load
}
