//! The Huey that Play flies, as an arcade helicopter: the mouse tilts it, the tilt moves
//! it, W and S set its power, which only makes it climb or sink, and A and D turn its
//! tail. Nothing couples one of these with another.
//!
//! Metres, seconds and radians. In the space of the fuselage the origin is the center of
//! mass, -Z is forward, +X is right and +Y is up. No Direct3D.

pub mod chase;
pub mod looks;
pub mod rig;
pub mod spec;

use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// The physics step, in seconds.
const STEP: f32 = 1.0 / 240.0;
/// The most time that a slow frame makes the physics catch up with.
const MAX_CATCH_UP: f32 = 0.1;
const GRAVITY_M_S2: f32 = 9.81;
const DEGREE: f32 = PI / 180.0;

/// The tilt for each count of the mouse, at sensitivity 1.
const TILT_PER_COUNT: f32 = 0.06 * DEGREE;
/// The most roll and the most pitch: it cannot be flipped.
const MOST_TILT: Vec2 = Vec2::new(45.0 * DEGREE, 30.0 * DEGREE);
/// A tilt under this does not move it, so that it can be held in one place by hand.
const LEVEL: f32 = 1.5 * DEGREE;
/// How soon the fuselage takes the tilt that the mouse gives, and the turn of the tail,
/// in seconds.
const TILT_SECONDS: f32 = 0.15;
const YAW_SECONDS: f32 = 0.15;
/// The turn with A or D held, in rad/s.
const YAW_RATE: f32 = 70.0 * DEGREE;
/// What the air takes from the speed ahead, back and to the side: a part of it each
/// second, and a part of it for each m/s of it. A pitch of 30° ahead gives 55 m/s.
const DRAG_AHEAD: f32 = 0.06;
const DRAG_BACK: f32 = 0.25;
const DRAG_SIDE: f32 = 0.25;
const DRAG_SQUARE: f32 = 0.0008;

/// The power at which it holds its height.
pub const HOLD_POWER: f32 = 0.5;
/// The climb at full power and the descent with none, in m/s, and how soon they come.
const MOST_CLIMB: f32 = 12.0;
const MOST_SINK: f32 = 8.0;
const CLIMB_SECONDS: f32 = 0.6;
/// How fast W and S move the power as they are pressed, then held, a part of all of it a
/// second, and how long that takes.
const POWER_RATES: (f32, f32) = (0.15, 0.4);
const POWER_SECONDS: f32 = 0.6;
/// It leaves the ground over this power.
const LIFT_POWER: f32 = 0.52;

/// What breaks it as it touches the ground: sinking faster than the first, or moving
/// faster than the second. Sinking faster than the third is felt.
const BREAKING_M_S: f32 = 6.0;
const BREAKING_SLIDE_M_S: f32 = 15.0;
const HARD_M_S: f32 = 3.5;
/// What the ground takes from a slide, in m/s².
const FRICTION_M_S2: f32 = 6.0;
/// Of the skids: four places each, and the tail skid.
const SKIDS: usize = 9;
/// Heights of the ground under the skids that differ by more are too steep to start on.
const STEEPEST_START_M: f32 = 0.4;
/// The height over the ground of a start that cannot be on it.
const HOVER_START_M: f32 = 5.0;
/// The tail rotor turns too fast to be seen: it is drawn this much slower.
const TAIL_SHOWN: f32 = 1.7;
/// The tips of the main rotor that are checked against the ground.
const TIPS: usize = 16;

/// What is under a place.
#[derive(Clone, Copy)]
pub struct Under {
    /// The height of the ground, or of the water over it.
    pub height: f32,
    pub water: bool,
}

/// What the keys and the mouse say in a frame.
#[derive(Clone, Copy)]
pub struct Controls {
    /// 1 to add power, -1 to take some away.
    pub power: f32,
    /// -1 to turn left, 1 to turn right.
    pub pedals: f32,
    /// How far the mouse moved, in pixels: to the right, and back.
    pub mouse: Vec2,
    pub sensitivity: f32,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            power: 0.0,
            pedals: 0.0,
            mouse: Vec2::ZERO,
            sensitivity: 1.0,
        }
    }
}

/// Where the fuselage is.
#[derive(Clone, Copy)]
pub struct Pose {
    pub position: Vec3,
    pub rotation: Quat,
}

/// Where a game starts, and starts again after a crash.
#[derive(Clone, Copy)]
pub struct Start {
    /// Where the center of mass is over, and, in the air, at.
    pub at: Vec3,
    pub yaw: f32,
    /// In a hover at `at`, rather than on its skids under it.
    pub flying: bool,
}

