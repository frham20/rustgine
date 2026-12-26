//! What the hands and the feet do with the keys and the mouse.
//!
//! A Huey has no stabilization but its bar: left alone it wanders off, and its pilot
//! corrects all the time without thinking of it. A mouse gives no feel of the stick, so
//! by default the **hands** do that part: the mouse tilts the helicopter as in
//! Battlefield, and the cyclic is worked within its travel to hold the attitude that the
//! mouse left, and the collective is not pulled past what the transmission is rated for.
//! The **feet** likewise cancel the torque and hold the heading, or keep the nose into
//! the wind at speed. Nothing else moves the helicopter than its controls. With the hands
//! or the feet off, the mouse or the keys are the controls themselves, without limit.

use super::spec;
use glam::Vec2;
use std::f32::consts::{PI, TAU};

/// The collective goes from down to up in about three seconds.
const LEVER_RATE: f32 = 0.33;
/// The part of that rate at which the hands pull past the collective of a hover.
const ABOVE_HOVER: f32 = 0.3;
/// The hands pull more gently as the torque that the rotors ask for nears 100 %, over
/// this part of it, and ease the lever down past it, at this rate for each 100 % too much.
const TORQUE_MARGIN: f32 = 0.25;
const TORQUE_EASE: f32 = 1.5;
/// The pixels of the mouse from the middle of the stick to its stop, at sensitivity 1.
const STICK_PIXELS: f32 = 350.0;
/// The mouse is left alone after this long.
const IDLE_SECONDS: f32 = 0.15;
/// The turn of the helicopter for each pixel of the mouse, at sensitivity 1.
const ATTITUDE_PER_PIXEL: f32 = 0.12 * PI / 180.0;
/// The most that the hands ask for, and how far ahead of the helicopter.
const MAX_PITCH: f32 = 40.0 * PI / 180.0;
const MAX_ROLL: f32 = 60.0 * PI / 180.0;
const MAX_LEAD: f32 = 20.0 * PI / 180.0;
/// The hands, in inches of stick for each radian, rad/s and radian-second.
const PITCH_GAINS: (f32, f32, f32) = (18.0, 11.0, 7.0);
const ROLL_GAINS: (f32, f32, f32) = (6.0, 2.5, 3.0);
/// The feet, in inches of pedal.
const HEADING_GAINS: (f32, f32) = (3.0, 4.0);
const SLIP_GAIN: f32 = 7.0;
/// A held pedal key moves the pedals this far from where they cancel the torque, which
/// turns a hover at up to some 60° a second.
const PEDAL_KEY_IN: f32 = 1.2;
/// Once the key is let go, the feet stop the turn this many seconds of it further.
const PEDAL_STOP_SECONDS: f32 = 0.8;
/// How fast the feet move, in inches per second.
const PEDAL_RATE: f32 = 9.0;
/// Below the first speed the feet hold the heading, above the second they keep the nose
/// into the wind, in m/s.
const COORDINATE_M_S: (f32, f32) = (10.0, 22.0);

/// What the keys and the mouse say in a frame, and how the pilot takes it.
#[derive(Clone, Copy)]
pub struct Controls {
    /// 1 to raise the collective, -1 to lower it.
    pub collective: f32,
    /// -1 for the left pedal, 1 for the right one.
    pub pedals: f32,
    /// How far the stick is asked to move, in pixels: to the right, and back.
    pub stick: Vec2,
    pub sensitivity: f32,
    /// With the hands off: how fast the stick goes back to the middle once the mouse
    /// stops, a part of what is left per second.
    pub centering: f32,
    pub hands: bool,
    pub feet: bool,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            collective: 0.0,
            pedals: 0.0,
            stick: Vec2::ZERO,
            sensitivity: 1.0,
            centering: 1.5,
            hands: true,
            feet: true,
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
    /// What the hands hold, from the attitude of the hover.
    wanted: Vec2,
    /// What the hands and the feet have learned to add.
    integral: Vec2,
    heading: f32,
    pedal: f32,
    /// The torque, as last felt.
    torque: f32,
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

    /// Takes what the keys and the mouse did in a frame of `seconds`.
    pub fn take(&mut self, seconds: f32, controls: &Controls) {
        let mut lever = controls.collective * LEVER_RATE * seconds;
        if controls.hands && lever > 0.0 {
            // Past the hover, more gently, so that the torque can be followed.
            if self.lever > self.hover.sticks.collective / spec::COLLECTIVE_TRAVEL_IN {
                lever *= ABOVE_HOVER;
            }
            lever *= ((1.0 - self.torque) / TORQUE_MARGIN).clamp(0.0, 1.0);
        }
        self.lever = (self.lever + lever).clamp(0.0, 1.0);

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
        if controls.hands && self.flying {
            self.wanted += controls.stick * (controls.sensitivity * ATTITUDE_PER_PIXEL);
        }
    }

