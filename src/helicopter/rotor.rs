//! The two rotors, by the quasi-static equations of NASA TM-73254 (the numbers of the
//! equations in the comments are those of the report), with the induced velocity of
//! momentum theory, the vortex ring state and the ground effect.
//!
//! Everything here is in the axes of the report: x forward, y right, z down, that of the
//! mast. The rates are p (roll, right wing down), q (pitch, nose up) and r (yaw, nose
//! right).

use super::spec;
use glam::{Vec2, Vec3};
use std::f32::consts::PI;

/// The density of the air at sea level.
pub const SEA_DENSITY: f32 = 1.225;

/// The air around the helicopter, as the body meets it.
#[derive(Clone, Copy)]
pub struct Flow {
    /// The velocity of the center of mass through the air: u, v, w.
    pub velocity: Vec3,
    /// p, q, r.
    pub rates: Vec3,
    /// In kg/m³.
    pub density: f32,
}

/// Where the swashplate and the rotor are.
#[derive(Clone, Copy, Default)]
pub struct Blades {
    /// The collective pitch of the blades.
    pub collective: f32,
    /// The control axis from the mast: `a1s` tilts the thrust to the right and `b1s`
    /// forward.
    pub a1s: f32,
    pub b1s: f32,
    /// In rad/s.
    pub speed: f32,
    /// The velocity that the rotor gives the air going down through it, in m/s.
    pub induced: f32,
}

pub struct MainRotor {
    pub force: Vec3,
    /// About the center of mass, without the torque of the shaft.
    pub moment: Vec3,
    pub thrust: f32,
    /// The torque that turning the blades takes. It drives them when it is negative.
    pub torque: f32,
    /// What the induced velocity is going to.
    pub induced: f32,
    /// How deep in its own vortex ring the rotor is, from 0 to 1.
    pub vortex: f32,
}

/// The induced velocity of momentum theory at this thrust: `ahead` is the speed of the air
/// along the disc and `through` its speed down through it, without what the rotor gives.
/// `vortex` is returned: how much of a ring the rotor makes of its own wake.
fn inflow(thrust: f32, density: f32, ahead: f32, through: f32, induced: f32) -> (f32, f32) {
    let area = PI * spec::ROTOR_RADIUS_M.powi(2);
    let hover = (thrust.abs() / (2.0 * density * area)).sqrt().max(0.1);
    let flow = ahead.hypot(through + induced).max(0.5 * hover);
    let momentum = thrust / (2.0 * density * area * flow);
    // In a descent along its axis momentum theory breaks down: the fit of Leishman to the
    // measured induced velocity takes its place, the more the slower the helicopter is
    // and the faster it comes down. The fit is not used in a slight descent, where its
    // slope would make the heave of a hover unstable.
    let climb = through / hover;
    let axial = (1.0 - ahead / hover).clamp(0.0, 1.0);
    if thrust <= 0.0 || climb >= 0.0 || axial == 0.0 {
        return (momentum, 0.0);
    }
    let x = climb.max(-2.0);
    let measured = if climb < -2.0 {
        // The windmill brake state, where momentum theory holds again.
        -0.5 * climb - (0.25 * climb * climb - 1.0).sqrt()
    } else {
        1.0 - 1.125 * x - 1.372 * x * x - 1.718 * x * x * x - 0.655 * x * x * x * x
    };
    // Worst when the helicopter goes down about as fast as its air does.
    let ring = (1.0 - ((climb + 1.0) / 0.7).powi(2)).max(0.0) * axial;
    let fitted = ((-climb - 0.15) / 0.5).clamp(0.0, 1.0);
    let fitted = axial * fitted * fitted * (3.0 - 2.0 * fitted);
    (momentum + (measured * hover - momentum) * fitted, ring)
}

