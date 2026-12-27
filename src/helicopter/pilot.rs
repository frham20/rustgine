//! What the pilot does with the keys and the mouse.
//!
//! A Huey has no stabilization but its bar: left alone it wanders off, and its pilot
//! corrects all the time without thinking of it. A mouse and four keys give no hold of
//! the stick, the pedals and the collective, so by default an **assisting pilot** works
//! them, within their travel. What is left to the player is to fly as one flies a
//! helicopter, laid out as in Arma 3, Squad or Battlefield:
//!
//! - the mouse is the cyclic: it turns the helicopter about its own axes, and the attitude
//!   that it is left with stays. The attitude makes the speed: nose down to go, nose up to
//!   slow down and to climb on the speed, banked and pulled to turn;
//! - W and S are the collective. Let go, it goes back to where the helicopter flies level
//!   at this speed, so that the height is only traded for speed by the nose;
//! - A and D are the pedals: they turn a hover, and at speed they lead a banked turn;
//! - Space stops it in a hover.
//!
//! Nothing else moves the helicopter than its controls. Without the assist, the mouse and
//! the keys are the controls themselves.

use super::spec;
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// The collective goes from down to up in about three seconds.
const LEVER_RATE: f32 = 0.33;
/// The pixels of the mouse from the middle of the stick to its stop, at sensitivity 1.
const STICK_PIXELS: f32 = 600.0;
/// The mouse is left alone after this long.
const IDLE_SECONDS: f32 = 0.15;

/// The turn of the helicopter for each count of the mouse, at sensitivity 1.
const ATTITUDE_PER_PIXEL: f32 = 0.05 * DEGREE;
/// The most that the mouse asks for: of roll and of pitch.
const MOST_TILT: Vec2 = Vec2::new(65.0 * DEGREE, 35.0 * DEGREE);
/// Near the speed never to be exceeded, in m/s, the most that the nose goes down is less.
const FAST_M_S: (f32, f32) = (45.0, 62.0);
const FAST_DIVE: f32 = 7.0 * DEGREE;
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

/// Left nearly level, the helicopter is put level: the mouse has been alone for this long,
/// and the attitude asked for is within this of level.
const SETTLE_SECONDS: f32 = 0.35;
const SETTLE_TILT: f32 = 2.5 * DEGREE;
/// How fast, in rad/s.
const SETTLE_RATE: f32 = 0.12;
/// Slower than this, in m/s, settling also stops its drift.
const SETTLE_M_S: f32 = 5.0;

/// The climb that W asks for, more than the engine can give, in m/s.
const CLIMB_M_S: f32 = 18.0;
/// The descent that S asks for, at low speed and at speed: a fast descent at low speed
/// falls into the rotor's own wake.
const DESCENT_M_S: (f32, f32) = (5.0, 12.0);
const DESCENT_SPEEDS_M_S: (f32, f32) = (10.0, 25.0);
/// The collective lever for each m/s of climb that is wanting, and for each m/s² that the
/// climb already changes by, a second.
const CLIMB_GAINS: (f32, f32) = (0.08, 0.05);
/// The most that the assist lowers and raises the lever in a second.
const LEVER_RATES: (f32, f32) = (-0.4, 0.5);
/// The lever goes down no faster than this for each weight of thrust over the least, and
/// up below it, so that the rotor always carries the helicopter. In lever a second.
const LEAST_LOAD: f32 = 0.45;
const LOAD_GAIN: f32 = 0.8;
/// The lever goes up this fast for each part of its speed that the rotor turns over the
/// most, which a hard flare makes it do.
const MOST_ROTOR: f32 = 1.05;
const ROTOR_GAIN: f32 = 4.0;
/// With the keys let go, the lever goes to that of level flight, a part of what is left
/// per second,
const RETURN: f32 = 5.0;
/// less this much for each m/s of climb, at most this much,
const CLIMB_DAMPING: (f32, f32) = (0.02, 0.09);
/// and with a slow correction, for each metre that it still climbs by, at most this much,
/// made when the climb is off by less than this, in m/s.
const CLIMB_LEARNING: (f32, f32) = (0.008, 0.08);
const LEARNED_M_S: f32 = 2.5;
/// The nose below that of level flight dives, and above it climbs: these parts of the way
/// that it points are flown, the rest is held by the lever.
const NOSE_CLIMB: (f32, f32) = (0.25, 0.7);
/// The lever for each part of its weight that a bank takes, and the most weight that is
/// made up for.
const BANK_LEVER: (f32, f32) = (0.22, 1.6);
/// The assist pulls more gently as the torque that the rotors ask for nears 100 %, over
/// this part of it, and eases the lever down past it, at this rate for each 100 % too
/// much.
const TORQUE_MARGIN: f32 = 0.1;
const TORQUE_EASE: f32 = 1.5;

