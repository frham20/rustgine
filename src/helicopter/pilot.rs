//! What the pilot does with the keys and the mouse.
//!
//! Each works one control, the same at any speed and any height, and nothing else:
//!
//! - W and S move the collective lever, which stays where it is left;
//! - A and D are the pedals: the nose turns at one rate for as long as they are held;
//! - the mouse is the angle of the main rotor, which stays as it is left, and the
//!   helicopter hangs under it.
//!
//! A Huey has no stabilization but its bar: left alone it wanders off, and its pilot
//! corrects all the time without thinking of it. A mouse and four keys give no hold of
//! the stick and the pedals, so by default an **assisting pilot** makes these corrections,
//! within the travel of the controls. Without it, the mouse and the keys are the controls
//! themselves.

use super::spec;
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// The pixels of the mouse from the middle of the stick to its stop, at sensitivity 1.
const STICK_PIXELS: f32 = 600.0;
/// The mouse is left alone after this long.
const IDLE_SECONDS: f32 = 0.15;

/// The turn of the helicopter for each count of the mouse, at sensitivity 1.
const ATTITUDE_PER_PIXEL: f32 = 0.05 * DEGREE;
/// The most that the mouse asks for: of roll and of pitch.
const MOST_TILT: Vec2 = Vec2::new(65.0 * DEGREE, 35.0 * DEGREE);
/// How the attitude that is flown goes to the one that the mouse asks for: a part of what
/// is left per second, up to these rates of roll and pitch, in rad/s, which come and go
/// with these angular accelerations, what the rotor can give. In rad/s².
const FOLLOW: f32 = 9.0;
const TILT_RATES: Vec2 = Vec2::new(1.75, 1.0);
const TILT_PUSH: Vec2 = Vec2::new(8.0, 1.8);
/// The rate of turn for each radian of error of the attitude, and the angular
/// acceleration for each rad/s of error of the rate.
const ATTITUDE_GAIN: f32 = 4.0;
const RATE_GAIN: f32 = 7.0;
/// The most angular acceleration that the pilot asks for in yaw, in rad/s².
const YAW_PUSH: f32 = 3.0;

/// How fast W and S move the lever as they are pressed, then held, a part of its travel a
/// second, and how long that takes: a tap is a small correction.
const LEVER_RATES: (f32, f32) = (0.08, 0.35);
const LEVER_SECONDS: f32 = 0.6;
/// The lever goes down no faster than this for each weight of thrust over the least, so
/// that the rotor always carries the helicopter. In lever a second.
const LEAST_LOAD: f32 = 0.45;
const LOAD_GAIN: f32 = 0.8;
/// The lever stops where the torque that the rotors ask for is 100 %: it slows down over
/// this part of it, and is eased down past it, at this rate for each 100 % too much.
const TORQUE_MARGIN: f32 = 0.1;
const TORQUE_EASE: f32 = 1.5;

/// The nose goes down only as fast as the rotor carries: from not at all under the first
/// load factor to freely over the second. A Huey pushed over with an unloaded rotor rolls.
const UNLOADED: (f32, f32) = (0.1, 0.6);

/// The turn that A and D ask for, in rad/s, and how fast it comes.
const YAW_RATE: f32 = 1.2;
const YAW_RAMP: f32 = 2.4;
/// Turning faster than this, it does not hold its heading yet.
const HOLD_YAW_RATE: f32 = 0.25;
/// With the pedals let go, the feet hold the heading under the first speed. Over the second
/// the nose follows the path, as the tail makes it do. In m/s.
const FOLLOW_M_S: (f32, f32) = (10.0, 20.0);
/// The turn, in rad/s, for each radian off the heading that is held, and of slip.
const HEADING_GAIN: f32 = 2.5;
const SLIP_GAIN: f32 = 2.0;
/// How fast the feet move, in inches per second.
const PEDAL_RATE: f32 = 16.0;
/// Without the assist, how far a pedal key moves the pedals, in inches.
const RAW_PEDAL_IN: f32 = 2.0;

