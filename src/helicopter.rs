//! The Huey that Play flies: a rigid body that its two rotors, the air, its weight and
//! the ground under its skids move and turn.
//!
//! Metres, kilograms, seconds, newtons and radians. In the space of the body the origin
//! is the center of mass, -Z is forward, +X is right and +Y is up, along the mast: the
//! fuselage leans back from it by `spec::MAST_TILT`. No Direct3D.

mod airframe;
pub mod chase;
mod ground;
pub mod looks;
mod pilot;
pub mod rig;
mod rotor;
pub mod spec;

pub use ground::Under;
pub use pilot::Controls;

use crate::linear::solve;
use glam::{Mat3, Quat, Vec2, Vec3};
use pilot::{Felt, Hover, Pilot, Sticks, LEVELS, LEVEL_STEP_M_S};
use rotor::{Blades, Flow};

/// The physics step, in seconds: short enough for the skids and the flapping.
const STEP: f32 = 1.0 / 240.0;
/// The most time that a slow frame makes the physics catch up with.
const MAX_CATCH_UP: f32 = 0.1;
const GRAVITY_M_S2: f32 = 9.81;
/// Of the skids: four places each, and the tail skid.
const SKIDS: usize = 9;
/// A skid that meets the ground faster than the first breaks, faster than the second the
/// pilot feels it. The UH-1H manual's limit for a level landing is about 10 ft/s.
const BREAKING_M_S: f32 = 3.0;
const HARD_M_S: f32 = 1.8;
/// Rolled or pitched more than this on the ground, it goes over.
const TIPPED: f32 = 40.0 * std::f32::consts::PI / 180.0;
/// Heights of the ground under the skids that differ by more are too steep to start on.
const STEEPEST_START_M: f32 = 0.4;
/// The height over the ground of a start that cannot be on it.
const HOVER_START_M: f32 = 5.0;
/// The tail rotor turns too fast to be seen: it is drawn this much slower.
const TAIL_SHOWN: f32 = 1.7;
/// The tips of the main rotor that are checked against the ground.
const TIPS: usize = 16;
/// The rounds of the search for the trim.
const TRIM_ROUNDS: usize = 24;

/// The weight it flies at unless told otherwise: a Huey with its crew and part of its
/// fuel, which has the power to climb at once. An empty UH-1H weighs about 2,360 kg and
/// it may take off at up to 4,310 kg (9,500 lb). The report flies it at 3,946 kg.
const LIGHT_KG: f32 = 3_000.0;

/// A real Huey answers the stick slowly, which its pilot feels coming in the seat and in
/// the hand. With a mouse that is only a delay.
const AGILITY: f32 = 3.0;
/// The rotor of a Huey hangs from its hub like a seesaw: it turns the helicopter only by
/// its thrust, and when that drops the tail rotor rolls it over, often with the loss of
/// the mast. Its pilots are taught never to get there; a player would. So the hub is given
/// some stiffness: the disc turns the helicopter as with at least this many weights of
/// thrust.
const LEAST_HOLD: f32 = 1.4;
/// The disc of the rotor goes this many times faster to where the pilot wants it than it
/// would by itself, the stick going past it for a moment.
const DISC_LEAD: f32 = 1.5;

/// What may be changed of the helicopter.
#[derive(Clone, Copy)]
pub struct Tuning {
    pub mass_kg: f32,
    /// A factor of the power of the engine.
    pub power: f32,
    /// How many times more easily than a real one it turns: its inertia, the delay of its
    /// disc and the hold of its stabilizer bar are divided by it.
    pub agility: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            mass_kg: LIGHT_KG,
            power: 1.0,
            agility: AGILITY,
        }
    }
}

/// Where the body is.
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
    RolledOver,
    Water,
}

/// The height of the air, as the engine and the rotors feel it, `y` metres up.
fn density(y: f32) -> f32 {
    rotor::SEA_DENSITY * (-y.max(0.0) / 8_500.0).exp()
}

fn inertia(tuning: &Tuning) -> Mat3 {
    let real = Mat3::from_cols(
        Vec3::new(spec::PITCH_INERTIA, 0.0, 0.0),
        Vec3::new(0.0, spec::YAW_INERTIA, -spec::ROLL_YAW_PRODUCT),
        Vec3::new(0.0, -spec::ROLL_YAW_PRODUCT, spec::ROLL_INERTIA),
    );
    real * (1.0 / tuning.agility)
}