/// The turn that A and D ask for in a hover, in rad/s, and how fast it comes.
const YAW_RATE: f32 = 1.2;
const YAW_RAMP: f32 = 2.4;
/// Turning faster than this, it does not hold its heading yet.
const HOLD_YAW_RATE: f32 = 0.25;
/// At speed: the bank of their turn, and how far their side of the nose leads it.
const TURN_BANK: f32 = 45.0 * DEGREE;
const TURN_SLIP: f32 = 10.0 * DEGREE;
/// Below the first speed the pedals turn the helicopter where it is, above the second the
/// turn is flown: banked, the nose into the wind, in m/s.
const COORDINATE_M_S: (f32, f32) = (8.0, 20.0);
/// The turn, in rad/s, for each radian off the heading that is held, and of slip.
const HEADING_GAIN: f32 = 2.5;
const SLIP_GAIN: f32 = 2.0;
/// How fast the feet move, in inches per second.
const PEDAL_RATE: f32 = 16.0;
/// Without the assist, how far a pedal key moves the pedals, in inches.
const RAW_PEDAL_IN: f32 = 2.0;

/// The attitude that stops the helicopter, in radians for each m/s, and the most of it.
const BRAKE_GAIN: f32 = 0.05;
const BRAKE_MOST: f32 = 20.0 * DEGREE;

const DEGREE: f32 = PI / 180.0;
const GRAVITY_M_S2: f32 = 9.81;

/// What the keys and the mouse say in a frame, and how the pilot takes it.
#[derive(Clone, Copy)]
pub struct Controls {
    /// 1 to climb, -1 to descend.
    pub collective: f32,
    /// -1 to turn left, 1 to turn right.
    pub pedals: f32,
    /// How far the stick is asked to move, in pixels: to the right, and back.
    pub stick: Vec2,
    /// Level and stop.
    pub stop: bool,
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
            stop: false,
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
    /// The collective of level flight, from 0 to 1, and the pitch, every `LEVEL_STEP_M_S`
    /// from a hover.
    pub level: [Vec2; LEVELS],
}

