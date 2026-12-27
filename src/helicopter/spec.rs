//! The numbers of the Bell UH-1H Iroquois, the "Huey". Metres, kilograms, seconds,
//! newtons and radians.
//!
//! **From NASA TM-73254** (Talbot and Corliss, *A mathematical force and moment model of
//! a UH-1H helicopter for flight dynamics simulations*, 1977): the rotors, the lengths to
//! them and to the tail surfaces, the inertia, the weight, the controls and their
//! rigging, the stabilizer bar, the coefficients of the fuselage and of the tail, and the
//! schedule of the horizontal stabilizer. The report matched them to flight tests.
//!
//! **Estimated**, for want of a number there: the inertia of the rotor system (from the
//! Lock number of the report's blades), the power that the tail rotor and the accessories
//! take, the response of the engine and its governor, and the skids.

use glam::Vec3;

const DEGREE: f32 = std::f32::consts::PI / 180.0;
/// Metres in an inch.
const INCH: f32 = 0.0254;

/// About the pitch, yaw and roll axes, and the product of the roll and yaw ones, in kg·m².
pub const PITCH_INERTIA: f32 = 17_259.0;
pub const YAW_INERTIA: f32 = 14_639.0;
pub const ROLL_INERTIA: f32 = 3_795.0;
pub const ROLL_YAW_PRODUCT: f32 = 2_006.0;

// The main rotor: two blades that teeter, turning counterclockwise seen from above.

pub const ROTOR_RADIUS_M: f32 = 7.355;
pub const ROTOR_SOLIDITY: f32 = 0.046;
/// Lift per radian of the blade sections.
pub const BLADE_SLOPE: f32 = 5.73;
/// 324 turns a minute.
pub const ROTOR_RAD_S: f32 = 33.93;
/// The mean drag coefficient of the blade sections at no lift.
pub const BLADE_DRAG: f32 = 0.009;
/// The blades begin to stall at this mean lift, thrust over `ρ σ A (ΩR)²`, and never
/// give more than the second number over it.
pub const BLADE_STALL: (f32, f32) = (0.1, 0.045);
/// The most that they push down, the lever down in a dive: a third of the weight at
/// 3,000 kg.
pub const BLADE_PUSH: f32 = 0.017;
pub const CONING: f32 = 0.048;
/// The rotor follows the swashplate with this delay, at full speed and sea level. The
/// report keeps it at twice what the blades' inertia gives, which its pilots found truer.
pub const FLAP_SECONDS: f32 = 0.144;
/// The collective follows the lever with this delay.
pub const COLLECTIVE_SECONDS: f32 = 0.2;
/// The Bell stabilizer bar: how long it holds its plane, and how much it gives back to
/// the cyclic for each rad/s that the mast turns away from it.
pub const BAR_SECONDS: f32 = 3.3;
pub const BAR_GAIN_S: f32 = 0.528;
/// The induced velocity is this much less near the ground, over `e^(-h/D / G)`.
pub const GROUND_EFFECT: f32 = 0.28;
/// The air takes this long to follow a change of thrust.
pub const INFLOW_SECONDS: f32 = 0.1;
/// Of the rotor, the hub and the bar, in kg·m². A heavy rotor, as the Huey is known for.
pub const ROTOR_INERTIA: f32 = 3_640.0;

// The tail rotor, on the left of the fin, whose thrust is positive to the right.

pub const TAIL_ROTOR_RADIUS_M: f32 = 1.29;
/// The thrust from the blade pitch θ is `(-T2 + √(T2² + T3 θ))²`, more with speed by
/// `1 + T1 |u| / θ`, less by `T4` for each m/s that the tail moves to the right.
pub const TAIL_T1: f32 = 22.17e-4;
pub const TAIL_T2: f32 = 35.7;
pub const TAIL_T3: f32 = 31_100.0;
pub const TAIL_T4: f32 = 217.4;
/// About the most of that speed that still takes thrust from it.
pub const TAIL_WIND_M_S: f32 = 10.0;
/// The pitch of its blades with the pedals in the middle, and per metre of pedal, with
/// its stops: the left pedal gives the most.
pub const TAIL_PITCH_CENTER: f32 = 0.119;
pub const TAIL_PITCH_PER_INCH: f32 = -0.071;
pub const TAIL_PITCH_STOPS: (f32, f32) = (-10.0 * DEGREE, 18.0 * DEGREE);
/// The part of its power that the tail rotor turns into thrust, and what it takes to
/// turn it with no thrust, at full speed. The gearboxes, pumps and generator take more.
pub const TAIL_EFFICIENCY: f32 = 0.75;
pub const TAIL_PROFILE_W: f32 = 15_000.0;
pub const ACCESSORY_W: f32 = 20_000.0;

// The engine, a Lycoming T53-L-13 turboshaft, and its governor.

/// 1,400 shp at sea level.
pub const ENGINE_W: f32 = 1_044_000.0;
/// What the transmission is rated for, 1,100 shp: 100 % on the torque gauge.
pub const TRANSMISSION_W: f32 = 820_000.0;
pub const ENGINE_SECONDS: f32 = 0.6;
/// The power that the governor adds for each rad/s that the rotor is slow.
pub const GOVERNOR_W_PER_RAD_S: f32 = 150_000.0;