/// Why it last crashed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Crash {
    HardLanding,
    RotorStrike,
    Struck,
    Water,
}

fn rotation(yaw: f32, pitch: f32, roll: f32) -> Quat {
    Quat::from_rotation_y(-yaw) * Quat::from_rotation_x(pitch) * Quat::from_rotation_z(-roll)
}

/// The places that bear on the ground, in the space of the fuselage.
fn skid_places() -> [Vec3; SKIDS] {
    std::array::from_fn(|i| match spec::SKID_BACK_M.get(i / 2) {
        Some(&back) => {
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            Vec3::new(side * spec::SKID_HALF_TRACK_M, spec::SKID_BOTTOM_Y, back)
        }
        None => spec::TAIL_SKID,
    })
}

/// The part of `from` that is left to go after a step toward `to` that takes `seconds`.
fn eased(from: f32, to: f32, seconds: f32) -> f32 {
    to + (from - to) * (-STEP / seconds).exp()
}

/// What of a tilt moves it.
fn leaning(tilt: f32) -> f32 {
    (tilt.abs() - LEVEL).max(0.0).copysign(tilt)
}

pub struct Helicopter {
    start: Start,
    position: Vec3,
    yaw: f32,
    pitch: f32,
    roll: f32,
    /// The pose a step ago, to draw between the two.
    previous: Pose,
    /// The speed over the ground, to the right of the nose and ahead of it: it turns with
    /// the nose.
    drift: Vec2,
    climb: f32,
    /// The roll and the pitch that the mouse has given.
    tilt: Vec2,
    turn: f32,
    power: f32,
    /// How long W or S has been held.
    held: f32,
    /// The power stopped where it holds the height, until the key is let go.
    caught: bool,
    grounded: bool,
    /// Where the blades of the two rotors are.
    azimuth: f32,
    tail_azimuth: f32,
    crashed: Option<Crash>,
    since_crash: f32,
    since_hard: f32,
    /// Physics time that has not been stepped yet.
    time: f32,
}

impl Helicopter {
    /// Starts as `start` says. `under` is what is below a place. A start on water or on a
    /// steep slope is in the air instead.
    pub fn new(start: Start, under: &impl Fn(Vec2) -> Under) -> Self {
        let mut helicopter = Self {
            start,
            position: start.at,
            yaw: start.yaw,
            pitch: 0.0,
            roll: 0.0,
            previous: Pose {
                position: start.at,
                rotation: Quat::IDENTITY,
            },
            drift: Vec2::ZERO,
            climb: 0.0,
            tilt: Vec2::ZERO,
            turn: 0.0,
            power: 0.0,
            held: 0.0,
            caught: false,
            grounded: true,
            azimuth: 0.0,
            tail_azimuth: 0.0,
            crashed: None,
            since_crash: f32::INFINITY,
            since_hard: f32::INFINITY,
            time: 0.0,
        };
        helicopter.place(under);
        helicopter
    }

    /// Puts it where it starts, on its skids or in a hover.
    fn place(&mut self, under: &impl Fn(Vec2) -> Under) {
        let Start { at, yaw, flying } = self.start;
        let plane = Vec2::new(at.x, at.z);
        (self.position, self.yaw, self.pitch, self.roll) = (at, yaw, 0.0, 0.0);
        let turned = rotation(yaw, 0.0, 0.0);
        let grounds = skid_places().map(|place| {
            let place = turned * place;
            under(plane + Vec2::new(place.x, place.z))
        });
        // Not the tail skid, which is well above the two others.
        let low = grounds[..SKIDS - 1].iter().map(|under| under.height);
        let high = low.clone().fold(f32::MIN, f32::max);
        let steep = high - low.fold(f32::MAX, f32::min) > STEEPEST_START_M;
        let flying = flying || steep || grounds.iter().any(|under| under.water);
        if flying {
            self.position.y = at.y.max(under(plane).height + HOVER_START_M);
            self.power = HOLD_POWER;
        } else {
            self.position.y += self.sunk(under).0;
            self.power = 0.0;
        }
        self.grounded = !flying;
        self.drift = Vec2::ZERO;
        self.climb = 0.0;
        self.tilt = Vec2::ZERO;
        self.turn = 0.0;
        self.held = 0.0;
        self.caught = false;
        self.time = 0.0;
        self.previous = self.stepped();
    }

    fn stepped(&self) -> Pose {
        Pose {
            position: self.position,
            rotation: rotation(self.yaw, self.pitch, self.roll),
        }
    }