/// The main rotor. `ground` is the factor of the ground on the induced velocity, 1 far
/// from it.
pub fn main_rotor(flow: &Flow, blades: &Blades, ground: f32) -> MainRotor {
    let Vec3 { x: u, y: v, z: w } = flow.velocity;
    let Vec3 { x: p, y: q, z: _ } = flow.rates;
    let Blades {
        collective: theta,
        a1s,
        b1s,
        speed: omega,
        induced,
    } = *blades;
    let up = spec::HUB_UP_M;
    let radius = spec::ROTOR_RADIUS_M;
    let tip = omega * radius;
    let area = PI * radius * radius;
    // (11) to (13): the wind at the hub, along the control axis.
    let uc = -u - w * b1s + q * up;
    let vc = -v - w * a1s - p * up;
    let wc = -w + b1s * (u - q * up) + a1s * (v + p * up);
    let ahead = uc.hypot(vc);
    let mu = ahead / tip;
    // The way of the wind along the disc: that of forward flight as it dies.
    let wind = (Vec2::new(uc, vc) - Vec2::new(0.3, 0.0)).normalize_or(Vec2::NEG_X);
    // (35), (36): the rates in the axes of the wind.
    let pc = -p * wind.x - q * wind.y;
    let qc = -q * wind.x + p * wind.y;
    // Negative: down through the disc.
    let lambda = -(wc + induced) / tip;

    // The constants of table 3.
    let slope = spec::BLADE_SLOPE;
    let r1 = 0.5 * spec::ROTOR_SOLIDITY * slope * flow.density * area * tip * tip;
    let r2 = 0.25 / omega;
    let r3 = 0.5 / slope;
    let r4 = 1.0 / omega;
    let r5 = 0.25 / slope;
    let r6 = flap_seconds(omega, flow.density);
    let a0 = spec::CONING;

    // (6), (7): the flapping.
    let a1 = (mu * (8.0 / 3.0 * theta + 2.0 * lambda) + r4 * pc - r6 * qc) / (1.0 - 0.5 * mu * mu);
    let b1 = (4.0 / 3.0 * mu * a0 - r4 * qc - r6 * pc) / (1.0 + 0.5 * mu * mu);
    // (1).
    let thrust = r1 * (theta * (1.0 / 3.0 + 0.5 * mu * mu) + 0.5 * lambda + r2 * mu * pc);
    // The report has no stall: past what the blades can lift, more pitch gives little.
    let pressure = 2.0 * r1 / slope;
    let thrust = pressure * stalled(thrust / pressure);
    // (9): the drag of the sections grows with their lift.
    let lifting = 3.0 * thrust / r1;
    let delta = spec::BLADE_DRAG + 0.3 * lifting * lifting;
    // (2).
    let h = r1
        * (r3 * delta * mu
            + a1 * (theta / 3.0 + 0.75 * lambda * (1.0 - 0.375 * mu * mu) + 0.25 * mu * a1)
            - 0.5 * mu * lambda * theta * ((1.0 - 2.0 * mu) / (3.0 * PI))
            - 0.25 * lambda * lambda * mu
            - 0.375 * lambda * mu * mu * (1.0 + 3.33 * mu)
            - a0 * (b1 / 6.0 - 0.25 * a0 * mu)
            - r4 * qc * (a0 / 6.0 + mu * b1 / 16.0)
            - r4 * pc * (theta / 6.0 + 0.5 * lambda + mu * a1 / 16.0));
    // (3).
    let y = r1
        * (a0 * (a1 * (1.0 / 6.0 - mu * mu) - 1.5 * mu * (lambda + 0.5 * theta))
            + b1 * (theta / 3.0 * (1.0 + 1.5 * mu * mu) + 0.75 * lambda + 0.25 * mu * a1)
            + r4 * qc * (theta / 6.0 + 0.5 * lambda + 7.0 / 16.0 * mu * a1)
            - r4 * pc * (a0 / 6.0 - 5.0 / 16.0 * mu * b1));
    // (4). Only with the flapping that the wind gives: these equations are for small
    // rates, and with those of a quick roll the squares of the flapping would drive the
    // rotor out of nothing.
    let a1 = mu * (8.0 / 3.0 * theta + 2.0 * lambda) / (1.0 - 0.5 * mu * mu);
    let b1 = 4.0 / 3.0 * mu * a0 / (1.0 + 0.5 * mu * mu);
    let torque = r1
        * radius
        * (r5 * delta * (1.0 + mu * mu)
            - lambda * theta / 3.0
            - 0.5 * lambda * lambda
            - (a1 * a1 + b1 * b1) / 8.0
            - 0.5 * mu * mu * (0.5 * a0 * a0 + 0.375 * a1 * a1 + b1 * b1 / 8.0)
            - 0.5 * mu * lambda * a1
            + mu * a0 * b1 / 3.0);

    // (14) to (19): into the axes of the body.
    let xc = h * wind.x + y * wind.y;
    let yc = h * wind.y - y * wind.x;
    let zc = -thrust;
    let force = Vec3::new(xc - zc * b1s, yc - zc * a1s, zc + xc * b1s + yc * a1s);
    // (20) to (22), the center of mass being on the line of the mast.
    let moment = Vec3::new(force.y * up, -force.x * up, 0.0);

    let (target, vortex) = inflow(thrust, flow.density, ahead, wc, induced);
    MainRotor {
        force,
        moment,
        thrust,
        torque,
        induced: target * ground,
        vortex,
    }
}

