//! The Huey that Play flies, as an arcade helicopter: the mouse tilts it, W and S set the
//! power of its rotor, which pushes along the mast, and A and D turn it about the mast.
//! Nothing corrects the player: the height is the player's to hold.
//!
//! Metres, seconds and radians. In the space of the fuselage the origin is the center of
//! mass, -Z is forward, +X is right and +Y is up. No Direct3D.

pub mod chase;
pub mod looks;
pub mod rig;
pub mod spec;

use crate::collision::{self, Obstacles, Part};
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// The physics step, in seconds.
const STEP: f32 = 1.0 / 240.0;
/// The most time that a slow frame makes the physics catch up with.
const MAX_CATCH_UP: f32 = 0.1;
/// Twice the real one, so that the rotor and its loss are felt at once, as in an arcade.
const GRAVITY_M_S2: f32 = 20.0;
const DEGREE: f32 = PI / 180.0;

/// The tilt for each count of the mouse, at sensitivity 1.
const TILT_PER_COUNT: f32 = 0.06 * DEGREE;
/// Touching the ground more tilted than this, it crashes.
const TIPPED: f32 = 40.0 * DEGREE;
/// A tilt under this does not move it, so that it can be held in one place by hand.
const LEVEL: f32 = 1.5 * DEGREE;
/// How soon the fuselage takes the movement that the mouse gives, and the turn of the tail,
/// in seconds.
const TILT_SECONDS: f32 = 0.15;
const YAW_SECONDS: f32 = 0.15;
/// The turn with A or D held, in rad/s.
const YAW_RATE: f32 = 70.0 * DEGREE;
/// What the air takes from the speed ahead, back and to the side: a part of it each
/// second, and a part of it for each m/s of it. Level flight with a nose 30° down is at 82 m/s.
const DRAG_AHEAD: f32 = 0.06;
const DRAG_BACK: f32 = 0.25;
const DRAG_SIDE: f32 = 0.25;
const DRAG_SQUARE: f32 = 0.001;

/// The power at which the rotor pushes one weight, which holds a level helicopter. All of
/// it pushes two.
const HOLD_POWER: f32 = 0.5;
/// The climb at full power, level, the descent that a rotor which carries the helicopter
/// comes to with all of the weight left over, and the fall with nothing from it, in m/s.
/// The air holds back a rotor that carries far more than one that does not.
const MOST_CLIMB: f32 = 25.0;
const MOST_SINK: f32 = 14.0;
const MOST_FALL: f32 = 80.0;
/// How fast W and S move the power as they are pressed, then held, a part of all of it a
/// second, and how long that takes.
const POWER_RATES: (f32, f32) = (0.3, 1.2);
const POWER_SECONDS: f32 = 0.4;
/// It leaves the ground over this power.
const LIFT_POWER: f32 = 0.52;

/// What breaks it as it touches the ground: sinking faster than the first, or moving
/// faster than the second.
const BREAKING_M_S: f32 = 9.0;
const BREAKING_SLIDE_M_S: f32 = 15.0;
/// What the ground takes from a slide, in m/s².
const FRICTION_M_S2: f32 = 6.0;
/// A place of it that is suddenly this far under what is below has flown into the side of
/// a rock.
const MOST_SUNK_M: f32 = 1.0;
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

/// How it crashed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Crash {
    HardLanding,
    RotorStrike,
    Struck,
    Water,
}

