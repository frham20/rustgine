//! What the pilot does with the keys and the mouse.
//!
//! A Huey has no stabilization but its bar: left alone it wanders off, and its pilot
//! corrects all the time without thinking of it. A mouse and four keys give no hold of
//! the stick, the pedals and the collective, so by default an **assisting pilot** works
//! them, within their travel, to do what the player asks, as the helicopters of
//! Battlefield do:
//!
//! - the mouse tilts the helicopter, which keeps the attitude that it is left with;
//! - W and S climb and descend, and without them the height is held;
//! - A and D turn, as long as they are held, at speed by banking into the turn;
//! - Space levels and stops it.
//!
//! Nothing else moves the helicopter than its controls. Without the assist, the mouse and
//! the keys are the controls themselves.

use super::spec;
use glam::Vec2;
use std::f32::consts::{PI, TAU};

/// The collective goes from down to up in about three seconds.
const LEVER_RATE: f32 = 0.33;
/// The pixels of the mouse from the middle of the stick to its stop, at sensitivity 1.
const STICK_PIXELS: f32 = 600.0;
/// The mouse is left alone after this long.
const IDLE_SECONDS: f32 = 0.15;

/// The turn of the helicopter for each count of the mouse, at sensitivity 1.
const ATTITUDE_PER_PIXEL: f32 = 0.05 * PI / 180.0;
/// The most that the mouse asks for.
const MAX_PITCH: f32 = 25.0 * PI / 180.0;
const MAX_ROLL: f32 = 60.0 * PI / 180.0;
/// How fast the attitude that is flown goes to the one that the mouse asks for, so that a
/// jerk of the mouse is a brisk but whole movement, in rad/s: pitch and roll.
const PITCH_RATE: f32 = 0.7;
const ROLL_RATE: f32 = 1.2;
/// The error of attitude that the cyclic answers at most, and that of the pitch that it
/// learns from: more would be kept and overshoot at the end of a large movement.
const MOST_ERROR: f32 = 25.0 * PI / 180.0;
const LEARNED_PITCH_ERROR: f32 = 6.0 * PI / 180.0;
/// The cyclic, in inches of stick for each radian, rad/s and radian-second.
const PITCH_GAINS: (f32, f32, f32) = (18.0, 11.0, 7.0);
const ROLL_GAINS: (f32, f32, f32) = (6.0, 2.5, 3.0);

/// The climb that W asks for, more than the engine can give, in m/s.
const CLIMB_M_S: f32 = 15.0;
/// The descent that S asks for, at low speed and at speed: a fast descent at low speed
/// falls into the rotor's own wake.
const DESCENT_M_S: (f32, f32) = (4.0, 10.0);
const DESCENT_SPEEDS_M_S: (f32, f32) = (10.0, 25.0);
/// The collective lever for each m/s of climb that is wanting, and for each m/s² that the
/// climb already changes by.
const CLIMB_GAINS: (f32, f32) = (0.05, 0.05);
/// The most that the assist lowers and raises the lever in a second. Dropped faster, the
/// torque goes so suddenly that the helicopter lurches.
const ASSIST_LEVER_RATES: (f32, f32) = (-0.2, 0.45);
/// Once W and S are let go, the height is taken where the climb has slowed to this.
const SETTLED_M_S: f32 = 1.0;
/// The assist pulls more gently as the torque that the rotors ask for nears 100 %, over
/// this part of it, and eases the lever down past it, at this rate for each 100 % too
/// much.
const TORQUE_MARGIN: f32 = 0.1;
const TORQUE_EASE: f32 = 1.5;
/// A height that is held keeps the skids this far over the ground.
const LEAST_HEIGHT_M: f32 = 1.5;