    /// How far the skid that is the most in the ground is under it, and what is there.
    fn sunk(&self, under: &impl Fn(Vec2) -> Under) -> (f32, Under) {
        let turned = rotation(self.yaw, self.pitch, self.roll);
        let deep = skid_places().map(|place| {
            let at = self.position + turned * place;
            let under = under(Vec2::new(at.x, at.z));
            (under.height - at.y, under)
        });
        deep.into_iter().fold(
            deep[0],
            |most, here| if here.0 > most.0 { here } else { most },
        )
    }

    /// Lets `seconds` go by with these keys and this mouse. Returns whether it crashed
    /// and started again.
    pub fn update(
        &mut self,
        seconds: f32,
        controls: Controls,
        under: &impl Fn(Vec2) -> Under,
    ) -> bool {
        let seconds = seconds.clamp(0.0, MAX_CATCH_UP);
        if !self.grounded {
            // Moved back, the mouse raises the nose.
            let moved = controls.mouse * (controls.sensitivity * TILT_PER_COUNT);
            self.tilt = (self.tilt + moved).clamp(-MOST_TILT, MOST_TILT);
        }
        self.since_crash += seconds;
        self.since_hard += seconds;
        self.time += seconds;
        while self.time >= STEP {
            self.time -= STEP;
            self.previous = self.stepped();
            if let Some(crash) = self.step(&controls, under) {
                self.crashed = Some(crash);
                self.since_crash = 0.0;
                self.place(under);
                return true;
            }
        }
        false
    }

    /// W and S move the power, which stays where it is left. In the air it stops where it
    /// holds the height, until the key is let go.
    fn work_power(&mut self, key: f32) {
        if key == 0.0 {
            (self.held, self.caught) = (0.0, false);
            return;
        }
        if self.caught {
            return;
        }
        self.held += STEP;
        let (tapped, held) = POWER_RATES;
        let rate = tapped + (held - tapped) * (self.held / POWER_SECONDS).min(1.0);
        let power = (self.power + key * rate * STEP).clamp(0.0, 1.0);
        let crosses = (self.power - HOLD_POWER) * (power - HOLD_POWER) < 0.0;
        self.caught = crosses && !self.grounded;
        self.power = if self.caught { HOLD_POWER } else { power };
    }

    fn step(&mut self, controls: &Controls, under: &impl Fn(Vec2) -> Under) -> Option<Crash> {
        self.work_power(controls.power.clamp(-1.0, 1.0));
        self.azimuth = (self.azimuth + spec::ROTOR_RAD_S * STEP).rem_euclid(TAU);
        self.tail_azimuth =
            (self.tail_azimuth + spec::ROTOR_RAD_S * TAIL_SHOWN * STEP).rem_euclid(TAU);
        if self.grounded && self.power > LIFT_POWER {
            self.grounded = false;
        }
        if self.grounded {
            self.tilt = Vec2::ZERO;
            self.turn = 0.0;
            let slide = self.drift.length();
            self.drift *= (slide - FRICTION_M_S2 * STEP).max(0.0) / slide.max(1.0e-6);
        } else {
            let turn = controls.pedals.clamp(-1.0, 1.0) * YAW_RATE;
            self.turn = eased(self.turn, turn, YAW_SECONDS);
        }
        self.roll = eased(self.roll, self.tilt.x, TILT_SECONDS);
        self.pitch = eased(self.pitch, self.tilt.y, TILT_SECONDS);
        self.yaw = (self.yaw + self.turn * STEP).rem_euclid(TAU);

        if !self.grounded {
            // The height is that of the power, whatever the tilt: what leans only moves it.
            let lean = Vec2::new(leaning(self.roll).tan(), -leaning(self.pitch).tan());
            let ahead = if self.drift.y > 0.0 {
                DRAG_AHEAD
            } else {
                DRAG_BACK
            };
            let drag = Vec2::new(DRAG_SIDE, ahead) + DRAG_SQUARE * self.drift.abs();
            self.drift += (GRAVITY_M_S2 * lean - drag * self.drift) * STEP;
            let off = 2.0 * (self.power - HOLD_POWER);
            let climb = off * if off > 0.0 { MOST_CLIMB } else { MOST_SINK };
            self.climb = eased(self.climb, climb, CLIMB_SECONDS);
        } else {
            self.climb = 0.0;
        }
        let nose = Vec3::new(self.yaw.sin(), 0.0, -self.yaw.cos());
        let right = Vec3::new(self.yaw.cos(), 0.0, self.yaw.sin());
        let velocity = right * self.drift.x + nose * self.drift.y + Vec3::Y * self.climb;
        self.position += velocity * STEP;
        self.touch(under)
    }