/// The mean lift of the blades (thrust over the area of the blades and the pressure of
/// their tips), eased as the retreating ones stall.
fn stalled(lift: f32) -> f32 {
    if lift < 0.0 {
        return spec::BLADE_PUSH * (lift / spec::BLADE_PUSH).tanh();
    }
    let (from, room) = spec::BLADE_STALL;
    let over = (lift - from).max(0.0);
    lift - over + room * (over / room).tanh()
}

/// The delay of the flapping: as the Lock number, it goes with the density of the air.
pub fn flap_seconds(omega: f32, density: f32) -> f32 {
    spec::FLAP_SECONDS * (spec::ROTOR_RAD_S / omega) * (SEA_DENSITY / density)
}

/// The factor of the ground on the induced velocity, the hub `height` m above it. (10a).
pub fn ground_effect(height: f32) -> f32 {
    let diameters = height.max(0.5) / (2.0 * spec::ROTOR_RADIUS_M);
    1.0 - (-diameters / spec::GROUND_EFFECT).exp()
}

/// What the speed of the air and of the rotor give the tail rotor, for its pitch.
fn tail_factors(flow: &Flow, omega: f32, pitch: f32) -> (f32, f32, f32) {
    let turning = omega / spec::ROTOR_RAD_S;
    let dense = flow.density / SEA_DENSITY;
    let ahead = 1.0 + spec::TAIL_T1 * flow.velocity.x.abs() / pitch.abs().max(0.0873);
    // (38): how fast the tail moves to the right.
    let sideways = flow.velocity.y - flow.rates.z * spec::TAIL_ROTOR_BACK_M
        + flow.rates.x * spec::TAIL_ROTOR_UP_M;
    // The report has it grow without end, for a hover. The blades stall in more wind.
    let most = spec::TAIL_WIND_M_S;
    let damping = spec::TAIL_T4 * most * (sideways / most).tanh() * dense * turning;
    (dense * turning * turning * ahead, damping, sideways)
}

/// The thrust of the tail rotor, to the right. (37).
pub fn tail_thrust(flow: &Flow, omega: f32, pitch: f32) -> f32 {
    let root = -spec::TAIL_T2 + (spec::TAIL_T2.powi(2) + spec::TAIL_T3 * pitch.abs()).sqrt();
    let (factor, damping, _) = tail_factors(flow, omega, pitch);
    root * root * pitch.signum() * factor - damping
}

/// The pitch of the tail rotor that gives `thrust`: the reverse of `tail_thrust`.
pub fn tail_pitch_for(flow: &Flow, omega: f32, thrust: f32) -> f32 {
    let mut pitch: f32 = 0.15;
    // The factor of speed depends on the pitch, a little.
    for _ in 0..3 {
        let (factor, damping, _) = tail_factors(flow, omega, pitch);
        let still = (thrust + damping) / factor.max(1.0e-3);
        let root = still.abs().sqrt() + spec::TAIL_T2;
        pitch = (root * root - spec::TAIL_T2.powi(2)) / spec::TAIL_T3 * still.signum();
    }
    pitch
}

/// The power that the tail rotor takes from the shaft, at this thrust.
pub fn tail_power(flow: &Flow, omega: f32, thrust: f32) -> f32 {
    let area = PI * spec::TAIL_ROTOR_RADIUS_M.powi(2);
    let induced = (thrust.abs() / (2.0 * flow.density * area)).sqrt();
    let turning = omega / spec::ROTOR_RAD_S;
    thrust.abs() * induced / spec::TAIL_EFFICIENCY + spec::TAIL_PROFILE_W * turning.powi(3)
}