// Controls. The stick, the pedals and the collective are measured in inches, as in the
// report; cyclic and collective in radians of blade pitch.

pub const COLLECTIVE_TRAVEL_IN: f32 = 11.0;
pub const COLLECTIVE_PER_INCH: f32 = 0.025;
/// Forward and back, to each side, and each pedal.
pub const STICK_LONG_IN: f32 = 6.45;
pub const STICK_LAT_IN: f32 = 6.3;
pub const PEDAL_STOPS_IN: (f32, f32) = (-2.75, 4.1);
pub const LONG_CYCLIC_PER_INCH: f32 = 0.0324;
pub const LAT_CYCLIC_PER_INCH: f32 = 0.0277;
/// The cyclic with the stick in the middle: forward, and to the left.
pub const LONG_RIGGING: f32 = 0.081;
pub const LAT_RIGGING: f32 = -0.0486;
/// The incidence of the horizontal stabilizer, moved by the stick: stick in inches
/// (forward positive) and radians.
pub const STABILIZER_SCHEDULE: [(f32, f32); 15] = [
    (-6.45, 0.0224),
    (-6.0, 0.0174),
    (-5.0, 0.0),
    (-4.0, -0.0192),
    (-3.0, -0.0384),
    (-2.0, -0.0541),
    (-1.0, -0.069),
    (0.0, -0.082),
    (1.0, -0.085),
    (2.0, -0.0803),
    (3.0, -0.0628),
    (4.0, -0.03),
    (5.0, 0.0035),
    (6.0, 0.0593),
    (6.45, 0.0942),
];

// Lengths from the center of mass, along the axes of the body, whose vertical axis is
// that of the mast.

pub const HUB_UP_M: f32 = 2.07;
pub const TAIL_ROTOR_BACK_M: f32 = 8.53;
pub const TAIL_ROTOR_UP_M: f32 = 2.10;
pub const STABILIZER_BACK_M: f32 = 6.0;
pub const FIN_BACK_M: f32 = 7.62;
/// The mast leans this far forward in the fuselage, which therefore rides tail low.
pub const MAST_TILT: f32 = 5.0 * DEGREE;

// The air on the fuselage and the tail surfaces, at sea level, in N per (m/s)².

pub const DRAG_AHEAD: f32 = 1.05;
pub const DRAG_SIDE: f32 = 9.62;
pub const DRAG_UP: f32 = 30.92;
pub const FUSELAGE_LIFT: f32 = 3.13;
pub const FUSELAGE_SIDE_LIFT: f32 = 0.29;
/// In N·m per (m/s)².
pub const FUSELAGE_PITCH: f32 = 13.95;
pub const FUSELAGE_YAW: f32 = 13.95;
pub const STABILIZER_LIFT: f32 = 1.48;
pub const STABILIZER_STALLED: f32 = 0.54;
pub const STABILIZER_DRAG: f32 = 0.40;
pub const FIN_LIFT: f32 = 1.40;
pub const FIN_STALLED: f32 = 0.51;
pub const FIN_DRAG: f32 = 0.77;

/// Never to be exceeded, 124 knots.
pub const MAX_SPEED_M_S: f32 = 63.8;

// Places of the airframe in the fuselage: to the right, up and back from the center of
// mass, the fuselage level. The skids, then what may not touch anything.

/// A place from the fuselage station and water line of the report's drawings, in inches,
/// and the metres to the right. The center of mass is at station 139.7, water line 55.
pub const fn station(sta: f32, water_line: f32, right: f32) -> Vec3 {
    Vec3::new(right, (water_line - 55.0) * INCH, (sta - 139.7) * INCH)
}

pub const SKID_BOTTOM_Y: f32 = -1.83;
pub const SKID_HALF_TRACK_M: f32 = 1.31;
/// Where each skid bears, in metres back.
pub const SKID_BACK_M: [f32; 4] = [-1.6, -0.6, 0.4, 1.2];
pub const TAIL_SKID: Vec3 = station(482.0, 40.0, 0.0);
/// The nose, the belly, the boom, the tail rotor, the fin, the stabilizer, the roof and
/// the corners of the cabin.
pub const HARD_POINTS: [Vec3; 13] = [
    Vec3::new(0.0, -0.45, -3.55),
    Vec3::new(0.0, -1.2, -2.3),
    Vec3::new(0.0, -1.2, 0.0),
    Vec3::new(0.0, -1.05, 1.9),
    Vec3::new(0.0, -0.15, 5.0),
    Vec3::new(-0.35, 0.82, 8.63),
    Vec3::new(0.0, 2.6, 9.0),
    Vec3::new(1.35, 0.25, 6.1),
    Vec3::new(-1.35, 0.25, 6.1),
    Vec3::new(0.0, 1.5, -0.5),
    Vec3::new(1.3, -0.95, -1.2),
    Vec3::new(-1.3, -0.95, -1.2),
    Vec3::new(0.0, 0.3, -3.3),
];
/// The box of the whole airframe, for the camera and for a model to be fitted in.
pub const NOSE_Z: f32 = -3.55;
