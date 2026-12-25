//! The engine, the gearbox and the brakes: what the keys do to the wheels.

use super::{spec, stability::Help, Controls, Tuning};
use std::f32::consts::PI;

/// The time that a pedal takes to go all the way down.
const THROTTLE_SECONDS: f32 = 0.25;
const BRAKE_SECONDS: f32 = 0.12;
/// Under this speed the vehicle counts as stopped, to change its direction.
const STOPPED: f32 = 0.8;
/// The engine does not push while the gears change, and they do not change more often
/// than this.
const SHIFT_SECONDS: f32 = 0.12;
const BETWEEN_SHIFTS: f32 = 0.5;
/// The speeds of the engine that change the gear, with the pedal up and down.
const UPSHIFT_RPM: [f32; 2] = [2_200.0, 6_200.0];
const DOWNSHIFT_RPM: [f32; 2] = [1_500.0, 4_000.0];
/// The brakes let a wheel turn that is about to lock, above this speed.
const ANTILOCK_SLIP: f32 = 0.15;
const ANTILOCK_SPEED: f32 = 2.0;
/// The engine lets go of a wheel that turns too fast for the ground: the part of the speed
/// that it may gain on it, more in m/s, and the same over which its torque goes away.
const TRACTION_SLIP: [f32; 2] = [0.12, 0.3];
const TRACTION_FADE: [f32; 2] = [0.10, 0.5];

pub struct Drivetrain {
    throttle: f32,
    brake: f32,
    /// From 0.
    gear: usize,
    reverse: bool,
    /// The brake was let go since the vehicle stopped: pressed again, it backs up.
    may_reverse: bool,
    since_shift: f32,
}

impl Default for Drivetrain {
    fn default() -> Self {
        Self {
            throttle: 0.0,
            brake: 0.0,
            gear: 0,
            reverse: false,
            may_reverse: false,
            since_shift: BETWEEN_SHIFTS,
        }
    }
}

/// What a step does to each wheel, in the order of the vehicle.
pub struct Power {
    /// Turns the wheel forward.
    pub drive: [f32; 4],
    /// Slows the wheel, whichever way it turns.
    pub brake: [f32; 4],
    /// Of a wheel, with its part of what turns with it.
    pub inertia: f32,
}

fn mix([a, b]: [f32; 2], t: f32) -> f32 {
    a + (b - a) * t
}

fn full_torque(rpm: f32) -> f32 {
    let table = spec::ENGINE_TORQUE;
    let after = table.iter().position(|&(at, _)| rpm < at);
    match after {
        Some(0) => table[0].1,
        Some(i) => {
            let ((r0, t0), (r1, t1)) = (table[i - 1], table[i]);
            mix([t0, t1], (rpm - r0) / (r1 - r0))
        }
        None => 0.0,
    }
}

impl Drivetrain {
    pub fn name(&self) -> String {
        if self.reverse {
            "R".into()
        } else {
            (self.gear + 1).to_string()
        }
    }

    /// Whether both pedals are all the way up.
    pub fn released(&self) -> bool {
        self.throttle == 0.0 && self.brake == 0.0
    }

    /// Whether the driver wants to go and to stop, once the direction is chosen.
    fn pedals(&mut self, controls: Controls, speed: f32) -> (bool, bool) {
        let Controls {
            accelerate, brake, ..
        } = controls;
        if self.reverse {
            if accelerate && speed > -STOPPED {
                self.reverse = false;
            }
        } else {
            if !brake {
                self.may_reverse = speed < STOPPED;
            } else if self.may_reverse && !accelerate {
                self.reverse = true;
                self.may_reverse = false;
            }
        }
        if self.reverse {
            (brake, accelerate)
        } else {
            (accelerate, brake)
        }
    }

    fn shift(&mut self, shaft_rpm: f32) {
        if self.reverse || self.since_shift < BETWEEN_SHIFTS {
            return;
        }
        let rpm = |gear: usize| shaft_rpm * spec::GEARS[gear];
        let next = if self.gear + 1 < spec::GEARS.len()
            && rpm(self.gear) > mix(UPSHIFT_RPM, self.throttle)
        {
            self.gear + 1
        } else if self.gear > 0 && rpm(self.gear - 1) < mix(DOWNSHIFT_RPM, self.throttle) {
            self.gear - 1
        } else {
            return;
        };
        self.gear = next;
        self.since_shift = 0.0;
    }

