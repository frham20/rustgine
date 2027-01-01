//! The numbers of the Super Stearman 450: a Boeing-Stearman Model 75 whose engine was
//! changed for a Pratt & Whitney R-985 of 450 hp with a two-blade constant-speed
//! propeller. Metres, kilograms, seconds, newtons and radians, in the space of the body.
//!
//! The places (wings, tail, wheels, propeller) are those of the model of the biplane in
//! the owner's library, which has the sizes of the real one.
//!
//! Published: the size and the wing area (Stearman PT-17), the power and the speed of the
//! engine, and what the tests of `airplane.rs` hold it to: a stall near 53 mph, a cruise
//! near 135 mph and a climb of well over 2,000 ft/min. Estimated, for want of a source:
//! the mass as flown, the inertia, the areas of the tail, the propeller and everything of
//! the aerodynamic coefficients.

use crate::collision::{Cuboid, Part};
use glam::Vec3;

/// With a pilot and fuel.
pub const MASS_KG: f32 = 1_300.0;
/// About the x (pitch), y (yaw) and z (roll) axes, in kg·m².
pub const INERTIA: Vec3 = Vec3::new(2_600.0, 3_700.0, 2_200.0);

pub const SPAN_M: f32 = 9.8;
/// Of the two wings.
pub const WING_AREA_M2: f32 = 27.6;
pub const CHORD_M: f32 = 1.52;
/// The two wings are apart by this much, the upper one this far ahead of the lower one.
pub const GAP_M: f32 = 1.88;
pub const STAGGER_M: f32 = 0.45;
/// The height of the lower wing from the center of mass, which is on the line of the
/// propeller's shaft.
pub const LOWER_WING_Y: f32 = -0.6;
/// Where the middle of the lift of the two wings is behind the center of mass.
pub const WING_Z: f32 = 0.08;
pub const DIHEDRAL: f32 = 3.0 * DEGREE;
/// The angle of the wing chord to the fuselage.
pub const INCIDENCE: f32 = 2.0 * DEGREE;
/// Where a cambered wing (NACA 2213) gives no lift, and its pitching moment there.
pub const ZERO_LIFT: f32 = -2.0 * DEGREE;
pub const WING_MOMENT: f32 = -0.045;
/// Lift per radian, with what the two wings take from each other.
pub const WING_SLOPE: f32 = 3.9;
pub const WING_MAX_LIFT: f32 = 1.35;
/// Drag of the wing alone at no lift, and what lift adds: `induced * lift²`.
pub const WING_DRAG: f32 = 0.011;
pub const INDUCED_DRAG: f32 = 0.095;
/// What the downwash of the wing turns the air at the tail, for each unit of its lift.
pub const DOWNWASH: f32 = 0.14;

/// The farthest that the ailerons (of the four wings), the elevator and the rudder go,
/// and the part of the lift of their surface that a radian of them is worth.
pub const AILERON: (f32, f32) = (20.0 * DEGREE, 0.35);
pub const ELEVATOR: (f32, f32) = (25.0 * DEGREE, 0.55);
pub const RUDDER: (f32, f32) = (28.0 * DEGREE, 0.6);

/// Past this speed the air is too strong for the pilot's arm and legs to hold the stick
/// or a pedal at its stop: they go as much less far as the air pushes harder.
pub const FULL_CONTROL_M_S: f32 = 40.0;
/// A push on the stick keeps at least this part of its way at any speed, enough to hold a
/// dive near the vertical against the trim.
pub const LEAST_PUSH: f32 = 0.3;

pub const TAIL_AREA_M2: f32 = 3.7;
pub const TAIL_AT: Vec3 = Vec3::new(0.0, -0.1, 4.5);
pub const TAIL_SLOPE: f32 = 3.2;
pub const FIN_AREA_M2: f32 = 1.6;
pub const FIN_AT: Vec3 = Vec3::new(0.0, 0.5, 4.8);
pub const FIN_SLOPE: f32 = 2.6;

/// The struts, the wires, the gear, the radial engine and the fuselage: the area of a
/// flat plate that would drag as much.
pub const PARASITE_M2: f32 = 0.74;
/// The side and the belly of the fuselage, for a flow across it, and where they are.
pub const SIDE_AREA_M2: f32 = 5.0;
pub const BELLY_AREA_M2: f32 = 3.0;
pub const FUSELAGE_AT: Vec3 = Vec3::new(0.0, 0.0, 0.6);

