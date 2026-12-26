//! The air on the fuselage, the horizontal stabilizer and the fin, by the equations of
//! NASA TM-73254, in the axes of `rotor`: x forward, y right, z down.

use super::{rotor::Flow, rotor::SEA_DENSITY, spec};
use glam::Vec3;

/// The sine of the angle of attack past which the tail surfaces have stalled: 20°.
const STALL_SINE: f32 = 0.342;

/// The incidence of the horizontal stabilizer with the stick `long_in` inches forward.
pub fn stabilizer_incidence(long_in: f32) -> f32 {
    let schedule = &spec::STABILIZER_SCHEDULE;
    let next = schedule.partition_point(|&(stick, _)| stick < long_in);
    match (schedule.get(next.wrapping_sub(1)), schedule.get(next)) {
        (Some(&(x0, y0)), Some(&(x1, y1))) => y0 + (y1 - y0) * (long_in - x0) / (x1 - x0),
        (_, Some(&(_, y))) | (Some(&(_, y)), None) => y,
        (None, None) => 0.0,
    }
}

/// The lift of a tail surface that meets the air `along` it and `across` it: attached up
/// to its stall, then as a plate, and its drag across.
fn surface(along: f32, across: f32, lift: f32, stalled: f32, drag: f32) -> f32 {
    let speed = along.hypot(across);
    let attached = if across.abs() <= STALL_SINE * speed {
        lift * across * along.abs()
    } else {
        stalled * along * along * across.signum()
    };
    attached + drag * across * across.abs()
}

/// The force and the moment about the center of mass. `induced` is the downwash of the
/// rotor on the stabilizer, and `long_in` the stick.
pub fn load(flow: &Flow, induced: f32, long_in: f32) -> (Vec3, Vec3) {
    let Vec3 { x: u, y: v, z: w } = flow.velocity;
    let Vec3 { x: _, y: q, z: r } = flow.rates;
    let dense = flow.density / SEA_DENSITY;

    // (42) to (46): the fuselage.
    let mut force = Vec3::new(
        -spec::DRAG_AHEAD * u * u.abs() + spec::FUSELAGE_LIFT * w * w * u.signum(),
        v * (-spec::DRAG_SIDE * v.abs() - spec::FUSELAGE_SIDE_LIFT * u.abs()),
        w * (-spec::DRAG_UP * w.abs() - spec::FUSELAGE_LIFT * u.abs()),
    );
    let mut moment = Vec3::new(
        0.0,
        spec::FUSELAGE_PITCH * w * u.abs(),
        -spec::FUSELAGE_YAW * v * u,
    );

    // (54) to (60): the stabilizer, in the downwash. Positive `down` is an angle of attack
    // that lifts.
    let down = w + u * stabilizer_incidence(long_in) + spec::STABILIZER_BACK_M * q - induced;
    let lift = -surface(
        u,
        down,
        spec::STABILIZER_LIFT,
        spec::STABILIZER_STALLED,
        spec::STABILIZER_DRAG,
    );
    force.z += lift;
    moment.y += lift * spec::STABILIZER_BACK_M;

    // (47) to (53): the fin.
    let across = -v + spec::FIN_BACK_M * r;
    let side = surface(u, across, spec::FIN_LIFT, spec::FIN_STALLED, spec::FIN_DRAG);
    force.y += side;
    moment.z -= side * spec::FIN_BACK_M;

    (force * dense, moment * dense)
}
