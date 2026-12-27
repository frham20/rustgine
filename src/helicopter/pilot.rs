//! What the hands and the feet of the pilot do with the keys and the mouse.
//!
//! Each works one control, and nothing else does:
//!
//! - W and S move the collective lever, which stays where it is left;
//! - A and D push the pedals, which come back to where they hold a hover;
//! - the mouse moves the cyclic, which leans the main rotor.
//!
//! Nothing here looks at what the helicopter does. It is for the player to correct, and
//! a helicopter flown past what it can do is lost.

use super::spec;
use glam::Vec2;

/// The pixels of the mouse from the middle of the stick to its stop, at sensitivity 1.
pub const STICK_PIXELS: f32 = 1200.0;
/// The mouse is left alone after this long.
const IDLE_SECONDS: f32 = 0.15;

/// How fast W and S move the lever as they are pressed, then held, a part of its travel a
/// second, and how long that takes: a tap is a small correction.
const LEVER_RATES: (f32, f32) = (0.08, 0.22);
const LEVER_SECONDS: f32 = 0.6;

/// How far a key pushes the pedals, in inches, and how fast, in inches per second.
const PEDAL_IN: f32 = 1.4;
const PEDAL_RATE: f32 = 8.0;

/// What the keys and the mouse say in a frame, and how the pilot takes it.
#[derive(Clone, Copy)]
pub struct Controls {
    /// 1 to raise the lever, -1 to lower it.
    pub collective: f32,
    /// -1 to turn left, 1 to turn right.
    pub pedals: f32,
    /// How far the stick is moved, in pixels: to the right, and back.
    pub stick: Vec2,
    pub sensitivity: f32,
    /// How fast the stick goes back to the middle once the mouse stops, a part of what is
    /// left per second.
    pub centering: f32,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            collective: 0.0,
            pedals: 0.0,
            stick: Vec2::ZERO,
            sensitivity: 1.0,
            centering: 0.0,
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

#[derive(Clone, Copy, Default)]
pub struct Pilot {
    /// Where the controls hold a hover.
    rest: Sticks,
    lever: f32,
    /// How long W or S has been held.
    held: f32,
    /// The stick from where it holds a hover, to the right and back: 1 is at its stop.
    stick: Vec2,
    /// How long the mouse has been left alone.
    idle: f32,
    /// The pedals from where they hold a hover, in inches.
    pedal: f32,
}

impl Pilot {
    /// A pilot who holds the collective at `lever` (0 to 1), and the rest at `rest`.
    pub fn new(rest: Sticks, lever: f32) -> Self {
        Self {
            rest,
            lever,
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
    }

    /// Where the controls are after `seconds` of physics.
    pub fn step(&mut self, seconds: f32, controls: &Controls) -> Sticks {
        let key = controls.collective.clamp(-1.0, 1.0);
        self.held = if key == 0.0 { 0.0 } else { self.held + seconds };
        let (tapped, held) = LEVER_RATES;
        let rate = tapped + (held - tapped) * (self.held / LEVER_SECONDS).min(1.0);
        self.lever = (self.lever + key * rate * seconds).clamp(0.0, 1.0);

        let reach = PEDAL_RATE * seconds;
        let pushed = controls.pedals.clamp(-1.0, 1.0) * PEDAL_IN;
        self.pedal += (pushed - self.pedal).clamp(-reach, reach);

        let (left, right) = spec::PEDAL_STOPS_IN;
        let (long, lat) = (spec::STICK_LONG_IN, spec::STICK_LAT_IN);
        Sticks {
            collective: self.lever * spec::COLLECTIVE_TRAVEL_IN,
            long: (self.rest.long - self.stick.y * long).clamp(-long, long),
            lat: (self.rest.lat + self.stick.x * lat).clamp(-lat, lat),
            pedal: (self.rest.pedal + self.pedal).clamp(left, right),
        }
    }

    /// The collective lever, from 0 to 1.
    pub fn lever(&self) -> f32 {
        self.lever
    }

    /// The stick from where it holds a hover, to the right and back: 1 is at its stop.
    pub fn stick(&self) -> Vec2 {
        self.stick
    }
}