/// The turn that A and D ask for at low speed, in rad/s, and the bank that a turn at
/// speed may take.
const YAW_RATE: f32 = 1.05;
const TURN_BANK: f32 = 45.0 * PI / 180.0;
/// Below the first speed the pedals turn the helicopter where it is, above the second the
/// turn is flown: banked, the nose into the wind, in m/s.
const COORDINATE_M_S: (f32, f32) = (8.0, 20.0);
/// The pedals, in inches for each rad/s and radian-second.
const YAW_GAINS: (f32, f32) = (4.0, 4.0);
/// The turn, in rad/s, for each radian off the heading that is held.
const HEADING_GAIN: f32 = 1.5;
/// The pedals, in inches for each radian of slip.
const SLIP_GAIN: f32 = 7.0;
/// Once the key is let go, the turn is stopped this many seconds of it further.
const STOP_SECONDS: f32 = 0.6;
/// How fast the feet move, in inches per second.
const PEDAL_RATE: f32 = 12.0;
/// Without the assist, how far a pedal key moves the pedals, in inches.
const RAW_PEDAL_IN: f32 = 2.0;

/// The attitude that stops the helicopter, in radians for each m/s, and the most of it.
const BRAKE_GAIN: f32 = 0.035;
const BRAKE_MOST: f32 = 0.3;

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
    /// The height of the center of mass in the world, that of the skids over what is
    /// under them, and the speed up.
    pub altitude: f32,
    pub height: f32,
    pub climb: f32,
    /// The weight that the skids bear, as a part of the whole.
    pub on_skids: f32,
    /// The pedal that cancels the torque of the engine now.
    pub torque_pedal: f32,
    /// What turning the rotors takes, which the torque gauge is about to show, as a part
    /// of what the transmission is rated for.
    pub torque: f32,
}