/// From the axes of `rotor` (forward, right, down) to those of the body.
fn to_body(v: Vec3) -> Vec3 {
    Vec3::new(v.y, -v.z, -v.x)
}

fn from_body(v: Vec3) -> Vec3 {
    Vec3::new(-v.z, v.x, -v.y)
}

/// The turn of rates and moments is that of vectors, but yaw is about the axis down.
fn attitude_of(rotation: Quat) -> (f32, f32, f32) {
    let forward = rotation * Vec3::NEG_Z;
    let right = rotation * Vec3::X;
    let up = rotation * Vec3::Y;
    let pitch = forward.y.clamp(-1.0, 1.0).asin();
    let roll = (-right.y).atan2(up.y);
    // Upright, the nose gives the heading; on its nose or its tail, the top does.
    let ahead = if Vec2::new(forward.x, forward.z).length() > 0.2 {
        forward
    } else {
        -up * forward.y.signum()
    };
    (pitch, roll, ahead.x.atan2(-ahead.z))
}

fn level(heading: f32, pitch: f32, roll: f32) -> Quat {
    Quat::from_rotation_y(-heading) * Quat::from_rotation_x(pitch) * Quat::from_rotation_z(-roll)
}

/// The rotation of the fuselage for that of the body.
fn fuselage_of(body: Quat) -> Quat {
    body * Quat::from_rotation_x(spec::MAST_TILT)
}

/// The places that bear on the ground, in the space of the body.
fn skid_places() -> [Vec3; SKIDS] {
    let tilt = Quat::from_rotation_x(spec::MAST_TILT);
    std::array::from_fn(|i| {
        let place = match spec::SKID_BACK_M.get(i / 2) {
            Some(&back) => {
                let side = if i % 2 == 0 { -1.0 } else { 1.0 };
                Vec3::new(side * spec::SKID_HALF_TRACK_M, spec::SKID_BOTTOM_Y, back)
            }
            None => spec::TAIL_SKID,
        };
        tilt * place
    })
}

/// What the rotor, the tail and the air do, in the axes of `rotor`.
struct Aero {
    force: Vec3,
    /// With the torque that the shaft gives the airframe.
    moment: Vec3,
    main: rotor::MainRotor,
    tail: f32,
    /// The yawing moment of the air on the airframe.
    airframe_yaw: f32,
}

fn aero(
    flow: &Flow,
    blades: &Blades,
    ground: f32,
    sticks: &Sticks,
    shaft: f32,
    weight: f32,
) -> Aero {
    let main = rotor::main_rotor(flow, blades, ground);
    let pitch = (spec::TAIL_PITCH_CENTER + spec::TAIL_PITCH_PER_INCH * sticks.pedal)
        .clamp(spec::TAIL_PITCH_STOPS.0, spec::TAIL_PITCH_STOPS.1);
    let tail = rotor::tail_thrust(flow, blades.speed, pitch);
    let (force, moment) = airframe::load(flow, blades.induced, sticks.long);
    let hold = (LEAST_HOLD * weight - main.thrust).max(0.0) * spec::HUB_UP_M;
    let held = Vec3::new(blades.a1s, -blades.b1s, 0.0) * hold;
    // (39) to (41): the tail rotor behind and above the center of mass.
    let tail_moment = Vec3::new(
        spec::TAIL_ROTOR_UP_M * tail,
        0.0,
        -spec::TAIL_ROTOR_BACK_M * tail,
    );
    Aero {
        force: main.force + force + Vec3::Y * tail,
        moment: main.moment + held + moment + tail_moment + Vec3::Z * shaft,
        airframe_yaw: moment.z,
        main,
        tail,
    }
}

/// The controls and the attitude of level flight.
type Trim = [f32; 6];

