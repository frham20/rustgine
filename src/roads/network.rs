//! The roads as data: paths of points over the map (`splines::network`), each with the
//! width, the shoulders and the surface of a road.

pub use crate::splines::network::{
    Height, Path, PathId, Place, Point, PointId, HEIGHT_M, MAX_NAME_BYTES,
};
use crate::splines::network::{Network, Style as PathStyle};

/// The width of the deck, in metres.
pub const WIDTH_M: (f32, f32) = (3.0, 30.0);
/// The strip on each side of the deck, which goes down into the ground.
pub const SHOULDER_M: (f32, f32) = (0.5, 5.0);
/// The rise over the run of the ground that is cut or filled beside a road.
pub const SLOPE: (f32, f32) = (0.2, 2.0);
/// The most points and roads of a map, which bound what a file can ask for.
pub const MAX_POINTS: usize = 20_000;
pub const MAX_ROADS: usize = 2_000;

/// The roads of a map and their points.
pub type RoadNetwork = Network<Style>;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Surface {
    #[default]
    Asphalt = 0,
    Gravel = 1,
    Dirt = 2,
}

impl Surface {
    pub const ALL: [(Self, &'static str); 3] = [
        (Self::Asphalt, "Asphalt"),
        (Self::Gravel, "Gravel"),
        (Self::Dirt, "Dirt"),
    ];
}

/// What a road looks like from one end to the other.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Style {
    pub width_m: f32,
    pub shoulder_m: f32,
    pub slope: f32,
    pub surface: Surface,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            width_m: 6.0,
            shoulder_m: 1.0,
            slope: 0.6,
            surface: Surface::default(),
        }
    }
}

impl Style {
    pub fn clamped(self) -> Self {
        let within = |value: f32, (min, max): (f32, f32)| value.clamp(min, max);
        Self {
            width_m: within(self.width_m, WIDTH_M),
            shoulder_m: within(self.shoulder_m, SHOULDER_M),
            slope: within(self.slope, SLOPE),
            surface: self.surface,
        }
    }
}

impl PathStyle for Style {
    const NOUN: &'static str = "Road";
    const MAX_PATHS: usize = MAX_ROADS;
    const MAX_POINTS: usize = MAX_POINTS;

    fn reach(&self) -> f32 {
        0.5 * self.width_m + self.shoulder_m
    }
}