#[derive(Clone, Copy, Default)]
pub struct Pilot {
    lever: f32,
    /// The stick under the hand when it is the mouse itself: to the right and back.
    stick: Vec2,
    idle: f32,
    /// The attitude that the mouse asks for and the one that is flown, from that of the
    /// hover: roll and pitch.
    asked: Vec2,
    flown: Vec2,
    /// The bank of the turn that A and D ask for.
    bank: f32,
    /// What the hands and the feet have learned to add.
    integral: Vec2,
    yaw_integral: f32,
    heading: f32,
    pedal: f32,
    /// The altitude that is held, while neither W nor S is.
    hold: Option<f32>,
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
            integral: Vec2::new(hover.sticks.lat, hover.sticks.long),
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
            // Only the stops of the attitude limit it, not where the helicopter is now: a
            // movement and its opposite come back to where they started.
            let turned = controls.stick * (controls.sensitivity * ATTITUDE_PER_PIXEL);
            let most = Vec2::new(MAX_ROLL, MAX_PITCH);
            self.asked = (self.asked + turned).clamp(-most, most);
        }
    }

    /// Where the controls are after `seconds` of physics.
    pub fn step(&mut self, seconds: f32, controls: &Controls, felt: &Felt) -> Sticks {
        // Light on the skids, the pilot flies; with the weight on them, the pilot rests.
        if !self.flying && felt.on_skids < 0.35 {
            self.flying = true;
            self.heading = felt.heading;
            self.hold = None;
        } else if self.flying && felt.on_skids > 0.6 {
            self.flying = false;
            self.stick = Vec2::ZERO;
        }
        if !self.flying {
            self.asked = Vec2::ZERO;
            self.flown = Vec2::ZERO;
            self.bank = 0.0;
            self.integral = Vec2::new(self.hover.sticks.lat, self.hover.sticks.long);
            self.yaw_integral = 0.0;
        }
        self.work_collective(seconds, controls, felt);
        let turn = self.turn(seconds, controls, felt);
        let (lat, long) = if controls.assist && self.flying {
            self.hold_attitude(seconds, controls, felt)
        } else {
            let rest = self.hover.sticks;
            (
                rest.lat + shaped(self.stick.x) * spec::STICK_LAT_IN,
                rest.long - shaped(self.stick.y) * spec::STICK_LONG_IN,
            )
        };
        let pedal = self.feet(seconds, controls, felt, turn);
        let reach = (PEDAL_RATE * seconds).max(0.0);
        self.pedal = (self.pedal + (pedal - self.pedal).clamp(-reach, reach))
            .clamp(spec::PEDAL_STOPS_IN.0, spec::PEDAL_STOPS_IN.1);
        Sticks {
            collective: self.lever * spec::COLLECTIVE_TRAVEL_IN,
            long: long.clamp(-spec::STICK_LONG_IN, spec::STICK_LONG_IN),
            lat: lat.clamp(-spec::STICK_LAT_IN, spec::STICK_LAT_IN),
            pedal: self.pedal,
        }
    }

    fn work_collective(&mut self, seconds: f32, controls: &Controls, felt: &Felt) {
        let key = controls.collective.clamp(-1.0, 1.0);
        let gained = (felt.climb - self.climb) / seconds;
        self.climb = felt.climb;
        self.gaining += (gained - self.gaining) * (seconds / 0.1).min(1.0);

        let rate = if !controls.assist {
            key * LEVER_RATE
        } else if !self.flying {
            // On the ground the lever is the player's. Left alone it settles.
            if key != 0.0 {
                key * LEVER_RATE
            } else {
                -0.2
            }
        } else {
            let speed = felt.ahead.hypot(felt.sideways);
            let (slow, fast) = DESCENT_M_S;
            // Near the ground, slow enough to land on.
            let descent = (slow + (fast - slow) * ramp(speed, DESCENT_SPEEDS_M_S))
                .min(0.6 + 0.35 * felt.height.max(0.0));
            let wanted = if key != 0.0 {
                self.hold = None;
                if key > 0.0 {
                    key * CLIMB_M_S
                } else {
                    key * descent
                }
            } else {
                if self.hold.is_none() && felt.climb.abs() < SETTLED_M_S {
                    let ground = felt.altitude - felt.height;
                    self.hold = Some(felt.altitude.max(ground + LEAST_HEIGHT_M));
                }
                self.hold.map_or(0.0, |held| {
                    (0.6 * (held - felt.altitude)).clamp(-descent, 3.0)
                })
            };
            let (per_speed, per_gain) = CLIMB_GAINS;
            let (down, up) = ASSIST_LEVER_RATES;
            let mut rate =
                (per_speed * (wanted - felt.climb) - per_gain * self.gaining).clamp(down, up);
            if rate > 0.0 {
                rate *= ((1.0 - felt.torque) / TORQUE_MARGIN).clamp(0.0, 1.0);
            }
            if felt.torque > 1.0 {
                rate = rate.min((1.0 - felt.torque) * TORQUE_EASE);
            }
            rate
        };
        self.lever = (self.lever + rate * seconds).clamp(0.0, 1.0);
    }

    /// The rate of turn that A and D ask for, after banking into it at speed.
    fn turn(&mut self, seconds: f32, controls: &Controls, felt: &Felt) -> f32 {
        let key = controls.pedals.clamp(-1.0, 1.0);
        // As fast as the bank of a turn allows at this speed.
        let most = (9.81 * TURN_BANK.tan() / felt.ahead.max(1.0)).min(YAW_RATE);
        let turn = key * most;
        let bank = (felt.ahead.max(0.0) * turn / 9.81).atan() * ramp(felt.ahead, COORDINATE_M_S);
        let reach = ROLL_RATE * seconds;
        self.bank += (bank - self.bank).clamp(-reach, reach);
        turn
    }

    /// The cyclic that brings the helicopter to the attitude that the mouse left.
    fn hold_attitude(&mut self, seconds: f32, controls: &Controls, felt: &Felt) -> (f32, f32) {
        if controls.stop {
            // Against the speed: nose up to slow down, banked away from a slide.
            self.asked = (Vec2::new(-felt.sideways, felt.ahead) * BRAKE_GAIN)
                .clamp(Vec2::splat(-BRAKE_MOST), Vec2::splat(BRAKE_MOST));
        }
        let reach = Vec2::new(ROLL_RATE, PITCH_RATE) * seconds;
        self.flown += (self.asked - self.flown).clamp(-reach, reach);
        if controls.stop {
            // Once let go, it stays level.
            self.asked = Vec2::ZERO;
        }
        // The bank of the hover, which holds against the tail rotor, fades with speed.
        let slow = 1.0 - ramp(felt.ahead.abs(), (5.0, 25.0));
        let base = Vec2::new(self.hover.roll * slow + self.bank, self.hover.pitch);
        let most = Vec2::new(MAX_ROLL, MAX_PITCH);
        let target = (base + self.flown).clamp(-most, most);
        let off = (target - Vec2::new(felt.roll, felt.pitch))
            .clamp(Vec2::splat(-MOST_ERROR), Vec2::splat(MOST_ERROR));
        let learned = off.y.clamp(-LEARNED_PITCH_ERROR, LEARNED_PITCH_ERROR);
        let lat_travel = spec::STICK_LAT_IN;
        let long_travel = spec::STICK_LONG_IN;
        self.integral.x =
            (self.integral.x + ROLL_GAINS.2 * off.x * seconds).clamp(-lat_travel, lat_travel);
        // The stick forward lowers the nose.
        self.integral.y =
            (self.integral.y - PITCH_GAINS.2 * learned * seconds).clamp(-long_travel, long_travel);
        let lat = self.integral.x + ROLL_GAINS.0 * off.x - ROLL_GAINS.1 * felt.rates.x;
        // In a banked turn the nose comes up all the time, which is not to be damped.
        let speed = felt.ahead.max(COORDINATE_M_S.0);
        let turning = 9.81 * felt.roll.clamp(-1.0, 1.0).tan() / speed * felt.roll.sin();
        let turning = turning * ramp(felt.ahead, COORDINATE_M_S);
        let long =
            self.integral.y - PITCH_GAINS.0 * off.y + PITCH_GAINS.1 * (felt.rates.y - turning);
        (lat, long)
    }

    /// Where the feet want the pedals. `turn` is the rate that A and D ask for.
    fn feet(&mut self, seconds: f32, controls: &Controls, felt: &Felt, turn: f32) -> f32 {
        let key = controls.pedals.clamp(-1.0, 1.0);
        let r = felt.rates.z;
        if !controls.assist {
            return self.hover.sticks.pedal + key * RAW_PEDAL_IN;
        }
        if !self.flying {
            self.heading = felt.heading;
            return felt.torque_pedal + key * RAW_PEDAL_IN;
        }
        let flown = ramp(felt.ahead, COORDINATE_M_S);
        // In a turn the nose goes round with the bank.
        let speed = felt.ahead.max(COORDINATE_M_S.0);
        let banked = 9.81 * felt.roll.clamp(-1.0, 1.0).tan() / speed;
        let wanted = if key != 0.0 {
            self.heading = felt.heading + STOP_SECONDS * r;
            turn
        } else {
            if flown >= 1.0 {
                self.heading = felt.heading;
            }
            let off = wrap(self.heading - felt.heading).clamp(-0.5, 0.5);
            self.heading = wrap(felt.heading + off);
            HEADING_GAIN * off * (1.0 - flown) + banked * flown
        };
        let (per_rate, per_radian) = YAW_GAINS;
        self.yaw_integral =
            (self.yaw_integral + per_radian * (wanted - r) * seconds).clamp(-1.5, 1.5);
        let slip = SLIP_GAIN * (felt.sideways / speed) * flown;
        felt.torque_pedal + per_rate * (wanted - r) + self.yaw_integral + slip
    }

    /// The collective lever, from 0 to 1.
    pub fn lever(&self) -> f32 {
        self.lever
    }
}
