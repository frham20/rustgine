//! The biplane that Play flies: a rigid body that the air, the engine and its own weight
//! move and turn. Nothing steers it but its control surfaces and its throttle.
//!
//! Metres, kilograms, seconds, newtons and radians. In the space of the body the origin
//! is the center of mass, -Z is forward, +X is right and +Y is up. No Direct3D.

mod aero;
pub mod chase;
pub mod looks;
mod pilot;
pub mod rig;
pub mod spec;

pub use aero::Surfaces;
pub use pilot::{Controls, Pilot};

use crate::{
    collision::{self, Obstacles, Part},
    linear::solve,
};
use aero::{Engine, Flow};
use glam::{Quat, Vec2, Vec3};

/// The physics step, in seconds: short enough for the damping of the roll.
const STEP: f32 = 1.0 / 240.0;
/// The most time that a slow frame makes the physics catch up with.
const MAX_CATCH_UP: f32 = 0.1;
const GRAVITY: Vec3 = Vec3::new(0.0, -9.81, 0.0);
/// The propeller is drawn turning this fast at full power, in turns a second: at its real
/// 38 the eye would see it stand still or go backward.
const PROP_SHOWN_TURNS: f32 = 11.0;
/// A start that is asked nearer the ground than this leaves the wheels as far above it.
const START_CLEARANCE_M: f32 = 0.5;
/// The rounds of the search for the trim.
const TRIM_ROUNDS: usize = 30;

/// What may be changed of the airplane: the factors are 1 for the real one.
#[derive(Clone, Copy)]
pub struct Tuning {
    /// Of the power of the engine.
    pub power: f32,
    /// Of the torque of the engine, the gyroscope of the propeller and the pull to the
    /// left.
    pub effects: f32,
    /// Above the ground, where it comes back after a crash.
    pub altitude: f32,
    /// Its speed there and at the start, in m/s.
    pub speed: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            power: 1.0,
            effects: 1.0,
            altitude: 500.0,
            speed: 55.0,
        }
    }
}

/// Where the body is.
#[derive(Clone, Copy)]
pub struct Pose {
    pub position: Vec3,
    pub rotation: Quat,
}

/// The controls with which it flies level and straight by itself, and how it sits then.
#[derive(Clone, Copy)]
struct Trim {
    attack: f32,
    bank: f32,
    throttle: f32,
    surfaces: Surfaces,
}

/// The height of the air, as the engine and the wings feel it, `y` metres up.
fn density(y: f32) -> f32 {
    1.225 * (-y.max(0.0) / 8_500.0).exp()
}

/// The momentum of what turns with the propeller, clockwise seen from the cockpit, which
/// turns the airplane one way when its nose is turned another.
fn gyroscope(engine: &Engine, effects: f32) -> Vec3 {
    let speed = engine.rpm * std::f32::consts::PI / 30.0;
    Vec3::NEG_Z * (effects * spec::PROP_INERTIA * speed)
}

/// What still accelerates and turns the airplane in level flight with these angles and
/// controls: the attack, the bank, the throttle and the three surfaces.
fn unbalance(x: [f32; 6], y: f32, tuning: &Tuning) -> [f32; 6] {
    let [attack, bank, throttle, pitch, roll, yaw] = x;
    let rotation = Quat::from_rotation_x(attack) * Quat::from_rotation_z(-bank);
    let flow = Flow {
        velocity: rotation.inverse() * (Vec3::NEG_Z * tuning.speed),
        rates: Vec3::ZERO,
        density: density(y),
    };
    let engine = aero::engine(throttle, tuning.power, -flow.velocity.z, flow.density);
    let surfaces = Surfaces { roll, pitch, yaw };
    let load = aero::load(&flow, surfaces, &engine, throttle, tuning.effects);
    let push = load.force / spec::MASS_KG + rotation.inverse() * GRAVITY;
    let turn = load.torque / spec::INERTIA;
    [push.x, push.y, push.z, turn.x, turn.y, turn.z]
}