/// Level, the nose headed `heading`.
fn level(heading: f32) -> Quat {
    Quat::from_rotation_y(-heading)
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

/// The part of its push that the rotor keeps, its mast leaning so that `up` is the cosine
/// of the tilt: the square of the cosine, and no less than a quarter. So what holds the
/// helicopter up goes by the cube of the cosine, far more than the lean alone would take.
fn kept(up: f32) -> f32 {
    (up * up).max(0.25)
}

pub struct Helicopter {
    start: Start,
    /// What around it is solid besides the ground: the trees that are near.
    pub obstacles: Obstacles,
    /// What of it runs into them: `spec::parts`, or those set by hand on its model,
    /// with the discs of the rotors.
    pub parts: Vec<Part>,
    position: Vec3,
    /// Of the fuselage, which may be any way up.
    attitude: Quat,
    /// The heading of the nose, or of the tail while it is looped over.
    heading: f32,
    /// The pose a step ago, to draw between the two.
    previous: Pose,
    velocity: Vec3,
    /// The roll and the pitch that the mouse has given and the fuselage has yet to take.
    pending: Vec2,
    turn: f32,
    power: f32,
    /// How long W or S has been held.
    held: f32,
    grounded: bool,
    /// Where the blades of the two rotors are.
    azimuth: f32,
    tail_azimuth: f32,
    /// Physics time that has not been stepped yet.
    time: f32,
}

impl Helicopter {
    /// Starts as `start` says. `under` is what is below a place. A start on water, on a
    /// steep slope or among trees is in the air instead.
    pub fn new(start: Start, under: &impl Fn(Vec2) -> Under) -> Self {
        let mut helicopter = Self {
            start,
            obstacles: Obstacles::default(),
            parts: spec::parts().to_vec(),
            position: start.at,
            attitude: level(start.yaw),
            heading: start.yaw,
            previous: Pose {
                position: start.at,
                rotation: Quat::IDENTITY,
            },
            velocity: Vec3::ZERO,
            pending: Vec2::ZERO,
            turn: 0.0,
            power: 0.0,
            held: 0.0,
            grounded: true,
            azimuth: 0.0,
            tail_azimuth: 0.0,
            time: 0.0,
        };
        helicopter.place(under);
        helicopter
    }

    /// Puts it where it starts, on its skids or in a hover.
    fn place(&mut self, under: &impl Fn(Vec2) -> Under) {
        let Start { at, yaw, flying } = self.start;
        let plane = Vec2::new(at.x, at.z);
        (self.position, self.attitude, self.heading) = (at, level(yaw), yaw);
        let turned = self.attitude;
        let grounds = skid_places().map(|place| {
            let place = turned * place;
            under(plane + Vec2::new(place.x, place.z))
        });
        // Not the tail skid, which is well above the two others.
        let low = grounds[..SKIDS - 1].iter().map(|under| under.height);
        let high = low.clone().fold(f32::MIN, f32::max);
        let steep = high - low.fold(f32::MAX, f32::min) > STEEPEST_START_M;
        let mut flying = flying || steep || grounds.iter().any(|under| under.water);
        if flying {
            self.position.y = at.y.max(under(plane).height + HOVER_START_M);
        } else {
            self.position.y += self.sunk(under).0;
        }
        // Among trees it would be struck at once.
        if self.struck().is_some() {
            flying = true;
            self.position.y = self.position.y.max(self.obstacles.top()) + HOVER_START_M;
        }
        self.power = if flying { HOLD_POWER } else { 0.0 };
        self.grounded = !flying;
        self.velocity = Vec3::ZERO;
        self.pending = Vec2::ZERO;
        self.turn = 0.0;
        self.held = 0.0;
        self.time = 0.0;
        self.previous = self.stepped();
    }

    /// What of it a tree strikes, if any does.
    fn struck(&self) -> Option<Part> {
        (self.obstacles)
            .struck(self.position, self.attitude, &self.parts)
            .copied()
    }

    fn stepped(&self) -> Pose {
        Pose {
            position: self.position,
            rotation: self.attitude,
        }
    }

    /// How far the skid that is the most in the ground is under it, and what is there.
    fn sunk(&self, under: &impl Fn(Vec2) -> Under) -> (f32, Under) {
        let deep = skid_places().map(|place| {
            let at = self.position + self.attitude * place;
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
        // The rocks are ground, which it lands on and strikes.
        let rocks = self.obstacles.rocks.clone();
        let under = &|at: Vec2| {
            let below = under(at);
            let height = collision::ground_with(&rocks, at, below.height, f32::MAX);
            Under {
                height,
                water: below.water && height == below.height,
            }
        };
        if !self.grounded {
            // Moved back, the mouse raises the nose.
            self.pending += controls.mouse * (controls.sensitivity * TILT_PER_COUNT);
        }
        self.time += seconds;
        while self.time >= STEP {
            self.time -= STEP;
            self.previous = self.stepped();
            if self.step(&controls, under).is_some() {
                self.place(under);
                return true;
            }
        }
        false
    }

    /// W and S move the power, all the way while they are held. It stays where it is left.
    fn work_power(&mut self, key: f32) {
        if key == 0.0 {
            self.held = 0.0;
            return;
        }
        self.held += STEP;
        let (tapped, held) = POWER_RATES;
        let rate = tapped + (held - tapped) * (self.held / POWER_SECONDS).min(1.0);
        self.power = (self.power + key * rate * STEP).clamp(0.0, 1.0);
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
            self.pending = Vec2::ZERO;
            self.turn = 0.0;
            // It settles on its skids.
            let part = 1.0 - (-STEP / TILT_SECONDS).exp();
            self.attitude = self.attitude.slerp(level(self.heading), part);
            let slide = self.velocity.length();
            self.velocity *= (slide - FRICTION_M_S2 * STEP).max(0.0) / slide.max(1.0e-6);
        } else {
            let turn = controls.pedals.clamp(-1.0, 1.0) * YAW_RATE;
            self.turn = eased(self.turn, turn, YAW_SECONDS);
            self.rotate();
            self.push();
        }
        self.head();
        let velocity = self.velocity;
        self.position += velocity * STEP;
        self.touch(under)
    }

    /// Turns the fuselage by what the mouse and the tail give it.
    fn rotate(&mut self) {
        // The mouse turns it about its own axes, so that there is no limit to it.
        let part = self.pending * (1.0 - (-STEP / TILT_SECONDS).exp());
        self.pending -= part;
        let mouse = Quat::from_rotation_x(part.y) * Quat::from_rotation_z(-part.x);
        // The tail turns it about the mast: leaning on its side, that raises or lowers
        // the nose.
        let tail = level(self.turn * STEP);
        self.attitude = (self.attitude * tail * mouse).normalize();
    }

    /// Takes the heading from the nose, or from the tail while it is looped over, so that
    /// a loop does not turn it around. With the nose straight up or down, it stays.
    fn head(&mut self) {
        let nose = self.attitude * Vec3::NEG_Z;
        if Vec2::new(nose.x, nose.z).length() < 0.2 {
            return;
        }
        let mut heading = nose.x.atan2(-nose.z);
        let turned = (heading - self.heading + PI).rem_euclid(TAU) - PI;
        if (self.attitude * Vec3::Y).y < 0.0 && turned.abs() > FRAC_PI_2 {
            heading += PI;
        }
        self.heading = heading.rem_euclid(TAU);
    }

    /// What the rotor, the air and the weight make of the speed.
    fn push(&mut self) {
        let up = self.attitude * Vec3::Y;
        // The rotor pushes along its mast, as hard as the power says. That push is all
        // that moves it, with the weight and the air. Leaning very little, it goes
        // straight up, so that it can be held in one place.
        let push = self.power / HOLD_POWER * GRAVITY_M_S2 * kept(up.y);
        let steady = up.y > 0.0 && Vec2::new(up.x, up.z).length() < LEVEL.sin();
        let axis = if steady { Vec3::Y } else { up };

        // The air takes more sideways than ahead, so that the flight follows the nose.
        let flight = Vec3::new(self.velocity.x, 0.0, self.velocity.z);
        let nose = self.attitude * Vec3::NEG_Z;
        let nose = Vec3::new(nose.x, 0.0, nose.z).normalize_or_zero();
        let along = flight.dot(nose);
        let aside = flight - nose * along;
        let ahead = if along > 0.0 { DRAG_AHEAD } else { DRAG_BACK };
        let drag = nose * along * (ahead + DRAG_SQUARE * along.abs())
            + aside * (DRAG_SIDE + DRAG_SQUARE * aside.length());

        // A rotor that carries the helicopter settles its climb or its descent quickly.
        // With the power cut or the mast leaned over, little holds it back: it falls.
        let carried = (axis.y * push / GRAVITY_M_S2).clamp(0.0, 1.0).powi(2);
        let most = if self.velocity.y > 0.0 {
            MOST_CLIMB
        } else {
            MOST_SINK
        };
        let settled = carried / most + (1.0 - carried) / MOST_FALL;
        let air = self.velocity.y * GRAVITY_M_S2 * settled;
        self.velocity += (axis * push - drag - Vec3::Y * (GRAVITY_M_S2 + air)) * STEP;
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
            let sinking = -self.velocity.y;
            let sliding = Vec2::new(self.velocity.x, self.velocity.z).length();
            if sinking > BREAKING_M_S || sliding > BREAKING_SLIDE_M_S {
                return Some(Crash::HardLanding);
            }
            if deep > MOST_SUNK_M || !self.grounded && (self.attitude * Vec3::Y).y < TIPPED.cos() {
                return Some(Crash::Struck);
            }
            self.position.y += deep;
            if sinking > 0.0 {
                self.velocity.y = 0.0;
                self.grounded = true;
            }
        }
        let in_ground = |place: Vec3| {
            let at = self.position + self.attitude * place;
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
        let hub = spec::hub();
        let struck = (0..TIPS).any(|i| {
            let (sin, cos) = (TAU * i as f32 / TIPS as f32).sin_cos();
            in_ground(hub + spec::ROTOR_RADIUS_M * Vec3::new(sin, 0.0, cos)).is_some()
        });
        if struck {
            return Some(Crash::RotorStrike);
        }
        self.struck().map(|part| match part {
            Part::Disc { .. } => Crash::RotorStrike,
            _ => Crash::Struck,
        })
    }

    /// Gives it the parts set by hand on its model, with the discs of the rotors, or
    /// back its own.
    pub fn set_parts(&mut self, own: Option<Vec<Part>>) {
        let discs = spec::parts()
            .into_iter()
            .filter(|part| matches!(part, Part::Disc { .. }));
        self.parts = own.map_or_else(
            || spec::parts().to_vec(),
            |parts| parts.into_iter().chain(discs).collect(),
        );
    }

    /// Adds the edges of what of it and around it is solid to `lines`.
    pub fn outline(&self, lines: &mut Vec<[Vec3; 2]>) {
        let pose = self.fuselage();
        collision::outline_parts(pose.position, pose.rotation, &self.parts, lines);
        self.obstacles.outline(pose.position, true, lines);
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
        self.heading
    }

    /// The power that holds its height at this tilt, if any does.
    #[cfg(test)]
    pub fn hold_power(&self) -> Option<f32> {
        let up = (self.attitude * Vec3::Y).y;
        let power = HOLD_POWER / (up.max(0.0) * kept(up));
        (power <= 1.0).then_some(power)
    }

    /// The speed, in m/s.
    #[cfg(test)]
    pub fn speed(&self) -> f32 {
        self.velocity.length()
    }

    /// The speed up, in m/s.
    #[cfg(test)]
    pub fn climb(&self) -> f32 {
        self.velocity.y
    }

    /// Where the power is, from 0 to 1.
    #[cfg(test)]
    pub fn power(&self) -> f32 {
        self.power
    }

    /// The roll to the right and the pitch of the nose up, from -π to π and from -π/2
    /// to π/2.
    pub fn tilt(&self) -> Vec2 {
        let right = self.attitude * Vec3::X;
        let up = self.attitude * Vec3::Y;
        let nose = self.attitude * Vec3::NEG_Z;
        Vec2::new((-right.y).atan2(up.y), nose.y.clamp(-1.0, 1.0).asin())
    }

    /// The angles of the blades of the main and of the tail rotor.
    pub fn azimuths(&self) -> (f32, f32) {
        (self.azimuth, self.tail_azimuth)
    }

    /// The incidence of the horizontal stabilizer, which follows the pitch.
    pub fn elevator(&self) -> f32 {
        0.15 * self.tilt().y.clamp(-0.6, 0.6)
    }

    /// How far the disc of the rotor leans from the mast, to the right and forward, for
    /// the eye: toward the tilt that the fuselage has yet to take.
    pub fn disc(&self) -> (f32, f32) {
        let to = 0.5 * self.pending;
        (to.x.clamp(-0.1, 0.1), (-to.y).clamp(-0.1, 0.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::rock;
    use std::sync::Arc;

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
    /// and aside it rolls it and takes it that way. The heading stays.
    #[test]
    fn the_mouse_tilts_it_and_the_tilt_moves_it() {
        let mut helicopter = at(100.0, true);
        fly(&mut helicopter, 5.0, NONE, Vec2::new(0.0, -250.0));
        assert!(helicopter.tilt().y < -0.2 && helicopter.velocity.z < -8.0);
        fly(&mut helicopter, 4.0, NONE, Vec2::new(0.0, 500.0));
        assert!(helicopter.tilt().y > 0.2 && helicopter.velocity.z > 0.0);
        assert!(helicopter.yaw().abs() < 1.0e-3);

        let mut helicopter = at(100.0, true);
        fly(&mut helicopter, 4.0, NONE, Vec2::new(250.0, 0.0));
        assert!(helicopter.tilt().x > 0.2 && helicopter.position.x > 10.0);
        assert!(helicopter.velocity.z.abs() < 0.01 && helicopter.yaw().abs() < 1.0e-3);
        // Brought back, it is level again and slows down.
        let speed = helicopter.speed();
        fly(&mut helicopter, 8.0, NONE, Vec2::new(-250.0, 0.0));
        assert!(helicopter.tilt().x.abs() < 1.0e-3 && helicopter.speed() < 0.3 * speed);
    }

    /// Level, W and S only climb and sink, all the way from one end of the power to the
    /// other. A and D turn it about the mast, so that the rotor goes on pushing the same way.
    #[test]
    fn the_keys_do_one_thing_each() {
        let mut helicopter = at(100.0, true);
        fly(&mut helicopter, 3.0, (1.0, 0.0), Vec2::ZERO);
        assert!(helicopter.climb() > 8.0);
        assert!(helicopter.velocity.x == 0.0 && helicopter.velocity.z == 0.0);
        assert_eq!((helicopter.tilt(), helicopter.yaw()), (Vec2::ZERO, 0.0));
        fly(&mut helicopter, 0.1, NONE, Vec2::ZERO);
        assert_eq!(helicopter.power(), 1.0);
        fly(&mut helicopter, 3.0, (-1.0, 0.0), Vec2::ZERO);
        assert_eq!(helicopter.power(), 0.0);
        assert!(helicopter.climb() < 0.0);

        helicopter.power = HOLD_POWER;
        fly(&mut helicopter, 1.0, NONE, Vec2::new(0.0, -200.0));
        helicopter.power = helicopter.hold_power().unwrap();
        fly(&mut helicopter, 8.0, NONE, Vec2::ZERO);
        let (up, height) = (helicopter.attitude * Vec3::Y, helicopter.position.y);
        fly(&mut helicopter, 1.3, (0.0, 1.0), Vec2::ZERO);
        let yaw = helicopter.yaw();
        assert!((1.2..1.8).contains(&yaw), "{yaw}");
        assert!((helicopter.attitude * Vec3::Y - up).length() < 1.0e-3);
        assert!((helicopter.position.y - height).abs() < 0.05);
        fly(&mut helicopter, 2.0, NONE, Vec2::ZERO);
        assert!((helicopter.yaw() - yaw).abs() < 0.25);
    }

    /// On its side, A and D point the nose at the ground or at the sky.
    #[test]
    fn the_tail_turns_it_about_its_mast() {
        for (side, key) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0)] {
            let mut helicopter = at(2000.0, true);
            let counts = side * 90.0 * DEGREE / TILT_PER_COUNT;
            fly(&mut helicopter, 1.0, NONE, Vec2::new(counts, 0.0));
            fly(&mut helicopter, 0.5, (0.0, key), Vec2::ZERO);
            let nose = helicopter.attitude * Vec3::NEG_Z;
            assert!(nose.y * side * key < -0.3, "{side} {key} {nose}");
        }
    }

    /// A start among trees is in the air above them, and the rotor strikes a trunk that
    /// it reaches.
    #[test]
    fn trees_strike_the_rotor_and_lift_a_start() {
        let trunk = |x: f32| collision::Capsule {
            from: Vec3::new(x, -1.0, 0.0),
            to: Vec3::new(x, 20.0, 0.0),
            radius: 0.2,
        };
        let mut helicopter = at(0.0, false);
        helicopter.obstacles.trunks = vec![trunk(8.0)];
        assert!(!fly(&mut helicopter, 1.0, NONE, Vec2::ZERO));
        helicopter.obstacles.trunks = vec![trunk(6.0)];
        assert_eq!(
            helicopter.step(&Controls::default(), &flat),
            Some(Crash::RotorStrike)
        );
        // Struck on its skids where it starts, it starts again above the tree.
        assert!(fly(&mut helicopter, 0.1, NONE, Vec2::ZERO));
        assert!(!fly(&mut helicopter, 1.0, NONE, Vec2::ZERO));
        assert!(!helicopter.grounded && helicopter.position.y > 20.0);
    }

    /// A rock is ground on its top, and its side is struck.
    #[test]
    fn it_lands_on_a_rock_and_strikes_its_side() {
        let level = rock::tests::block(Vec3::new(20.0, 6.0, 20.0), true);
        let rock = Arc::new(rock::find(&level).unwrap());
        let mut helicopter = at(20.0, true);
        helicopter.obstacles.rocks = vec![collision::forest_boulder(rock, Vec3::ZERO, 1.0)];
        helicopter.power = 0.45;
        assert!(!fly(&mut helicopter, 20.0, NONE, Vec2::ZERO));
        let skids = helicopter.position.y + spec::SKID_BOTTOM_Y;
        assert!(helicopter.grounded && (skids - 6.0).abs() < 0.05, "{skids}");
        // Flown level into it from beside, lower than its top.
        helicopter.grounded = false;
        helicopter.position = Vec3::new(40.0, 4.0, 0.0);
        helicopter.velocity = Vec3::new(-20.0, 0.0, 0.0);
        helicopter.power = HOLD_POWER;
        assert!(fly(&mut helicopter, 2.0, NONE, Vec2::ZERO));
    }

    /// It takes off with W and lands with a little less than the power that holds it.
    #[test]
    fn it_takes_off_and_lands() {
        let mut helicopter = at(0.0, false);
        assert!(!fly(&mut helicopter, 1.0, NONE, Vec2::new(0.0, -500.0)));
        assert!(helicopter.grounded && helicopter.tilt() == Vec2::ZERO);
        assert!(!fly(&mut helicopter, 4.0, (1.0, 0.0), Vec2::ZERO));
        assert!(!helicopter.grounded && helicopter.position.y > 10.0);

        helicopter.power = 0.4;
        assert!(!fly(&mut helicopter, 60.0, NONE, Vec2::ZERO));
        assert!(helicopter.grounded && helicopter.speed() == 0.0);
    }

    /// The more it leans, the more power it takes to hold its height, and it sinks without.
    #[test]
    fn a_lean_takes_height_unless_the_power_makes_up_for_it() {
        // The climb and the speed with the nose `degrees` down and this power.
        let leaned = |degrees: f32, power: Option<f32>| {
            let mut helicopter = at(2000.0, true);
            let counts = degrees * DEGREE / TILT_PER_COUNT;
            fly(&mut helicopter, 1.0, NONE, Vec2::new(0.0, -counts));
            helicopter.power = power.unwrap_or_else(|| helicopter.hold_power().unwrap());
            fly(&mut helicopter, 10.0, NONE, Vec2::ZERO);
            (helicopter.climb(), -helicopter.velocity.z)
        };
        let (climb, speed) = leaned(15.0, None);
        assert!(climb.abs() < 0.1 && speed > 15.0, "{climb} {speed}");
        let (climb, speed) = leaned(30.0, None);
        assert!(climb.abs() < 0.1 && speed > 30.0, "{climb} {speed}");
        assert!(leaned(30.0, Some(HOLD_POWER)).0 < -6.0);
        assert!(leaned(45.0, Some(HOLD_POWER)).0 < -15.0);
        assert!(leaned(80.0, Some(1.0)).0 < -30.0);
    }

    /// With the power cut it drops: 30 m/s down after two seconds.
    #[test]
    fn it_drops_with_the_power_cut() {
        let mut helicopter = at(500.0, true);
        helicopter.power = 0.0;
        fly(&mut helicopter, 2.0, NONE, Vec2::ZERO);
        assert!(helicopter.climb() < -25.0, "{}", helicopter.climb());
    }

    /// There is no limit to the tilt: it rolls and loops all the way round, and upside
    /// down it falls.
    #[test]
    fn it_can_be_flipped() {
        let turn = 360.0 * DEGREE / TILT_PER_COUNT;
        for mouse in [Vec2::new(turn, 0.0), Vec2::new(0.0, turn)] {
            let mut helicopter = at(2000.0, true);
            let mut lowest_up: f32 = 1.0;
            for i in 0..180 {
                let controls = Controls {
                    mouse: if i < 90 { mouse / 90.0 } else { Vec2::ZERO },
                    ..Controls::default()
                };
                helicopter.update(FRAME, controls, &flat);
                lowest_up = lowest_up.min((helicopter.attitude * Vec3::Y).y);
            }
            assert!(lowest_up < -0.99, "{lowest_up}");
            assert!(helicopter.tilt().length() < 0.01, "{}", helicopter.tilt());
            assert!(helicopter.yaw().sin().abs() < 0.01 && helicopter.yaw().cos() > 0.0);
        }

        let mut helicopter = at(2000.0, true);
        fly(&mut helicopter, 3.0, NONE, Vec2::new(0.5 * turn, 0.0));
        assert!(helicopter.tilt().x.abs() > 3.0 && helicopter.climb() < -9.0);
    }
}