    /// Meets the ground, and says what broke on it, if anything did.
    fn touch(&mut self, under: &impl Fn(Vec2) -> Under) -> Option<Crash> {
        if !self.position.is_finite() {
            return Some(Crash::Struck);
        }
        let (deep, below) = self.sunk(under);
        if self.grounded || deep > 0.0 {
            if below.water {
                return Some(Crash::Water);
            }
            if -self.climb > BREAKING_M_S || self.drift.length() > BREAKING_SLIDE_M_S {
                return Some(Crash::HardLanding);
            }
            self.position.y += deep;
            if self.climb < 0.0 {
                if -self.climb > HARD_M_S {
                    self.since_hard = 0.0;
                }
                self.climb = 0.0;
                self.grounded = true;
            }
        }
        let turned = rotation(self.yaw, self.pitch, self.roll);
        let in_ground = |place: Vec3| {
            let at = self.position + turned * place;
            let under = under(Vec2::new(at.x, at.z));
            (at.y < under.height).then_some(under)
        };
        if let Some(under) = spec::HARD_POINTS.iter().find_map(|&place| in_ground(place)) {
            return Some(if under.water {
                Crash::Water
            } else {
                Crash::Struck
            });
        }
        let hub = looks::hub();
        let struck = (0..TIPS).any(|i| {
            let (sin, cos) = (TAU * i as f32 / TIPS as f32).sin_cos();
            in_ground(hub + spec::ROTOR_RADIUS_M * Vec3::new(sin, 0.0, cos)).is_some()
        });
        struck.then_some(Crash::RotorStrike)
    }

    /// The pose of the fuselage between the last two physics steps.
    pub fn fuselage(&self) -> Pose {
        let blend = (self.time / STEP).clamp(0.0, 1.0);
        let now = self.stepped();
        Pose {
            position: self.previous.position.lerp(now.position, blend),
            rotation: self.previous.rotation.slerp(now.rotation, blend),
        }
    }

    /// The heading of the nose.
    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    /// The speed, in m/s.
    pub fn speed(&self) -> f32 {
        self.drift.length().hypot(self.climb)
    }

    /// The speed up, in m/s.
    pub fn climb(&self) -> f32 {
        self.climb
    }

    /// Where the power is, from 0 to 1.
    pub fn power(&self) -> f32 {
        self.power
    }

    /// The roll to the right and the pitch of the nose up that the mouse has given.
    pub fn tilt(&self) -> Vec2 {
        self.tilt
    }

    /// How it crashed, if it did less than `seconds` ago.
    pub fn crashed_within(&self, seconds: f32) -> Option<Crash> {
        self.crashed.filter(|_| self.since_crash < seconds)
    }

    /// Whether the skids met the ground hard less than `seconds` ago.
    pub fn hard_within(&self, seconds: f32) -> bool {
        self.since_hard < seconds
    }

    /// The angles of the blades of the main and of the tail rotor.
    pub fn azimuths(&self) -> (f32, f32) {
        (self.azimuth, self.tail_azimuth)
    }

    /// The incidence of the horizontal stabilizer, which follows the mouse.
    pub fn elevator(&self) -> f32 {
        0.15 * self.tilt.y
    }