/// The trim for level flight at the speed of `tuning`, `y` metres up, by Newton's method.
/// A speed that the engine cannot hold gives what comes nearest.
fn trim(y: f32, tuning: &Tuning) -> Trim {
    const LEAST: [f32; 6] = [-0.3, -0.3, 0.0, -1.0, -1.0, -1.0];
    const MOST: [f32; 6] = [0.3, 0.3, 1.0, 1.0, 1.0, 1.0];
    const PROBE: f32 = 1.0e-3;
    let mut x = [0.05, 0.0, 0.6, 0.0, 0.0, 0.0];
    for _ in 0..TRIM_ROUNDS {
        let now = unbalance(x, y, tuning);
        let mut slopes = [[0.0; 6]; 6];
        for i in 0..6 {
            let mut near = x;
            near[i] += PROBE;
            let there = unbalance(near, y, tuning);
            for row in 0..6 {
                slopes[row][i] = (there[row] - now[row]) / PROBE;
            }
        }
        let Some(step) = solve(slopes, now) else {
            break;
        };
        for i in 0..6 {
            x[i] = (x[i] - step[i]).clamp(LEAST[i], MOST[i]);
        }
    }
    let [attack, bank, throttle, pitch, roll, yaw] = x;
    Trim {
        attack,
        bank,
        throttle,
        surfaces: Surfaces { roll, pitch, yaw },
    }
}

pub struct Airplane {
    tuning: Tuning,
    /// What around it is solid besides the ground: the trees that are near.
    pub obstacles: Obstacles,
    /// What of it runs into them: `spec::PARTS`, or those set by hand on its model.
    pub parts: Vec<Part>,
    pose: Pose,
    /// The pose a step ago, to draw between the two.
    previous: Pose,
    /// In the world.
    velocity: Vec3,
    /// In the space of the body.
    rates: Vec3,
    pilot: Pilot,
    trim: Trim,
    /// What the engine gives, which follows the lever.
    throttle: f32,
    surfaces: Surfaces,
    /// How far the propeller is shown to have turned.
    propeller: f32,
    /// Physics time that has not been stepped yet.
    time: f32,
}

impl Airplane {
    /// Flies level from `at`, headed as a camera of this yaw. `ground` is the height of
    /// what it would hit at a place, the ground or the water: a start too near it is
    /// lifted just clear.
    pub fn new(at: Vec3, yaw: f32, tuning: Tuning, ground: &impl Fn(Vec2) -> f32) -> Self {
        let lowest = ground(Vec2::new(at.x, at.z)) - spec::WHEEL_BOTTOM_Y + START_CLEARANCE_M;
        let at = at.with_y(at.y.max(lowest));
        let pose = Pose {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
        };
        let mut airplane = Self {
            tuning,
            obstacles: Obstacles::default(),
            parts: spec::PARTS.to_vec(),
            pose,
            previous: pose,
            velocity: Vec3::ZERO,
            rates: Vec3::ZERO,
            pilot: Pilot::default(),
            trim: trim(at.y, &tuning),
            throttle: 0.0,
            surfaces: Surfaces::default(),
            propeller: 0.0,
            time: 0.0,
        };
        airplane.place(at, yaw);
        airplane
    }

    /// Puts it in steady flight at `position`, the controls as trimmed.
    fn place(&mut self, position: Vec3, yaw: f32) {
        let heading = Quat::from_rotation_y(-yaw);
        let rotation = heading
            * Quat::from_rotation_x(self.trim.attack)
            * Quat::from_rotation_z(-self.trim.bank);
        self.pose = Pose { position, rotation };
        self.previous = self.pose;
        self.velocity = heading * Vec3::NEG_Z * self.tuning.speed;
        self.rates = Vec3::ZERO;
        self.pilot = Pilot::new(self.trim.throttle);
        self.throttle = self.trim.throttle;
        self.surfaces = self.trim.surfaces;
        self.time = 0.0;
    }

