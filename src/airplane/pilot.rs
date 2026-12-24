//! What the hands and the feet do with the keys and the mouse: a throttle lever that
//! stays where it is left, pedals that a key pushes and that come back, and a stick that
//! the mouse moves and that goes back to the middle once the mouse is left alone.

use super::aero::Surfaces;
use glam::Vec2;

/// The pixels of the mouse from the middle of the stick to its stop, at sensitivity 1.
const STICK_PIXELS: f32 = 350.0;
/// The mouse is left alone after this long.
const IDLE_SECONDS: f32 = 0.15;
/// The throttle goes from closed to open in about two seconds.
const THROTTLE_RATE: f32 = 0.5;
/// A held pedal goes to its stop, and a free one comes back, in these many seconds.
const PEDAL_SECONDS: f32 = 0.5;
const RETURN_SECONDS: f32 = 0.3;

/// What the keys and the mouse say in a frame, and how the pilot takes it.
#[derive(Clone, Copy)]
pub struct Controls {
    /// 1 to open the throttle, -1 to close it.
    pub throttle: f32,
    /// -1 for the left pedal, 1 for the right one.
    pub pedals: f32,
    /// How far the mouse moved, in pixels: to the right, and toward the player.
    pub mouse: Vec2,
    pub sensitivity: f32,
    /// How fast the stick goes back to the middle, a part of what is left per second.
    pub centering: f32,
    /// The mouse pushed away raises the nose.
    pub inverted: bool,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            throttle: 0.0,
            pedals: 0.0,
            mouse: Vec2::ZERO,
            sensitivity: 1.0,
            centering: 1.5,
            inverted: false,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Pilot {
    throttle: f32,
    pedals: f32,
    /// To the right and back, each from -1 to 1.
    stick: Vec2,
    /// Seconds since the mouse last moved.
    idle: f32,
}

impl Pilot {
    pub fn new(throttle: f32) -> Self {
        Self {
            throttle,
            ..Self::default()
        }
    }

    pub fn update(&mut self, seconds: f32, controls: Controls) {
        let lever = controls.throttle * THROTTLE_RATE * seconds;
        self.throttle = (self.throttle + lever).clamp(0.0, 1.0);
        let wanted = controls.pedals.clamp(-1.0, 1.0);
        let back = wanted.abs() < self.pedals.abs() || wanted * self.pedals < 0.0;
        let step = seconds / if back { RETURN_SECONDS } else { PEDAL_SECONDS };
        self.pedals += (wanted - self.pedals).clamp(-step, step);

        if controls.mouse == Vec2::ZERO {
            self.idle += seconds;
        } else {
            self.idle = 0.0;
        }
        if self.idle > IDLE_SECONDS {
            self.stick *= (-controls.centering * seconds).exp();
        }
        let mut moved = controls.mouse * (controls.sensitivity / STICK_PIXELS);
        if controls.inverted {
            moved.y = -moved.y;
        }
        self.stick = (self.stick + moved).clamp(Vec2::splat(-1.0), Vec2::ONE);
    }

    pub fn throttle(&self) -> f32 {
        self.throttle
    }

    /// What it asks of the control surfaces, besides the trim.
    pub fn surfaces(&self) -> Surfaces {
        // Fine near the middle, all of it at the stops.
        let shaped = |x: f32| 0.5 * x + 0.5 * x * x * x;
        Surfaces {
            roll: shaped(self.stick.x),
            pitch: shaped(self.stick.y),
            yaw: self.pedals,
        }
    }
}