/// The speeds that the pilot knows level flight at.
pub const LEVELS: usize = 13;
pub const LEVEL_STEP_M_S: f32 = 5.0;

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
    /// The height of the skids over what is under them, and the speed up.
    pub height: f32,
    pub climb: f32,
    /// The thrust of the main rotor and what the skids bear, as parts of the weight.
    pub load_factor: f32,
    pub on_skids: f32,
    /// The speed of the rotor, as a part of its normal one.
    pub rotor: f32,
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
    /// The turn that A and D ask for in a hover.
    turn: f32,
    heading: f32,
    pedal: f32,
    /// What the lever of level flight was off by.
    learned: f32,
    /// The climb of the last step, and how fast it changes.
    climb: f32,
    gaining: f32,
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
            // About the axes of the helicopter: on its side, pulling back brings the nose
            // around the turn more than it raises it. Only the most attitude limits it, so
            // that a movement and its opposite come back to where they started.
            let turned = controls.stick * (controls.sensitivity * ATTITUDE_PER_PIXEL);
            let (roll, pitch) = (self.flown.x, self.flown.y);
            self.asked.x += turned.x + turned.y * roll.sin() * pitch.tan();
            self.asked.y += turned.y * roll.cos();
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
            self.learned = 0.0;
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

    /// The lever and the pitch of level flight at `speed`.
    fn level(&self, speed: f32) -> Vec2 {
        let at = (speed / LEVEL_STEP_M_S).clamp(0.0, (LEVELS - 1) as f32);
        let low = (at as usize).min(LEVELS - 2);
        self.hover.level[low].lerp(self.hover.level[low + 1], at - low as f32)
    }

    fn work_collective(&mut self, seconds: f32, controls: &Controls, felt: &Felt) {
        let key = controls.collective.clamp(-1.0, 1.0);
        let gained = (felt.climb - self.climb) / seconds;
        self.climb = felt.climb;
        self.gaining += (gained - self.gaining) * (seconds / 0.1).min(1.0);
        let (down, up) = LEVER_RATES;
        let to_climb = |wanted: f32| {
            let (per_speed, per_gain) = CLIMB_GAINS;
            per_speed * (wanted - felt.climb) - per_gain * self.gaining
        };

        let mut rate = if !controls.assist {
            key * LEVER_RATE
        } else if !self.flying {
            // On the ground the lever is the player's. Left alone it settles.
            if key != 0.0 {
                key * LEVER_RATE
            } else {
                -0.2
            }
        } else if controls.stop || key != 0.0 {
            // What is flown by the climb is not what was learned of level flight.
            self.learned -= self.learned * seconds;
            let speed = felt.ahead.hypot(felt.sideways);
            let (slow, fast) = DESCENT_M_S;
            // Near the ground, slow enough to land on.
            let descent = (slow + (fast - slow) * ramp(speed, DESCENT_SPEEDS_M_S))
                .min(0.6 + 0.35 * felt.height.max(0.0));
            to_climb(key * if key > 0.0 { CLIMB_M_S } else { descent })
        } else {
            let level = self.level(felt.ahead.abs());
            let nose = (felt.pitch - level.y).sin() * felt.roll.cos().max(0.0);
            let part = if nose < 0.0 {
                NOSE_CLIMB.0
            } else {
                NOSE_CLIMB.1
            };
            let off = felt.climb - part * felt.ahead * nose;
            let (learning, most) = CLIMB_LEARNING;
            if off.abs() < LEARNED_M_S {
                self.learned = (self.learned - learning * off * seconds).clamp(-most, most);
            }
            let (damping, most) = CLIMB_DAMPING;
            let damped = (damping * off).clamp(-most, most);
            let (per_weight, most) = BANK_LEVER;
            let upright = (felt.roll.cos() * felt.pitch.cos()).max(0.1);
            let leaning = (1.0 / upright).min(most) - 1.0;
            RETURN * (level.x + self.learned - damped + per_weight * leaning - self.lever)
        };
        if controls.assist && self.flying {
            let unloading = (LEAST_LOAD - felt.load_factor) * LOAD_GAIN;
            let overspeed = (felt.rotor - MOST_ROTOR) * ROTOR_GAIN;
            rate = rate.max(unloading).clamp(down, up);
            if overspeed > 0.0 {
                rate = rate.max(overspeed);
            }
            if rate > 0.0 {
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
        let flown = ramp(felt.ahead, COORDINATE_M_S);
        // Against the speed: nose up to slow down, banked away from a slide.
        let brake = |most: f32| {
            (Vec2::new(-felt.sideways, felt.ahead) * BRAKE_GAIN)
                .clamp(Vec2::splat(-most), Vec2::splat(most))
        };
        if controls.stop {
            self.asked = brake(BRAKE_MOST);
        } else if self.idle > SETTLE_SECONDS {
            let reach = SETTLE_RATE * seconds;
            let slow = felt.ahead.hypot(felt.sideways) < SETTLE_M_S;
            if slow && self.asked.abs().max_element() < SETTLE_TILT {
                let still = brake(0.9 * SETTLE_TILT);
                self.asked.x = toward(self.asked.x, still.x, reach);
                self.asked.y = toward(self.asked.y, still.y, reach);
            } else if self.asked.x.abs() < SETTLE_TILT {
                self.asked.x = toward(self.asked.x, 0.0, reach);
            }
        }
        let dive = MOST_TILT.y + (FAST_DIVE - MOST_TILT.y) * ramp(felt.ahead, FAST_M_S);
        self.asked.y = self.asked.y.max(-dive);
        let before = self.tilting;
        let turned = self.asked + Vec2::X * (key * TURN_BANK * flown);
        let left = turned.clamp(-MOST_TILT, MOST_TILT) - self.flown;
        let wanted = Vec2::new(
            approach(left.x, TILT_RATES.x, TILT_PUSH.x),
            approach(left.y, TILT_RATES.y, TILT_PUSH.y),
        );
        self.tilting.x = toward(self.tilting.x, wanted.x, TILT_PUSH.x * seconds);
        self.tilting.y = toward(self.tilting.y, wanted.y, TILT_PUSH.y * seconds);
        self.flown += self.tilting * seconds;
        let pushed = (self.tilting - before) / seconds;
        if controls.stop {
            // Once let go, it stays level.
            self.idle = 0.0;
        }

        // The bank of the hover, which holds against the tail rotor, fades with speed.
        let slow = 1.0 - ramp(felt.ahead.abs(), (5.0, 25.0));
        let base = Vec2::new(self.hover.roll * slow, self.hover.pitch);
        let target = (base + self.flown).clamp(-MOST_TILT, MOST_TILT);
        let off = target - Vec2::new(felt.roll, felt.pitch);
        let tilting = self.tilting + off * ATTITUDE_GAIN;

        // Slow, the pedals turn it and hold its heading. At speed the nose goes round with
        // the path, that the bank bends, and into the wind, but for the lead of A and D.
        self.turn = toward(self.turn, key * YAW_RATE, YAW_RAMP * seconds);
        if flown >= 1.0 || self.turn != 0.0 || felt.rates.z.abs() > HOLD_YAW_RATE {
            self.heading = felt.heading;
        }
        let error = wrap(self.heading - felt.heading).clamp(-0.5, 0.5);
        self.heading = wrap(felt.heading + error);
        let hovering = self.turn + HEADING_GAIN * error;
        let speed = felt.ahead.max(COORDINATE_M_S.0);
        let bent = GRAVITY_M_S2 * felt.load_factor.clamp(0.0, 2.0) * felt.roll.sin() / speed;
        let slip = felt.sideways.atan2(speed) + key * TURN_SLIP;
        let flying = bent + SLIP_GAIN * slip;
        let yawing = hovering + (flying - hovering) * flown;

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