    /// Where the controls are after `seconds` of physics.
    pub fn step(&mut self, seconds: f32, controls: &Controls, felt: &Felt) -> Sticks {
        self.torque = felt.torque;
        if controls.hands && felt.torque > 1.0 {
            let ease = (felt.torque - 1.0) * TORQUE_EASE;
            self.lever = (self.lever - ease * seconds).max(0.0);
        }
        // Light on the skids, the pilot flies; with the weight on them, the pilot rests.
        if !self.flying && felt.on_skids < 0.35 {
            self.flying = true;
            self.wanted = Vec2::ZERO;
            self.heading = felt.heading;
        } else if self.flying && felt.on_skids > 0.6 {
            self.flying = false;
            self.wanted = Vec2::ZERO;
            self.stick = Vec2::ZERO;
        }
        if !self.flying {
            self.integral = Vec2::new(self.hover.sticks.lat, self.hover.sticks.long);
        }
        let (lat, long) = if controls.hands && self.flying {
            self.hold(seconds, felt)
        } else {
            let rest = self.hover.sticks;
            (
                rest.lat + shaped(self.stick.x) * spec::STICK_LAT_IN,
                rest.long - shaped(self.stick.y) * spec::STICK_LONG_IN,
            )
        };
        let pedal = self.feet(controls, felt);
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

    /// The cyclic that brings the helicopter to the attitude that the mouse left.
    fn hold(&mut self, seconds: f32, felt: &Felt) -> (f32, f32) {
        // The bank of the hover, which holds against the tail rotor, fades with speed.
        let slow = 1.0 - ((felt.ahead.abs() - 5.0) / 20.0).clamp(0.0, 1.0);
        let base = Vec2::new(self.hover.roll * slow, self.hover.pitch);
        let now = Vec2::new(felt.roll, felt.pitch);
        let most = Vec2::new(MAX_ROLL, MAX_PITCH);
        // Not far ahead of the helicopter, which cannot turn faster than it does.
        let asked = (base + self.wanted).clamp(-most, most);
        let asked = asked.clamp(now - Vec2::splat(MAX_LEAD), now + Vec2::splat(MAX_LEAD));
        self.wanted = asked - base;
        let off = asked - now;
        let lat_travel = spec::STICK_LAT_IN;
        let long_travel = spec::STICK_LONG_IN;
        self.integral.x =
            (self.integral.x + ROLL_GAINS.2 * off.x * seconds).clamp(-lat_travel, lat_travel);
        // The stick forward lowers the nose.
        self.integral.y =
            (self.integral.y - PITCH_GAINS.2 * off.y * seconds).clamp(-long_travel, long_travel);
        let lat = self.integral.x + ROLL_GAINS.0 * off.x - ROLL_GAINS.1 * felt.rates.x;
        let long = self.integral.y - PITCH_GAINS.0 * off.y + PITCH_GAINS.1 * felt.rates.y;
        (lat, long)
    }

    /// Where the feet want the pedals.
    fn feet(&mut self, controls: &Controls, felt: &Felt) -> f32 {
        let key = controls.pedals.clamp(-1.0, 1.0);
        let r = felt.rates.z;
        if !controls.feet {
            let rest = self.hover.sticks.pedal;
            let stop = if key < 0.0 {
                spec::PEDAL_STOPS_IN.0
            } else {
                spec::PEDAL_STOPS_IN.1
            };
            return rest + (stop - rest) * key.abs();
        }
        // The heading that the feet hold is the one that they are left with.
        if key != 0.0 || !self.flying {
            self.heading = felt.heading + PEDAL_STOP_SECONDS * r;
            return felt.torque_pedal + key * PEDAL_KEY_IN;
        }
        let (slow, fast) = COORDINATE_M_S;
        let coordinated = ((felt.ahead - slow) / (fast - slow)).clamp(0.0, 1.0);
        if coordinated >= 1.0 {
            self.heading = felt.heading;
        }
        // A stronger foot than a touch: the error stays small.
        let off = wrap(self.heading - felt.heading).clamp(-0.5, 0.5);
        self.heading = wrap(felt.heading + off);
        let hold = HEADING_GAINS.0 * off - HEADING_GAINS.1 * r;
        // In a turn the nose goes round with the bank; the slip is what is left to cancel.
        let speed = felt.ahead.max(slow);
        let turn = 9.81 * felt.roll.clamp(-1.0, 1.0).tan() / speed;
        let slip = SLIP_GAIN * (felt.sideways / speed) - HEADING_GAINS.1 * (r - turn);
        felt.torque_pedal + hold + (slip - hold) * coordinated
    }

    /// The collective lever, from 0 to 1.
    pub fn lever(&self) -> f32 {
        self.lever
    }
}
