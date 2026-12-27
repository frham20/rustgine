//! The measures of the Bell UH-1H Iroquois, the "Huey", for how it looks and what of it
//! touches the ground. Metres and radians. The lengths to the rotors and the lean of the
//! mast are those of NASA TM-73254.

use glam::Vec3;

const DEGREE: f32 = std::f32::consts::PI / 180.0;
/// Metres in an inch.
const INCH: f32 = 0.0254;

pub const ROTOR_RADIUS_M: f32 = 7.355;
/// 324 turns a minute.
pub const ROTOR_RAD_S: f32 = 33.93;
pub const CONING: f32 = 0.048;
pub const TAIL_ROTOR_RADIUS_M: f32 = 1.29;
pub const HUB_UP_M: f32 = 2.07;
/// The mast leans this far forward in the fuselage, which therefore rides tail low.
pub const MAST_TILT: f32 = 5.0 * DEGREE;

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
