//! The numbers of the Jeep: a Wrangler Rubicon with four doors (JL), its V6 of 3.6 litres
//! and its automatic gearbox of eight speeds.
//!
//! From the sheet of the manufacturer: the mass and how it is shared, the wheelbase, the
//! track, the size, the ground clearance, the tires (LT285/70R17), the turning circle, the
//! power, the torque and the ratios. The rates of the springs are those that owners give
//! for the factory's. The grip is set by the 0.73 g sideways that the press measured on
//! a four-door with this engine. The rest is estimated. The real one has solid axles: here
//! the wheels are independent, which is what was asked for.

use crate::collision::Cuboid;
use glam::Vec3;

const GRAVITY: f32 = 9.81;

/// Ready to drive, 2 097 kg, with a driver.
pub const MASS_KG: f32 = 2_172.0;
/// What goes up and down with one wheel.
pub const WHEEL_MASS_KG: f32 = 50.0;
/// What the springs carry.
pub const SPRUNG_KG: f32 = MASS_KG - 4.0 * WHEEL_MASS_KG;
/// The share of the weight that is on the front wheels.
const FRONT_SHARE: f32 = 0.53;
/// About the right, up and rear axes.
pub const INERTIA: Vec3 = Vec3::new(3_300.0, 3_500.0, 850.0);

pub const WHEELBASE_M: f32 = 3.008;
const TRACK_M: f32 = 1.636;
pub const HEIGHT_M: f32 = 1.868;
/// The center of mass, over level ground at rest.
pub const CENTER_HEIGHT_M: f32 = 0.75;

pub const TIRE_RADIUS_M: f32 = 0.415;
pub const TIRE_WIDTH_M: f32 = 0.285;
pub const TIRE_STIFFNESS: f32 = 280_000.0;
pub const TIRE_DAMPING: f32 = 1_500.0;
/// Squeezed by more than this, the tire touches its rim.
pub const TIRE_SQUEEZE_M: f32 = 0.10;
pub const RIM_STIFFNESS: f32 = 1_500_000.0;
/// The most that a tire pushes for a unit of load, in any direction: an all-terrain tire on
/// dry ground that carries its share of the weight. A tire that carries more grips less
/// for each unit, so an axle that leans on its outer wheel holds less in a turn.
pub fn grip(load: f32) -> f32 {
    let share = 4.0 * load / (GRAVITY * MASS_KG);
    0.85 - 0.08 * (share - 1.0).clamp(-1.0, 3.0)
}
pub const ROLLING_RESISTANCE: f32 = 0.02;
/// Of a wheel with its tire, about its axle.
pub const WHEEL_INERTIA: f32 = 2.8;

/// How far a hub goes from where it is at rest, up and down.
pub const BUMP_M: f32 = 0.12;
pub const DROOP_M: f32 = 0.13;
/// The rubber stops at both ends.
const STOP_STIFFNESS: f32 = 400_000.0;
const STOP_DAMPING: f32 = 6_000.0;

/// Where a hub is in the body at rest: `side` is -1 on the left and 1 on the right.
pub fn hub_rest(front: bool, side: f32) -> Vec3 {
    let share = if front {
        FRONT_SHARE - 1.0
    } else {
        FRONT_SHARE
    };
    let squeezed = GRAVITY * MASS_KG * axle_share(front) * 0.5 / TIRE_STIFFNESS;
    Vec3::new(
        side * 0.5 * TRACK_M,
        TIRE_RADIUS_M - squeezed - CENTER_HEIGHT_M,
        WHEELBASE_M * share,
    )
}

fn axle_share(front: bool) -> f32 {
    if front {
        FRONT_SHARE
    } else {
        1.0 - FRONT_SHARE
    }
}

/// The force between the body and a hub, which pushes them apart: the spring, the shock
/// absorber and the stops. `closing` is the speed at which they come together, and
/// `stiffness` is a factor of the rate of the spring.
pub fn suspension(front: bool, travel: f32, closing: f32, stiffness: f32) -> f32 {
    // 125 and 174 lb/in.
    let rate = stiffness * if front { 21_900.0 } else { 30_500.0 };
    let carried = GRAVITY * SPRUNG_KG * axle_share(front) * 0.5;
    let damping = if travel > BUMP_M {
        STOP_DAMPING
    } else if closing > 0.0 {
        1_900.0
    } else {
        3_000.0
    };
    let stop = (travel - BUMP_M).max(0.0) + (travel + DROOP_M).min(0.0);
    carried + rate * travel + damping * closing + STOP_STIFFNESS * stop
}

/// The force of a sway bar for a metre between the two hubs.
pub fn sway_bar(front: bool) -> f32 {
    if front {
        20_000.0
    } else {
        10_000.0
    }
}