const DEGREE: f32 = PI / 180.0;
const GRAVITY_M_S2: f32 = 9.81;

/// What the keys and the mouse say in a frame, and how the pilot takes it.
#[derive(Clone, Copy)]
pub struct Controls {
    /// 1 to raise the lever, -1 to lower it.
    pub collective: f32,
    /// -1 to turn left, 1 to turn right.
    pub pedals: f32,
    /// How far the stick is asked to move, in pixels: to the right, and back.
    pub stick: Vec2,
    pub sensitivity: f32,
    /// Without the assist: how fast the stick goes back to the middle once the mouse
    /// stops, a part of what is left per second.
    pub centering: f32,
    pub assist: bool,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            collective: 0.0,
            pedals: 0.0,
            stick: Vec2::ZERO,
            sensitivity: 1.0,
            centering: 1.5,
            assist: true,
        }
    }
}

/// Where the controls are: the collective from 0 (down), the cyclic forward and to the
/// right, the right pedal, all in inches.
#[derive(Clone, Copy, Default, Debug)]
pub struct Sticks {
    pub collective: f32,
    pub long: f32,
    pub lat: f32,
    pub pedal: f32,
}

/// The controls and the attitude of a steady hover, which the pilot knows by heart.
#[derive(Clone, Copy, Default, Debug)]
pub struct Hover {
    pub sticks: Sticks,
    pub pitch: f32,
    pub roll: f32,
}

/// What the pilot feels and sees.
#[derive(Clone, Copy)]
pub struct Felt {
    pub pitch: f32,
    pub roll: f32,
    pub heading: f32,
    /// p, q, r.
    pub rates: glam::Vec3,
    /// Through the air, ahead and to the right, in m/s.
    pub ahead: f32,
    pub sideways: f32,
    /// The thrust of the main rotor and what the skids bear, as parts of the weight.
    pub load_factor: f32,
    pub on_skids: f32,
    /// What turning the rotors takes, which the torque gauge is about to show, as a part
    /// of what the transmission is rated for.
    pub torque: f32,
}

#[derive(Clone, Copy, Default)]
pub struct Pilot {
    lever: f32,
    /// The stick under the hand when it is the mouse itself: to the right and back.
    stick: Vec2,
    /// How long the mouse has been left alone.
    idle: f32,
    /// The attitude that the mouse asks for and the one that is flown, from that of the
    /// hover: roll and pitch.
    asked: Vec2,
    flown: Vec2,
    /// How fast it changes.
    tilting: Vec2,
    /// The turn that A and D ask for.
    turn: f32,
    heading: f32,
    pedal: f32,
    /// How long W or S has been held.
    held: f32,
    flying: bool,
    hover: Hover,
}

/// Fine near the middle, all of it at the stops.
fn shaped(x: f32) -> f32 {
    0.5 * x + 0.5 * x * x * x
}