/// 450 hp at 2,300 rpm.
pub const POWER_W: f32 = 335_600.0;
pub const IDLE_RPM: f32 = 600.0;
pub const MAX_RPM: f32 = 2_300.0;
/// The part of the power that the engine gives with the throttle closed.
pub const IDLE_POWER: f32 = 0.03;
/// The time that the engine takes to follow the throttle.
pub const ENGINE_SECONDS: f32 = 0.6;
pub const PROP_RADIUS_M: f32 = 1.4;
/// The part of the power that the propeller turns into thrust, standing still and at
/// speed, and the speed from which it is at its best.
pub const PROP_EFFICIENCY: (f32, f32) = (0.55, 0.8);
pub const PROP_BEST_M_S: f32 = 45.0;
/// Of the propeller and what turns with it, in kg·m². It turns clockwise seen from the
/// cockpit.
pub const PROP_INERTIA: f32 = 27.0;
/// The drag of a propeller that the air turns, with the throttle closed, as a plate.
pub const WINDMILL_M2: f32 = 0.3;
/// The yaw to the left that the slipstream and the propeller give, for each newton of
/// thrust: at no angle of attack, and what each radian of it adds (in metres).
pub const SLIPSTREAM_YAW_M: f32 = 0.03;
pub const P_FACTOR_M: f32 = 0.25;

/// The box of the airplane: its length, with the nose ahead of the center of mass, and
/// how far below it the wheels are.
pub const LENGTH_M: f32 = 8.0;
pub const NOSE_Z: f32 = -1.97;
pub const WHEEL_BOTTOM_Y: f32 = -2.08;
/// What touches the ground first, in the space of the body: the wheels, the tail wheel,
/// the propeller, the nose, the tips of the wings, of the tail and of the fin, the top of
/// the upper wing and the belly.
pub const HULL: [Vec3; 15] = [
    Vec3::new(-1.15, WHEEL_BOTTOM_Y, -0.6),
    Vec3::new(1.15, WHEEL_BOTTOM_Y, -0.6),
    Vec3::new(0.0, -1.06, 5.33),
    Vec3::new(0.0, -PROP_RADIUS_M, -1.8),
    Vec3::new(0.0, 0.0, NOSE_Z),
    Vec3::new(-4.89, 1.25, 0.15),
    Vec3::new(4.89, 1.25, 0.15),
    Vec3::new(-4.69, -0.55, 0.55),
    Vec3::new(4.69, -0.55, 0.55),
    Vec3::new(-1.97, -0.1, 5.0),
    Vec3::new(1.97, -0.1, 5.0),
    Vec3::new(0.0, 1.28, 5.85),
    Vec3::new(0.0, 0.0, NOSE_Z + LENGTH_M),
    Vec3::new(0.0, 1.38, 0.15),
    Vec3::new(0.0, -0.9, 1.0),
];

/// What runs into the trees: the fuselage, the two wings, the tail, the propeller and the
/// gear.
pub const PARTS: [Part; 12] = [
    rod([0.0, 0.0, -1.5], [0.0, 0.0, 4.6], 0.6),
    rod([0.0, 0.0, 4.6], [0.0, -0.1, 5.8], 0.25),
    // The upper and the lower wing.
    panel([0.0, 1.28, 0.15], [4.89, 0.12, 0.76]),
    panel([0.0, -0.55, 0.55], [4.69, 0.12, 0.76]),
    // The tail plane and the fin.
    panel([0.0, -0.1, 5.0], [1.97, 0.1, 0.45]),
    panel([0.0, 0.6, 5.4], [0.08, 0.68, 0.45]),
    Part::Disc {
        center: Vec3::new(0.0, 0.0, -1.8),
        normal: Vec3::Z,
        radius: PROP_RADIUS_M,
    },
    // The legs, the wheels and the tail wheel.
    rod([-0.5, -0.5, -0.6], [-1.15, -1.75, -0.6], 0.08),
    rod([0.5, -0.5, -0.6], [1.15, -1.75, -0.6], 0.08),
    rod([-1.15, -1.75, -0.6], [-1.15, -1.75, -0.6], 0.33),
    rod([1.15, -1.75, -0.6], [1.15, -1.75, -0.6], 0.33),
    rod([0.0, -0.85, 5.33], [0.0, -0.85, 5.33], 0.21),
];

const fn rod(from: [f32; 3], to: [f32; 3], radius: f32) -> Part {
    Part::Rod {
        from: Vec3::from_array(from),
        to: Vec3::from_array(to),
        radius,
    }
}

const fn panel(center: [f32; 3], half: [f32; 3]) -> Part {
    Part::Box(Cuboid {
        center: Vec3::from_array(center),
        half: Vec3::from_array(half),
    })
}

const DEGREE: f32 = std::f32::consts::PI / 180.0;