    /// How far the disc of the rotor leans from the mast, to the right and forward, for
    /// the eye: toward the tilt that the fuselage has yet to take.
    pub fn disc(&self) -> (f32, f32) {
        let to = 0.5 * (self.tilt - Vec2::new(self.roll, self.pitch));
        (to.x.clamp(-0.1, 0.1), (-to.y).clamp(-0.1, 0.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 60.0;

    fn flat(_: Vec2) -> Under {
        Under {
            height: 0.0,
            water: false,
        }
    }

    fn at(height: f32, flying: bool) -> Helicopter {
        let start = Start {
            at: Vec3::new(0.0, height, 0.0),
            yaw: 0.0,
            flying,
        };
        Helicopter::new(start, &flat)
    }

    /// Flies for `seconds` with these keys and, over the first 0.2 s, this much of the
    /// mouse. Returns whether it crashed.
    fn fly(helicopter: &mut Helicopter, seconds: f32, keys: (f32, f32), mouse: Vec2) -> bool {
        let mut crashed = false;
        for i in 0..(seconds / FRAME).round() as usize {
            let controls = Controls {
                power: keys.0,
                pedals: keys.1,
                mouse: if i < 12 { mouse / 12.0 } else { Vec2::ZERO },
                ..Controls::default()
            };
            crashed |= helicopter.update(FRAME, controls, &flat);
        }
        crashed
    }

    const NONE: (f32, f32) = (0.0, 0.0);

    /// The mouse away leans it ahead and it goes, back it slows it, then takes it back,
    /// and aside it rolls it and takes it that way. The height and the heading stay.
    #[test]
    fn the_mouse_tilts_it_and_the_tilt_moves_it() {
        let mut helicopter = at(100.0, true);
        fly(&mut helicopter, 5.0, NONE, Vec2::new(0.0, -250.0));
        assert!(helicopter.pitch < -0.2 && helicopter.drift.y > 8.0);
        fly(&mut helicopter, 4.0, NONE, Vec2::new(0.0, 500.0));
        assert!(helicopter.pitch > 0.2 && helicopter.drift.y < 0.0);
        assert!((helicopter.position.y - 100.0).abs() < 0.1 && helicopter.yaw == 0.0);

        let mut helicopter = at(100.0, true);
        fly(&mut helicopter, 4.0, NONE, Vec2::new(250.0, 0.0));
        assert!(helicopter.roll > 0.2 && helicopter.position.x > 10.0);
        assert!(helicopter.drift.y == 0.0 && helicopter.yaw == 0.0);
        // Brought back, it is level again and slows down.
        let speed = helicopter.speed();
        fly(&mut helicopter, 8.0, NONE, Vec2::new(-250.0, 0.0));
        assert!(helicopter.roll.abs() < 1.0e-3 && helicopter.speed() < 0.3 * speed);
    }

    /// W and S only climb and sink, and A and D only turn the nose, which takes the
    /// flight with it. The power stops where it holds the height.
    #[test]
    fn the_keys_do_one_thing_each() {
        let mut helicopter = at(100.0, true);
        fly(&mut helicopter, 3.0, (1.0, 0.0), Vec2::ZERO);
        assert!(helicopter.climb() > 8.0 && helicopter.drift == Vec2::ZERO);
        assert_eq!(
            (helicopter.pitch, helicopter.roll, helicopter.yaw),
            (0.0, 0.0, 0.0)
        );
        fly(&mut helicopter, 0.1, NONE, Vec2::ZERO);
        fly(&mut helicopter, 4.0, (-1.0, 0.0), Vec2::ZERO);
        assert_eq!(helicopter.power(), HOLD_POWER);
        assert!(helicopter.climb().abs() < 0.1, "{}", helicopter.climb());

        fly(&mut helicopter, 6.0, NONE, Vec2::new(0.0, -200.0));
        let (speed, height) = (helicopter.drift.y, helicopter.position.y);
        fly(&mut helicopter, 1.3, (0.0, 1.0), Vec2::ZERO);
        assert!((1.2..1.8).contains(&helicopter.yaw), "{}", helicopter.yaw);
        assert!(helicopter.drift.x == 0.0 && helicopter.drift.y >= speed);
        assert_eq!(helicopter.position.y, height);
        let yaw = helicopter.yaw;
        fly(&mut helicopter, 2.0, NONE, Vec2::ZERO);
        assert!((helicopter.yaw - yaw).abs() < 0.25);
    }

    /// It takes off with W, lands with a little less than the power that holds it, and
    /// cannot be flipped by the mouse.
    #[test]
    fn it_takes_off_lands_and_stays_upright() {
        let mut helicopter = at(0.0, false);
        assert!(!fly(&mut helicopter, 1.0, NONE, Vec2::new(0.0, -500.0)));
        assert!(helicopter.grounded && helicopter.pitch == 0.0);
        assert!(!fly(&mut helicopter, 4.0, (1.0, 0.0), Vec2::ZERO));
        assert!(!helicopter.grounded && helicopter.position.y > 10.0);

        // Down to the height hold, then a little under it.
        fly(&mut helicopter, 0.1, NONE, Vec2::ZERO);
        fly(&mut helicopter, 3.0, (-1.0, 0.0), Vec2::ZERO);
        fly(&mut helicopter, 0.1, NONE, Vec2::ZERO);
        fly(&mut helicopter, 0.7, (-1.0, 0.0), Vec2::ZERO);
        assert!(helicopter.climb() < 0.0);
        assert!(!fly(&mut helicopter, 30.0, NONE, Vec2::ZERO));
        assert!(helicopter.grounded && helicopter.speed() == 0.0);

        let mut helicopter = at(500.0, true);
        fly(&mut helicopter, 2.0, NONE, Vec2::new(5000.0, -5000.0));
        assert!(helicopter.roll < 46.0 * DEGREE && helicopter.pitch > -31.0 * DEGREE);
        // With no power it falls, and breaks.
        assert!(fly(&mut helicopter, 120.0, (-1.0, 0.0), Vec2::ZERO) || helicopter.grounded);
    }
}