    /// `speed` is that of the vehicle, forward, and `spins` those of the wheels. `help` is
    /// what the stability control wants.
    pub fn step(
        &mut self,
        controls: Controls,
        help: &Help,
        tuning: &Tuning,
        speed: f32,
        spins: [f32; 4],
        seconds: f32,
    ) -> Power {
        let (go, stop) = self.pedals(controls, speed);
        let press = |pedal: &mut f32, down: bool, time: f32| {
            let step = seconds / time;
            *pedal += (f32::from(u8::from(down)) - *pedal).clamp(-step, step);
        };
        press(&mut self.throttle, go, THROTTLE_SECONDS);
        press(&mut self.brake, stop, BRAKE_SECONDS);
        self.since_shift += seconds;

        let front = 0.5 * (spins[0] + spins[1]);
        let rear = 0.5 * (spins[2] + spins[3]);
        // The handbrake lets go of the rear shaft, or it would stop the front wheels too.
        let coupled = !controls.handbrake;
        let turning = if coupled { 0.5 * (front + rear) } else { front };
        let way = if self.reverse { -1.0 } else { 1.0 };
        // Rolling the other way, the converter slips and the engine starts from its stall.
        let shaft_rpm = (turning * way).max(0.0) * spec::AXLE_RATIO * 30.0 / PI;
        self.shift(shaft_rpm);
        let (ratio, top) = if self.reverse {
            (spec::REVERSE_GEAR, spec::TOP_REVERSE_SPEED)
        } else {
            (spec::GEARS[self.gear], tuning.top_speed)
        };
        // Below the speed at which the converter stalls, the engine slips ahead.
        let driven_rpm = shaft_rpm * ratio;
        let rpm = driven_rpm.max(mix([spec::IDLE_RPM, spec::STALL_RPM], self.throttle));
        let gain = 1.0 + spec::CONVERTER_GAIN * (1.0 - driven_rpm / rpm);
        let total = ratio * spec::AXLE_RATIO;
        let pushes = self.since_shift >= SHIFT_SECONDS && speed * way < top;
        let engine = if pushes {
            let torque = full_torque(rpm) * tuning.engine * self.throttle * help.engine;
            torque * gain * total * spec::EFFICIENCY * way
        } else {
            0.0
        };
        let held = spec::ENGINE_BRAKE * (driven_rpm / 3_000.0) * (1.0 - self.throttle) * total;

        let across = if coupled {
            spec::TRANSFER_COUPLING * (rear - front)
        } else {
            0.0
        };
        let mut power = Power {
            drive: [0.0; 4],
            brake: [0.0; 4],
            inertia: spec::WHEEL_INERTIA + 0.25 * spec::SHAFT_INERTIA * total * total,
        };
        for (i, &spin) in spins.iter().enumerate() {
            let is_front = i < 2;
            let (mean, shared, brake) = if is_front {
                (front, across, spec::FRONT_BRAKE)
            } else {
                (rear, -across, spec::REAR_BRAKE)
            };
            let connected = is_front || coupled;
            let part = if connected { 0.25 } else { 0.0 };
            let faster = (spin * spec::TIRE_RADIUS_M - speed) * way;
            let [free, fade] =
                [TRACTION_SLIP, TRACTION_FADE].map(|[part, more]| part * speed.abs() + more);
            let traction = (1.0 - (faster - free) / fade).clamp(0.0, 1.0);
            power.drive[i] =
                part * engine * traction + shared + spec::AXLE_COUPLING * (mean - spin);
            let slip = (speed.abs() - spin.abs() * spec::TIRE_RADIUS_M) / speed.abs().max(1e-3);
            let locking = speed.abs() > ANTILOCK_SPEED && slip > ANTILOCK_SLIP;
            let pressed = if locking {
                0.0
            } else {
                help.brake[i].max(self.brake * brake * tuning.brakes)
            };
            let hand = if controls.handbrake && !is_front {
                spec::HANDBRAKE
            } else {
                0.0
            };
            power.brake[i] = pressed + hand + part * held;
        }
        power
    }
}
