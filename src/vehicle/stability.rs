//! The stability control of the real Jeep (ESC and ERM): it brakes one wheel and lets the
//! engine go when the vehicle turns otherwise than it is steered, or is about to tip over.
//! It has nothing but the grip of the tires to act with.

use super::spec;

/// Under this speed it does nothing.
const LEAST_SPEED: f32 = 5.0;
/// How much more curve the steering needs with speed: radians for a metre per second,
/// squared, over the wheelbase.
const UNDERSTEER: f32 = 0.002;
/// The turning that is let go, in radians per second, then the brake torque for each more.
const FREE_TURN: f32 = 0.10;
const TURN_BRAKE: f32 = 9_000.0;
/// The engine has let go when the turning is this much farther off.
const TURN_FADE: f32 = 0.25;
/// The lean of the body on its springs, seen this long ahead, from which a wheel may leave
/// the ground, and how much farther everything is done to stop it, in radians.
const FORESIGHT_SECONDS: f32 = 0.25;
const FREE_LEAN: f32 = 0.12;
const LEAN_FADE: f32 = 0.06;

/// What its sensors feel. Left is positive.
pub struct Motion {
    /// Forward.
    pub speed: f32,
    pub steer: f32,
    /// About the up axis of the body, in radians per second.
    pub turning: f32,
    /// How far the body leans on its springs, and how fast.
    pub lean: f32,
    pub leaning: f32,
    /// The factor of the grip of the tires.
    pub grip: f32,
}

pub struct Help {
    /// The share of the engine that it lets through.
    pub engine: f32,
    /// The torque of the brakes that it adds, in the order of the wheels.
    pub brake: [f32; 4],
}

impl Help {
    pub const NONE: Self = Self {
        engine: 1.0,
        brake: [0.0; 4],
    };
}

pub fn help(motion: &Motion) -> Help {
    let mut help = Help::NONE;
    let speed = motion.speed;
    if speed < LEAST_SPEED {
        return help;
    }
    // The turning that the driver asks for, as far as the tires can give it.
    let most = spec::STEER_ACCEL * motion.grip / speed;
    let curve = motion.steer.tan() / (spec::WHEELBASE_M + UNDERSTEER * speed * speed);
    let wanted = (speed * curve).clamp(-most, most);
    let missing = wanted - motion.turning;
    let off = (missing.abs() - FREE_TURN).max(0.0);
    // The brake of a side turns the vehicle to that side. A rear that slides out is caught
    // by the outer front wheel, a front that does by the inner rear one.
    let side = usize::from(missing < 0.0);
    let axle = if missing * motion.turning < 0.0 { 0 } else { 2 };
    help.brake[axle + side] = (TURN_BRAKE * off).min(spec::FRONT_BRAKE);
    help.engine = 1.0 - (off / TURN_FADE).min(1.0);

    // The outer front wheel, braked, loses the grip that tips the body over.
    let lean = motion.lean + motion.leaning * FORESIGHT_SECONDS;
    let tipping = ((lean.abs() - FREE_LEAN) / LEAN_FADE).clamp(0.0, 1.0);
    let outer = usize::from(lean < 0.0);
    help.brake[outer] = help.brake[outer].max(tipping * spec::FRONT_BRAKE);
    help.engine *= 1.0 - tipping;
    help
}