/// Those with which it flies level at `speed` ahead, `y` metres up, by Newton's method
/// from a guess of them and of the velocity that the rotor then gives the air: pitch,
/// roll, then the collective, the stick and the pedals in inches.
fn trim(y: f32, speed: f32, tuning: &Tuning, (guess, induced): (Trim, f32)) -> (Trim, f32) {
    const LEAST: Trim = [-0.4, -0.3, 0.0, -6.0, -6.0, -2.7];
    const MOST: Trim = [0.3, 0.3, 11.0, 6.0, 6.0, 4.0];
    const PROBE: f32 = 1.0e-3;
    let induced = std::cell::Cell::new(induced);
    let unbalance = |x: Trim| {
        let [pitch, roll, collective, long, lat, pedal] = x;
        let sticks = Sticks {
            collective,
            long,
            lat,
            pedal,
        };
        let rotation = level(0.0, pitch, roll);
        let flow = Flow {
            velocity: from_body(rotation.inverse() * Vec3::NEG_Z * speed),
            rates: Vec3::ZERO,
            density: density(y),
        };
        let mut blades = Blades {
            collective: spec::COLLECTIVE_PER_INCH * collective,
            a1s: spec::LAT_CYCLIC_PER_INCH * lat + spec::LAT_RIGGING,
            b1s: spec::LONG_CYCLIC_PER_INCH * long + spec::LONG_RIGGING,
            speed: spec::ROTOR_RAD_S,
            induced: induced.get(),
        };
        for _ in 0..40 {
            let target = rotor::main_rotor(&flow, &blades, 1.0).induced;
            blades.induced += 0.3 * (target - blades.induced);
        }
        induced.set(blades.induced);
        let torque = rotor::main_rotor(&flow, &blades, 1.0).torque;
        let aero = aero(
            &flow,
            &blades,
            1.0,
            &sticks,
            torque,
            tuning.mass_kg * GRAVITY_M_S2,
        );
        let weight = rotation.inverse() * Vec3::NEG_Y * GRAVITY_M_S2;
        let push = to_body(aero.force) / tuning.mass_kg + weight;
        let turn = inertia(tuning).inverse() * to_body(aero.moment);
        [push.x, push.y, push.z, turn.x, turn.y, turn.z]
    };
    let mut x = guess;
    for _ in 0..TRIM_ROUNDS {
        let now = unbalance(x);
        let mut slopes = [[0.0; 6]; 6];
        for i in 0..6 {
            let mut near = x;
            near[i] += PROBE;
            let there = unbalance(near);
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
    (x, induced.get())
}

/// How it hovers `y` metres up and flies level from there, and the velocity that the rotor
/// gives the air in a hover.
fn learn(y: f32, tuning: &Tuning) -> (Hover, f32) {
    let mut last = trim(y, 0.0, tuning, ([0.0, -0.04, 5.0, -2.5, 0.0, -0.5], 14.0));
    let ([pitch, roll, collective, long, lat, pedal], induced) = last;
    let mut level = [Vec2::new(collective / spec::COLLECTIVE_TRAVEL_IN, pitch); LEVELS];
    for (i, flight) in level.iter_mut().enumerate().skip(1) {
        last = trim(y, i as f32 * LEVEL_STEP_M_S, tuning, last);
        *flight = Vec2::new(last.0[2] / spec::COLLECTIVE_TRAVEL_IN, last.0[0]);
    }
    let sticks = Sticks {
        collective,
        long,
        lat,
        pedal,
    };
    let hover = Hover {
        sticks,
        pitch,
        roll,
        level,
    };
    (hover, induced)
}

pub struct Helicopter {
    tuning: Tuning,
    start: Start,
    hover: Hover,
    pose: Pose,
    /// The pose a step ago, to draw between the two.
    previous: Pose,
    /// In the world.
    velocity: Vec3,
    /// In the space of the body.
    rates: Vec3,
    /// How fast they change, in the axes of `rotor`.
    turning: Vec3,
    pilot: Pilot,
    sticks: Sticks,
    blades: Blades,
    /// What the stabilizer bar adds to the cyclic: to the right and forward.
    bar: Vec2,
    /// The power that the engine gives, in W.
    power: f32,
    /// The torque of the engine, and that which turns the main rotor, in N·m.
    engine_torque: f32,
    shaft_torque: f32,
    /// The torque that turning both rotors takes.
    load: f32,
    /// The yawing moment of the air on the airframe.
    airframe_yaw: f32,
    /// Where the blades of the two rotors are.
    azimuth: f32,
    tail_azimuth: f32,
    anchors: [Option<Vec3>; SKIDS],
    /// The force that the ground bears it up with.
    lifting: f32,
    /// The thrust of the main rotor, in weights.
    load_factor: f32,
    vortex: f32,
    /// Since the start, for what shakes.
    clock: f32,
    crashed: Option<Crash>,
    since_crash: f32,
    since_hard: f32,
    /// Physics time that has not been stepped yet.
    time: f32,
}

impl Helicopter {
    /// Starts as `start` says, with the engine running and the rotor at full speed.
    /// `under` is what is below a place. A start on water or on a steep slope is in the
    /// air instead.
    pub fn new(start: Start, tuning: Tuning, under: &impl Fn(Vec2) -> Under) -> Self {
        let pose = Pose {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
        };
        let mut helicopter = Self {
            tuning,
            start,
            hover: Hover::default(),
            pose,
            previous: pose,
            velocity: Vec3::ZERO,
            rates: Vec3::ZERO,
            turning: Vec3::ZERO,
            pilot: Pilot::default(),
            sticks: Sticks::default(),
            blades: Blades::default(),
            bar: Vec2::ZERO,
            power: 0.0,
            engine_torque: 0.0,
            shaft_torque: 0.0,
            load: 0.0,
            airframe_yaw: 0.0,
            azimuth: 0.0,
            tail_azimuth: 0.0,
            anchors: [None; SKIDS],
            lifting: 0.0,
            load_factor: 1.0,
            vortex: 0.0,
            clock: 0.0,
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
        // On its skids the fuselage is level, and the mast leans forward.
        let standing = Quat::from_rotation_y(-yaw) * Quat::from_rotation_x(-spec::MAST_TILT);
        let places = skid_places().map(|place| standing * place);
        let grounds = places.map(|place| under(plane + Vec2::new(place.x, place.z)));
        // Not the tail skid, which is well above the two others.
        let low = grounds[..SKIDS - 1].iter().map(|under| under.height);
        let high = low.clone().fold(f32::MIN, f32::max);
        let steep = high - low.fold(f32::MAX, f32::min) > STEEPEST_START_M;
        let wet = grounds.iter().any(|under| under.water);
        let (hover, induced) = learn(at.y, &self.tuning);
        let flying = flying || steep || wet;
        let (position, rotation) = if flying {
            let lowest = under(plane).height + HOVER_START_M;
            (
                at.with_y(at.y.max(lowest)),
                level(yaw, hover.pitch, hover.roll),
            )
        } else {
            let height = places
                .iter()
                .zip(&grounds)
                .map(|(place, under)| under.height - place.y)
                .fold(f32::MIN, f32::max);
            (at.with_y(height), standing)
        };
        self.hover = hover;
        self.pose = Pose { position, rotation };
        self.previous = self.pose;
        self.velocity = Vec3::ZERO;
        self.rates = Vec3::ZERO;
        self.turning = Vec3::ZERO;
        let lever = if flying {
            hover.sticks.collective / spec::COLLECTIVE_TRAVEL_IN
        } else {
            0.0
        };
        self.pilot = Pilot::new(hover, lever, flying, yaw);
        let pedal = if flying { hover.sticks.pedal } else { 1.5 };
        self.sticks = Sticks {
            collective: lever * spec::COLLECTIVE_TRAVEL_IN,
            pedal,
            ..hover.sticks
        };
        self.blades = Blades {
            collective: spec::COLLECTIVE_PER_INCH * self.sticks.collective,
            a1s: spec::LAT_CYCLIC_PER_INCH * self.sticks.lat + spec::LAT_RIGGING,
            b1s: spec::LONG_CYCLIC_PER_INCH * self.sticks.long + spec::LONG_RIGGING,
            speed: spec::ROTOR_RAD_S,
            induced: if flying { induced } else { 0.0 },
        };
        self.bar = Vec2::ZERO;
        let flow = self.flow();
        let torque = rotor::main_rotor(&flow, &self.blades, 1.0).torque;
        let tail = torque / spec::TAIL_ROTOR_BACK_M;
        let taken = rotor::tail_power(&flow, spec::ROTOR_RAD_S, tail) + spec::ACCESSORY_W;
        self.shaft_torque = torque;
        self.power = torque * spec::ROTOR_RAD_S + taken;
        self.engine_torque = self.power / spec::ROTOR_RAD_S;
        self.load = self.engine_torque;
        self.airframe_yaw = 0.0;
        self.anchors = [None; SKIDS];
        self.lifting = if flying {
            0.0
        } else {
            self.tuning.mass_kg * GRAVITY_M_S2
        };
        self.load_factor = if flying { 1.0 } else { 0.0 };
        self.vortex = 0.0;
        self.time = 0.0;
    }

    fn flow(&self) -> Flow {
        Flow {
            velocity: from_body(self.pose.rotation.inverse() * self.velocity),
            rates: from_body(self.rates),
            density: density(self.pose.position.y),
        }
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
        self.pilot.take(seconds, &controls);
        self.since_crash += seconds;
        self.since_hard += seconds;
        self.time += seconds;
        while self.time >= STEP {
            self.time -= STEP;
            self.previous = self.pose;
            if let Some(crash) = self.step(&controls, under) {
                self.crashed = Some(crash);
                self.since_crash = 0.0;
                self.place(under);
                return true;
            }
        }
        false
    }

    /// The cyclic and the pedals that turn it with the angular acceleration `push`, in
    /// roll, pitch and yaw: from where the disc is and what it does now, how much more it
    /// has to lean.
    fn work(&self, push: Vec3, flow: &Flow) -> Sticks {
        let ease = 1.0 / self.tuning.agility;
        let weight = self.tuning.mass_kg * GRAVITY_M_S2;
        let lever = self.load_factor.max(LEAST_HOLD) * weight * spec::HUB_UP_M;
        let more = (push - self.turning) * (DISC_LEAD * ease / lever);
        let right = self.blades.a1s + more.x * spec::ROLL_INERTIA;
        let forward = self.blades.b1s - more.y * spec::PITCH_INERTIA;
        let yaw = push.z * spec::YAW_INERTIA * ease;
        let needed = (self.shaft_torque + self.airframe_yaw - yaw) / spec::TAIL_ROTOR_BACK_M;
        let pitch = rotor::tail_pitch_for(flow, self.blades.speed, needed);
        Sticks {
            collective: 0.0,
            lat: (right - self.bar.x - spec::LAT_RIGGING) / spec::LAT_CYCLIC_PER_INCH,
            long: (forward - self.bar.y - spec::LONG_RIGGING) / spec::LONG_CYCLIC_PER_INCH,
            pedal: ((pitch - spec::TAIL_PITCH_CENTER) / spec::TAIL_PITCH_PER_INCH)
                .clamp(spec::PEDAL_STOPS_IN.0, spec::PEDAL_STOPS_IN.1),
        }
    }

    fn step(&mut self, controls: &Controls, under: &impl Fn(Vec2) -> Under) -> Option<Crash> {
        self.clock += STEP;
        let flow = self.flow();
        let omega = self.blades.speed;
        let rotation = self.pose.rotation;
        let position = self.pose.position;
        let weight = self.tuning.mass_kg * GRAVITY_M_S2;

        // The pilot.
        let (pitch, roll, heading) = attitude_of(rotation);
        let ground = under(Vec2::new(position.x, position.z)).height;
        let felt = Felt {
            pitch,
            roll,
            heading,
            rates: flow.rates,
            ahead: flow.velocity.x,
            sideways: flow.velocity.y,
            height: position.y + spec::SKID_BOTTOM_Y - ground,
            climb: self.velocity.y,
            load_factor: self.load_factor,
            on_skids: self.lifting / weight,
            rotor: omega / spec::ROTOR_RAD_S,
            torque: self.load * spec::ROTOR_RAD_S / spec::TRANSMISSION_W,
        };
        let mut pilot = self.pilot;
        self.sticks = pilot.step(STEP, controls, &felt, |push| self.work(push, &flow));
        self.pilot = pilot;

        // The swashplate, the bar and the rotor's delay. (27), (29) to (34).
        let collective = spec::COLLECTIVE_PER_INCH * self.sticks.collective;
        self.blades.collective +=
            (collective - self.blades.collective) * STEP / spec::COLLECTIVE_SECONDS;
        let swash = Vec2::new(
            spec::LAT_CYCLIC_PER_INCH * self.sticks.lat + spec::LAT_RIGGING + self.bar.x,
            spec::LONG_CYCLIC_PER_INCH * self.sticks.long + spec::LONG_RIGGING + self.bar.y,
        );
        let agility = self.tuning.agility;
        let follow = STEP * agility / rotor::flap_seconds(omega, flow.density);
        self.blades.a1s += (swash.x - self.blades.a1s) * follow;
        self.blades.b1s += (swash.y - self.blades.b1s) * follow;
        let given = Vec2::new(-flow.rates.x, flow.rates.y) * (spec::BAR_GAIN_S / agility);
        self.bar += (given - self.bar) * STEP / spec::BAR_SECONDS;

        // The rotors and the air.
        let hub = position + rotation * (Vec3::Y * spec::HUB_UP_M);
        let height = hub.y - under(Vec2::new(hub.x, hub.z)).height;
        let ground = rotor::ground_effect(height);
        let aero = aero(
            &flow,
            &self.blades,
            ground,
            &self.sticks,
            self.shaft_torque,
            weight,
        );
        self.blades.induced +=
            (aero.main.induced - self.blades.induced) * STEP / spec::INFLOW_SECONDS;
        self.airframe_yaw = aero.airframe_yaw;
        self.load_factor = aero.main.thrust / weight;
        self.vortex = aero.main.vortex;
        // In its own vortex ring the rotor shakes, and its lift comes and goes.
        let shake = |rate: f32| (self.clock * rate).sin() * (self.clock * rate * 0.37).sin();
        let mut force = aero.force;
        let mut moment = aero.moment;
        force.z -= 0.18 * self.vortex * aero.main.thrust * shake(27.0);
        moment.x += 3_000.0 * self.vortex * shake(19.0);
        moment.y += 6_000.0 * self.vortex * shake(14.0);

        // The engine, held to its speed by the governor, which a freewheel lets the
        // rotor outrun.
        let turning = omega / spec::ROTOR_RAD_S;
        let taken = rotor::tail_power(&flow, omega, aero.tail) + spec::ACCESSORY_W * turning;
        let load = aero.main.torque + taken / omega;
        self.load = load;
        let most = spec::ENGINE_W * self.tuning.power * (flow.density / rotor::SEA_DENSITY);
        let asked = load * omega + spec::GOVERNOR_W_PER_RAD_S * (spec::ROTOR_RAD_S - omega);
        self.power += (asked.clamp(0.0, most) - self.power) * STEP / spec::ENGINE_SECONDS;
        self.engine_torque = self.power / omega;
        self.shaft_torque = self.engine_torque - taken / omega;
        self.blades.speed = (omega + (self.engine_torque - load) / spec::ROTOR_INERTIA * STEP)
            .clamp(0.3 * spec::ROTOR_RAD_S, 1.25 * spec::ROTOR_RAD_S);

        // The ground under the skids.
        let places = skid_places();
        let points = places.map(|place| ground::Point {
            at: position + rotation * place,
            velocity: self.velocity + rotation * self.rates.cross(place),
        });
        let touch = ground::skids(&points, &mut self.anchors, position, under);
        self.lifting = touch.lifting;

        // The body.
        let push = (rotation * to_body(force) + touch.force) / self.tuning.mass_kg;
        self.velocity += (push + Vec3::NEG_Y * GRAVITY_M_S2) * STEP;
        let torque = to_body(moment) + rotation.inverse() * touch.torque;
        let inertia = inertia(&self.tuning);
        let turning = inertia.inverse() * (torque - self.rates.cross(inertia * self.rates));
        self.turning = from_body(turning);
        self.rates += turning * STEP;
        self.pose.position += self.velocity * STEP;
        self.pose.rotation = (rotation * Quat::from_scaled_axis(self.rates * STEP)).normalize();
        let turned = self.blades.speed * STEP;
        self.azimuth = (self.azimuth + turned).rem_euclid(std::f32::consts::TAU);
        self.tail_azimuth =
            (self.tail_azimuth + turned * TAIL_SHOWN).rem_euclid(std::f32::consts::TAU);

        if touch.impact > HARD_M_S {
            self.since_hard = 0.0;
        }
        self.hits(&touch, under)
    }

    /// What broke it, if anything did.
    fn hits(&self, touch: &ground::Touch, under: &impl Fn(Vec2) -> Under) -> Option<Crash> {
        let Pose { position, rotation } = self.pose;
        if !position.is_finite() || !rotation.is_finite() {
            return Some(Crash::Struck);
        }
        if touch.wet {
            return Some(Crash::Water);
        }
        if touch.impact > BREAKING_M_S {
            return Some(Crash::HardLanding);
        }
        let (pitch, roll, _) = attitude_of(fuselage_of(rotation));
        if touch.lifting > 0.0 && (pitch.abs() > TIPPED || roll.abs() > TIPPED) {
            return Some(Crash::RolledOver);
        }
        let in_ground = |place: Vec3| {
            let at = position + rotation * place;
            let under = under(Vec2::new(at.x, at.z));
            (at.y < under.height).then_some(under)
        };
        let tilt = Quat::from_rotation_x(spec::MAST_TILT);
        if let Some(under) = spec::HARD_POINTS
            .iter()
            .find_map(|&point| in_ground(tilt * point))
        {
            return Some(if under.water {
                Crash::Water
            } else {
                Crash::Struck
            });
        }
        let radius = spec::ROTOR_RADIUS_M;
        let struck = (0..TIPS).any(|i| {
            let (sin, cos) = (std::f32::consts::TAU * i as f32 / TIPS as f32).sin_cos();
            let (ahead, right) = (radius * cos, radius * sin);
            let down = self.blades.b1s * ahead + self.blades.a1s * right - radius * spec::CONING;
            in_ground(Vec3::new(right, spec::HUB_UP_M - down, -ahead)).is_some()
        });
        struck.then_some(Crash::RotorStrike)
    }

    /// The pose of the body between the last two physics steps.
    pub fn pose(&self) -> Pose {
        let blend = (self.time / STEP).clamp(0.0, 1.0);
        Pose {
            position: self.previous.position.lerp(self.pose.position, blend),
            rotation: self.previous.rotation.slerp(self.pose.rotation, blend),
        }
    }

    /// The pose of the fuselage, which the mast leans forward in.
    pub fn fuselage(&self) -> Pose {
        let pose = self.pose();
        Pose {
            position: pose.position,
            rotation: fuselage_of(pose.rotation),
        }
    }

    /// The heading of the nose.
    pub fn yaw(&self) -> f32 {
        attitude_of(self.pose().rotation).2
    }

    /// The speed through the air, in m/s.
    pub fn speed(&self) -> f32 {
        self.velocity.length()
    }

    /// The speed up, in m/s.
    pub fn climb(&self) -> f32 {
        self.velocity.y
    }

    /// Where the collective lever is, from 0 to 1.
    pub fn collective(&self) -> f32 {
        self.pilot.lever()
    }

    /// The torque of the engine, as a part of what the transmission is rated for.
    pub fn torque(&self) -> f32 {
        self.engine_torque * spec::ROTOR_RAD_S / spec::TRANSMISSION_W
    }

    /// In turns a minute.
    pub fn rotor_rpm(&self) -> f32 {
        self.blades.speed * 30.0 / std::f32::consts::PI
    }

    /// The thrust of the main rotor, in weights.
    pub fn load_factor(&self) -> f32 {
        self.load_factor
    }

    /// How deep in its vortex ring the rotor is, from 0 to 1.
    pub fn vortex(&self) -> f32 {
        self.vortex
    }

    pub fn on_ground(&self) -> bool {
        self.lifting > 0.5 * self.tuning.mass_kg * GRAVITY_M_S2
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

    /// The incidence of the horizontal stabilizer, which the stick moves.
    pub fn elevator(&self) -> f32 {
        airframe::stabilizer_incidence(self.sticks.long)
    }

    /// How far the disc of the rotor leans from the mast: to the right and forward.
    pub fn disc(&self) -> (f32, f32) {
        (self.blades.a1s, self.blades.b1s)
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
        Helicopter::new(start, Tuning::default(), &flat)
    }

    /// Flies for `seconds` with what `controls` says at each frame, without crashing.
    fn fly(
        helicopter: &mut Helicopter,
        seconds: f32,
        mut controls: impl FnMut(&Helicopter) -> Controls,
    ) {
        for _ in 0..(seconds / FRAME).round() as usize {
            let controls = controls(helicopter);
            let crashed = helicopter.update(FRAME, controls, &flat);
            assert!(!crashed, "{:?}", helicopter.crashed_within(1.0));
        }
    }

    /// The trim is right: a hover left alone stays where it is.
    #[test]
    fn a_hover_left_alone_stays_put() {
        let mut helicopter = at(100.0, true);
        fly(&mut helicopter, 20.0, |_| Controls::default());
        let position = helicopter.pose().position;
        assert!(
            position.distance(Vec3::new(0.0, 100.0, 0.0)) < 1.0,
            "{position}"
        );
        assert!(helicopter.yaw().abs() < 0.05, "{}", helicopter.yaw());
    }

    /// The collective lifts it off its skids without going past the torque of the
    /// transmission, and it can be set down again.
    #[test]
    fn it_lifts_off_and_lands() {
        let mut helicopter = at(0.0, false);
        fly(&mut helicopter, 2.0, |_| Controls::default());
        assert!(helicopter.on_ground());

        let pull = Controls {
            collective: 1.0,
            ..Controls::default()
        };
        fly(&mut helicopter, 6.0, |_| pull);
        assert!(!helicopter.on_ground());
        assert!(helicopter.climb() > 6.0, "{}", helicopter.climb());
        assert!(helicopter.torque() < 1.05, "{}", helicopter.torque());
        // Let go, it stays at the height it has come to.
        fly(&mut helicopter, 8.0, |_| Controls::default());
        let height = helicopter.pose().position.y;
        fly(&mut helicopter, 4.0, |_| Controls::default());
        let drifted = (helicopter.pose().position.y - height).abs();
        assert!(drifted < 1.0, "{drifted}");

        // S lowers it gently enough near the ground to be held until the skids are down.
        fly(&mut helicopter, 90.0, |_| Controls {
            collective: -1.0,
            ..Controls::default()
        });
        assert!(helicopter.on_ground());
        assert!(helicopter.velocity.length() < 0.1);
    }

    /// The mouse pushed away lowers the nose and moved to the right banks right, D turns
    /// right for as long as it is held, at speed too, and a movement of the mouse and its
    /// opposite leave the helicopter level.
    #[test]
    fn the_controls_do_what_they_say() {
        let moved = |stick: Vec2, pedals: f32| {
            let mut helicopter = at(100.0, true);
            fly(&mut helicopter, 1.0, |_| Controls {
                stick,
                pedals,
                ..Controls::default()
            });
            fly(&mut helicopter, 1.0, |_| Controls::default());
            attitude_of(helicopter.pose().rotation)
        };
        let still = moved(Vec2::ZERO, 0.0);
        assert!(moved(Vec2::new(0.0, -4.0), 0.0).0 < still.0 - 0.1);
        assert!(moved(Vec2::new(4.0, 0.0), 0.0).1 > still.1 + 0.1);
        assert!(moved(Vec2::ZERO, 1.0).2 > still.2 + 0.2);
        assert!(moved(Vec2::ZERO, -1.0).2 < still.2 - 0.2);

        let mut helicopter = at(300.0, true);
        let push = Controls {
            stick: Vec2::new(0.0, -4.0),
            ..Controls::default()
        };
        fly(&mut helicopter, 1.0, |_| push);
        fly(&mut helicopter, 14.0, |_| Controls::default());
        assert!(helicopter.speed() > 20.0, "{}", helicopter.speed());
        let mut turned = 0.0;
        let mut last = helicopter.yaw();
        fly(&mut helicopter, 30.0, |helicopter| {
            turned += (helicopter.yaw() - last + std::f32::consts::PI)
                .rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            last = helicopter.yaw();
            Controls {
                pedals: 1.0,
                ..Controls::default()
            }
        });
        assert!(turned > std::f32::consts::TAU, "{turned}");

        // W let go at speed takes the load off the rotor, which must not roll it over.
        let mut helicopter = at(300.0, true);
        fly(&mut helicopter, 1.0, |_| push);
        for collective in [0.0, 1.0, 0.0, -1.0] {
            fly(&mut helicopter, 6.0, |helicopter| {
                let roll = attitude_of(helicopter.pose().rotation).1;
                assert!(roll.abs() < 0.05, "{roll}");
                Controls {
                    collective,
                    ..Controls::default()
                }
            });
        }

        let mut helicopter = at(100.0, true);
        for side in [50.0, -50.0] {
            fly(&mut helicopter, 0.2, |_| Controls {
                stick: Vec2::new(side, 0.0),
                ..Controls::default()
            });
        }
        fly(&mut helicopter, 4.0, |_| Controls::default());
        let roll = attitude_of(helicopter.pose().rotation).1;
        assert!((roll - still.1).abs() < 0.05, "{roll}");
    }
}