    /// Lets `seconds` go by with these keys and this mouse. Returns whether it hit the
    /// ground or a tree and started again.
    pub fn update(
        &mut self,
        seconds: f32,
        controls: Controls,
        ground: &impl Fn(Vec2) -> f32,
    ) -> bool {
        let seconds = seconds.clamp(0.0, MAX_CATCH_UP);
        // It hits the rocks as it does the ground.
        let rocks = self.obstacles.rocks.clone();
        let ground = &|at: Vec2| collision::ground_with(&rocks, at, ground(at), f32::MAX);
        self.pilot.update(seconds, controls);
        self.time += seconds;
        while self.time >= STEP {
            self.time -= STEP;
            self.previous = self.pose;
            self.step();
            if self.hits(ground) {
                let at = Vec2::new(self.pose.position.x, self.pose.position.z);
                let above = Vec3::new(at.x, ground(at) + self.tuning.altitude, at.y);
                let yaw = self.yaw();
                self.place(above, yaw);
                return true;
            }
        }
        false
    }

    fn step(&mut self) {
        let lever = self.pilot.throttle();
        self.throttle += (lever - self.throttle) * (STEP / spec::ENGINE_SECONDS).min(1.0);
        let held = self.pilot.surfaces();
        let reach = (spec::FULL_CONTROL_M_S / self.speed().max(1.0))
            .powi(2)
            .min(1.0);
        // The faster it goes the more the trim raises the nose, which a push must beat.
        let pitch_reach = if held.pitch < 0.0 {
            reach.max(spec::LEAST_PUSH)
        } else {
            reach
        };
        let trimmed = self.trim.surfaces;
        self.surfaces = Surfaces {
            roll: (trimmed.roll + held.roll).clamp(-1.0, 1.0),
            pitch: (trimmed.pitch + held.pitch * pitch_reach).clamp(-1.0, 1.0),
            yaw: (trimmed.yaw + held.yaw * reach).clamp(-1.0, 1.0),
        };
        let rotation = self.pose.rotation;
        let flow = Flow {
            velocity: rotation.inverse() * self.velocity,
            rates: self.rates,
            density: density(self.pose.position.y),
        };
        let engine = aero::engine(
            self.throttle,
            self.tuning.power,
            -flow.velocity.z,
            flow.density,
        );
        let effects = self.tuning.effects;
        let load = aero::load(&flow, self.surfaces, &engine, self.throttle, effects);

        self.velocity += (GRAVITY + rotation * (load.force / spec::MASS_KG)) * STEP;
        let momentum = spec::INERTIA * self.rates + gyroscope(&engine, effects);
        self.rates += (load.torque - self.rates.cross(momentum)) / spec::INERTIA * STEP;
        self.pose.position += self.velocity * STEP;
        self.pose.rotation = (rotation * Quat::from_scaled_axis(self.rates * STEP)).normalize();
        let turns = PROP_SHOWN_TURNS * engine.rpm / spec::MAX_RPM;
        let turned = turns * std::f32::consts::TAU * STEP;
        self.propeller = (self.propeller + turned).rem_euclid(std::f32::consts::TAU);
    }

    /// Whether any part of it is in the ground or in a tree, or its numbers ran away.
    fn hits(&self, ground: &impl Fn(Vec2) -> f32) -> bool {
        !self.pose.position.is_finite()
            || spec::HULL.iter().any(|&corner| {
                let at = self.pose.position + self.pose.rotation * corner;
                at.y <= ground(Vec2::new(at.x, at.z))
            })
            || (self.obstacles)
                .struck(self.pose.position, self.pose.rotation, &self.parts)
                .is_some()
    }

    /// Gives it the parts set by hand on its model, with the disc of the propeller, or
    /// back its own.
    pub fn set_parts(&mut self, own: Option<Vec<Part>>) {
        let discs = spec::PARTS
            .into_iter()
            .filter(|part| matches!(part, Part::Disc { .. }));
        self.parts = own.map_or_else(
            || spec::PARTS.to_vec(),
            |parts| parts.into_iter().chain(discs).collect(),
        );
    }

    /// Adds the edges of what of it and around it is solid to `lines`.
    pub fn outline(&self, lines: &mut Vec<[Vec3; 2]>) {
        let pose = self.pose();
        collision::outline_parts(pose.position, pose.rotation, &self.parts, lines);
        self.obstacles.outline(pose.position, true, lines);
    }