/// The turning circle is 11.8 m.
pub const MAX_STEER: f32 = 36.0 * std::f32::consts::PI / 180.0;
/// At speed the steering stops at this sideways acceleration, the most that the tires give,
/// and a little farther for their slip.
pub const STEER_ACCEL: f32 = 7.0;
pub const STEER_SLIP: f32 = 1.5 * std::f32::consts::PI / 180.0;
/// The time that a held key takes to turn the wheels all the way, and to let them back.
pub const STEER_SECONDS: f32 = 0.7;
pub const UNSTEER_SECONDS: f32 = 0.4;

/// Newton-metres by turns per minute, at full throttle: 353 at 4 800, and 213 kW at 6 400.
pub const ENGINE_TORQUE: [(f32, f32); 7] = [
    (600.0, 180.0),
    (1_000.0, 235.0),
    (2_000.0, 300.0),
    (3_000.0, 325.0),
    (4_800.0, 353.0),
    (6_400.0, 317.0),
    (6_600.0, 0.0),
];
pub const IDLE_RPM: f32 = 700.0;
/// The torque converter lets the engine turn this fast while the vehicle stands still.
pub const STALL_RPM: f32 = 2_300.0;
/// What the converter adds to the torque then.
pub const CONVERTER_GAIN: f32 = 0.9;
/// What the engine takes at 3 000 turns per minute when the pedal is up.
pub const ENGINE_BRAKE: f32 = 40.0;
pub const GEARS: [f32; 8] = [4.71, 3.13, 2.10, 1.67, 1.28, 1.00, 0.84, 0.67];
pub const REVERSE_GEAR: f32 = 3.30;
pub const AXLE_RATIO: f32 = 4.10;
pub const EFFICIENCY: f32 = 0.85;
/// What turns with the gearbox, on the side of the engine.
pub const SHAFT_INERTIA: f32 = 0.03;
/// What the front and rear shafts, and the two wheels of an axle, exchange for a radian
/// per second between them. The transfer case locks the shafts together; the
/// differentials are nearly open.
pub const TRANSFER_COUPLING: f32 = 250.0;
pub const AXLE_COUPLING: f32 = 40.0;
/// The engine pushes no more past these speeds, in m/s.
pub const TOP_SPEED: f32 = 160.0 / 3.6;
pub const TOP_REVERSE_SPEED: f32 = 30.0 / 3.6;

pub const FRONT_BRAKE: f32 = 3_200.0;
pub const REAR_BRAKE: f32 = 1_900.0;
pub const HANDBRAKE: f32 = 2_800.0;

/// Half the density of the air, by the drag coefficient, by the area of the front.
pub const AIR_DRAG: f32 = 0.82;
/// The same for water, over the height of the vehicle, and at low speed.
pub const WATER_DRAG_SQUARE: f32 = 1_400.0;
pub const WATER_DRAG: f32 = 1_500.0;
pub const WATER_TURN_DRAG: f32 = 4_000.0;

pub const HULL_STIFFNESS: f32 = 250_000.0;
pub const HULL_DAMPING: f32 = 8_000.0;
pub const HULL_GRIP: f32 = 0.5;
/// The corners of the bumpers, of the belly, of the hood and of the roof.
pub const HULL: [Vec3; 16] = [
    Vec3::new(-0.75, -0.25, -2.16),
    Vec3::new(0.75, -0.25, -2.16),
    Vec3::new(-0.70, -0.20, 2.25),
    Vec3::new(0.70, -0.20, 2.25),
    Vec3::new(-0.45, -0.45, -0.70),
    Vec3::new(0.45, -0.45, -0.70),
    Vec3::new(-0.45, -0.45, 0.80),
    Vec3::new(0.45, -0.45, 0.80),
    Vec3::new(-0.75, 0.42, -2.0),
    Vec3::new(0.75, 0.42, -2.0),
    Vec3::new(-0.70, 1.11, -0.45),
    Vec3::new(0.70, 1.11, -0.45),
    Vec3::new(-0.70, 1.11, 0.85),
    Vec3::new(0.70, 1.11, 0.85),
    Vec3::new(-0.70, 1.11, 2.10),
    Vec3::new(0.70, 1.11, 2.10),
];

/// What of the body runs into what is solid besides the ground: the chassis and the hood
/// from the bumper to the spare wheel, and the cabin over it.
pub const SOLIDS: [Cuboid; 2] = [
    Cuboid {
        center: Vec3::new(0.0, -0.01, 0.175),
        half: Vec3::new(0.95, 0.46, 2.375),
    },
    Cuboid {
        center: Vec3::new(0.0, 0.78, 0.875),
        half: Vec3::new(0.80, 0.33, 1.375),
    },
];
/// The part of its speed toward an obstacle that the body bounces back with, and what the
/// obstacle holds of its slide along it for a unit of push.
/// A rock whose top is no higher than this under the center of mass is ground, which the
/// wheels climb; a higher one stops the body.
pub const CLIMBED_UNDER_M: f32 = 0.15;
pub const CRASH_BOUNCE: f32 = 0.15;
pub const BARK_GRIP: f32 = 0.4;