fn wrap(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

/// From 0 at `from` to 1 at `to`.
fn ramp(x: f32, (from, to): (f32, f32)) -> f32 {
    ((x - from) / (to - from)).clamp(0.0, 1.0)
}

/// `value` moved toward `target` by at most `reach`.
fn toward(value: f32, target: f32, reach: f32) -> f32 {
    value + (target - value).clamp(-reach, reach)
}

/// The rate at which to go `off` from here, which can still be stopped with `push`.
fn approach(off: f32, most: f32, push: f32) -> f32 {
    let stopping = (1.4 * push * off.abs()).sqrt();
    (FOLLOW * off.abs()).min(stopping).min(most).copysign(off)
}

impl Pilot {
    /// A pilot who holds the collective at `lever` (0 to 1), in the air or on the ground,
    /// headed `heading`.
    pub fn new(hover: Hover, lever: f32, flying: bool, heading: f32) -> Self {
        Self {
            lever,
            hover,
            flying,
            heading,
            pedal: hover.sticks.pedal,
            ..Self::default()
        }
    }

    /// Takes what the mouse did in a frame of `seconds`.
    pub fn take(&mut self, seconds: f32, controls: &Controls) {
        if controls.stick == Vec2::ZERO {
            self.idle += seconds;
        } else {
            self.idle = 0.0;
        }
        if self.idle > IDLE_SECONDS {
            self.stick *= (-controls.centering * seconds).exp();
        }
        let moved = controls.stick * (controls.sensitivity / STICK_PIXELS);
        self.stick = (self.stick + moved).clamp(Vec2::splat(-1.0), Vec2::ONE);
        if controls.assist && self.flying {
            // Only the most attitude limits it, so that a movement and its opposite come back
            // to where they started.
            self.asked += controls.stick * (controls.sensitivity * ATTITUDE_PER_PIXEL);
            self.asked = self.asked.clamp(-MOST_TILT, MOST_TILT);
        }
    }

    /// Where the controls are after `seconds` of physics. `work` gives the cyclic and the
    /// pedals that turn the helicopter with an angular acceleration about its axes: roll,
    /// pitch and yaw.
    pub fn step(
        &mut self,
        seconds: f32,
        controls: &Controls,
        felt: &Felt,
        work: impl Fn(Vec3) -> Sticks,
    ) -> Sticks {
        // Light on the skids, the pilot flies; with the weight on them, the pilot rests.
        if !self.flying && felt.on_skids < 0.35 {
            self.flying = true;
            self.heading = felt.heading;
        } else if self.flying && felt.on_skids > 0.6 {
            self.flying = false;
            self.stick = Vec2::ZERO;
        }
        if !self.flying {
            self.asked = Vec2::ZERO;
            // From how it stands, so that it leaves the ground without a jerk.
            let stands = Vec2::new(felt.roll, felt.pitch);
            self.flown = stands - Vec2::new(self.hover.roll, self.hover.pitch);
            self.tilting = Vec2::ZERO;
            self.turn = 0.0;
            self.heading = felt.heading;
        }
        self.work_collective(seconds, controls, felt);
        let key = controls.pedals.clamp(-1.0, 1.0);
        let rest = self.hover.sticks;
        let sticks = if !controls.assist {
            Sticks {
                lat: rest.lat + shaped(self.stick.x) * spec::STICK_LAT_IN,
                long: rest.long - shaped(self.stick.y) * spec::STICK_LONG_IN,
                pedal: rest.pedal + key * RAW_PEDAL_IN,
                ..rest
            }
        } else if self.flying {
            work(self.turning(seconds, controls, felt))
        } else {
            let still = work(Vec3::ZERO);
            Sticks {
                pedal: still.pedal + key * RAW_PEDAL_IN,
                ..rest
            }
        };
        self.pedal = toward(self.pedal, sticks.pedal, PEDAL_RATE * seconds)
            .clamp(spec::PEDAL_STOPS_IN.0, spec::PEDAL_STOPS_IN.1);
        Sticks {
            collective: self.lever * spec::COLLECTIVE_TRAVEL_IN,
            long: sticks.long.clamp(-spec::STICK_LONG_IN, spec::STICK_LONG_IN),
            lat: sticks.lat.clamp(-spec::STICK_LAT_IN, spec::STICK_LAT_IN),
            pedal: self.pedal,
        }
    }

    fn work_collective(&mut self, seconds: f32, controls: &Controls, felt: &Felt) {
        let key = controls.collective.clamp(-1.0, 1.0);
        self.held = if key == 0.0 { 0.0 } else { self.held + seconds };
        let (tapped, held) = LEVER_RATES;
        let mut rate = key * (tapped + (held - tapped) * (self.held / LEVER_SECONDS).min(1.0));
        if controls.assist && self.flying {
            if rate < 0.0 {
                rate = rate
                    .max((LEAST_LOAD - felt.load_factor) * LOAD_GAIN)
                    .min(0.0);
            } else {
                rate *= ((1.0 - felt.torque) / TORQUE_MARGIN).clamp(0.0, 1.0);
            }
            if felt.torque > 1.0 {
                rate = rate.min((1.0 - felt.torque) * TORQUE_EASE);
            }
        }
        self.lever = (self.lever + rate * seconds).clamp(0.0, 1.0);
    }

    /// The angular acceleration, in roll, pitch and yaw, that flies what is asked.
    fn turning(&mut self, seconds: f32, controls: &Controls, felt: &Felt) -> Vec3 {
        let key = controls.pedals.clamp(-1.0, 1.0);
        let before = self.tilting;
        let left = self.asked - self.flown;
        let mut wanted = Vec2::new(
            approach(left.x, TILT_RATES.x, TILT_PUSH.x),
            approach(left.y, TILT_RATES.y, TILT_PUSH.y),
        );
        if wanted.y < 0.0 {
            wanted.y *= ramp(felt.load_factor, UNLOADED);
        }
        self.tilting.x = toward(self.tilting.x, wanted.x, TILT_PUSH.x * seconds);
        self.tilting.y = toward(self.tilting.y, wanted.y, TILT_PUSH.y * seconds);
        self.flown += self.tilting * seconds;
        let pushed = (self.tilting - before) / seconds;
        // The bank of the hover, which holds against the tail rotor, fades with speed.
        let slow = 1.0 - ramp(felt.ahead.abs(), (5.0, 25.0));
        let base = Vec2::new(self.hover.roll * slow, self.hover.pitch);
        let target = (base + self.flown).clamp(-MOST_TILT, MOST_TILT);
        let off = target - Vec2::new(felt.roll, felt.pitch);
        let tilting = self.tilting + off * ATTITUDE_GAIN;

        // The pedals turn it at their rate, whatever it is doing. Let go, slow, it holds its
        // heading, and fast, the nose goes round with the path, that the bank bends.
        self.turn = toward(self.turn, key * YAW_RATE, YAW_RAMP * seconds);
        let speed = felt.ahead.hypot(felt.sideways);
        let follows = ramp(speed, FOLLOW_M_S);
        if follows >= 1.0 || self.turn != 0.0 || felt.rates.z.abs() > HOLD_YAW_RATE {
            self.heading = felt.heading;
        }
        let error = wrap(self.heading - felt.heading).clamp(-0.5, 0.5);
        self.heading = wrap(felt.heading + error);
        let holding = HEADING_GAIN * error;
        let slip = felt.sideways.atan2(felt.ahead);
        let lift = GRAVITY_M_S2 * felt.load_factor.clamp(0.0, 2.0);
        let bent = lift * felt.roll.sin() * slip.cos().max(0.0) / speed.max(FOLLOW_M_S.0);
        let following = bent + (SLIP_GAIN * slip).clamp(-YAW_RATE, YAW_RATE);
        let alone = 1.0 - (self.turn / YAW_RATE).abs();
        let yawing = self.turn + alone * (holding + (following - holding) * follows);

        // From the rates of the attitude to those about the axes of the helicopter.
        let (sin_roll, cos_roll) = felt.roll.sin_cos();
        let (sin_pitch, cos_pitch) = felt.pitch.sin_cos();
        let rates = Vec3::new(
            tilting.x - yawing * sin_pitch,
            tilting.y * cos_roll + yawing * sin_roll * cos_pitch,
            yawing * cos_roll * cos_pitch - tilting.y * sin_roll,
        );
        let ahead = Vec3::new(pushed.x, pushed.y * cos_roll, 0.0);
        let mut push = ahead + (rates - felt.rates) * RATE_GAIN;
        push.z = push.z.clamp(-YAW_PUSH, YAW_PUSH);
        push
    }

    /// The collective lever, from 0 to 1.
    pub fn lever(&self) -> f32 {
        self.lever
    }
}