    /// The pose between the last two physics steps.
    pub fn pose(&self) -> Pose {
        let blend = (self.time / STEP).clamp(0.0, 1.0);
        Pose {
            position: self.previous.position.lerp(self.pose.position, blend),
            rotation: self.previous.rotation.slerp(self.pose.rotation, blend),
        }
    }

    /// The yaw of a camera that looks where the nose points, or where it flies if the
    /// nose points up or down.
    pub fn yaw(&self) -> f32 {
        let nose = self.pose.rotation * Vec3::NEG_Z;
        let way = if Vec2::new(nose.x, nose.z).length() > 0.3 {
            nose
        } else {
            self.velocity
        };
        way.x.atan2(-way.z)
    }

    /// In the world, in m/s.
    pub fn velocity(&self) -> Vec3 {
        self.velocity
    }

    /// The speed through the air, in m/s.
    pub fn speed(&self) -> f32 {
        self.velocity.length()
    }

    /// Where the control surfaces are, each from -1 to 1.
    pub fn surfaces(&self) -> Surfaces {
        self.surfaces
    }

    /// The angle of the propeller, clockwise seen from the cockpit.
    pub fn propeller(&self) -> f32 {
        self.propeller
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fly(airplane: &mut Airplane, seconds: f32, controls: Controls) -> bool {
        let mut crashed = false;
        for _ in 0..(seconds * 60.0) as usize {
            crashed |= airplane.update(1.0 / 60.0, controls, &|_| 100.0);
        }
        crashed
    }

    /// Left alone it keeps the height that it started at and its heading; pushed into the
    /// ground it starts again 500 m above it, level.
    #[test]
    fn it_flies_by_itself_and_comes_back_after_a_crash() {
        let start = Vec3::new(0.0, 300.0, 0.0);
        let mut airplane = Airplane::new(start, 1.0, Tuning::default(), &|_| 100.0);
        assert_eq!(airplane.pose().position, start);
        assert!(!fly(&mut airplane, 30.0, Controls::default()));
        let at = airplane.pose().position;
        assert!((at.y - 300.0).abs() < 5.0, "{}", at.y);
        assert!((airplane.yaw() - 1.0).abs() < 0.05, "{}", airplane.yaw());
        assert!((airplane.speed() - Tuning::default().speed).abs() < 1.0);

        let mut push = Controls::default();
        push.mouse.y = -20.0;
        let crashed = (0..3_600).any(|_| airplane.update(1.0 / 60.0, push, &|_| 100.0));
        assert!(crashed);
        let pose = airplane.pose();
        assert!((pose.position.y - 600.0).abs() < 1.0);
        assert!((pose.rotation * Vec3::Y).y > 0.99);
        assert!(airplane.velocity().y.abs() < 0.5);
    }

    /// A trunk brings it down where a wing tip meets it, and not just beyond.
    #[test]
    fn a_wing_tip_catches_a_tree() {
        let start = Vec3::new(0.0, 300.0, 0.0);
        let beside = |x: f32| {
            let mut airplane = Airplane::new(start, 0.0, Tuning::default(), &|_| 100.0);
            airplane.obstacles.trunks = vec![collision::Capsule {
                from: Vec3::new(x, 100.0, -60.0),
                to: Vec3::new(x, 400.0, -60.0),
                radius: 0.2,
            }];
            fly(&mut airplane, 2.0, Controls::default())
        };
        assert!(beside(4.8) && !beside(5.8));
    }

    /// The stick held most of the way forward keeps a dive steep, however fast it gets.
    #[test]
    fn a_held_push_keeps_a_fast_dive() {
        let start = Vec3::new(0.0, 1_500.0, 0.0);
        let mut airplane = Airplane::new(start, 0.0, Tuning::default(), &|_| 100.0);
        let mut push = Controls {
            centering: 0.0,
            mouse: Vec2::new(0.0, -245.0),
            ..Controls::default()
        };
        fly(&mut airplane, 1.0 / 60.0, push);
        push.mouse = Vec2::ZERO;
        assert!(!fly(&mut airplane, 14.0, push));
        assert!(airplane.speed() * 3.6 > 400.0, "{}", airplane.speed());
        assert!((airplane.pose().rotation * Vec3::NEG_Z).y < -0.75);
    }
}
