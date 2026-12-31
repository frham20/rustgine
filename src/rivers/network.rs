//! The rivers as data: paths of points over the map (`splines::network`). A point gives its
//! rivers their level, and how wide and deep they are there.

pub use crate::splines::network::{Height, Path, PathId, Point, PointId, FACTOR};
use crate::splines::network::{Network, Style as PathStyle};

/// The width of the water, in metres.
pub const WIDTH_M: (f32, f32) = (2.0, 200.0);
/// The depth of the water in the middle of the channel.
pub const DEPTH_M: (f32, f32) = (0.3, 20.0);
/// How high the banks stand above the water.
pub const BANK_M: (f32, f32) = (0.1, 5.0);
/// The strip of gravel on each side of the water.
pub const SHORE_M: (f32, f32) = (0.0, 30.0);
/// The rise over the run of the ground that is cut or filled beyond the banks.
pub const SLOPE: (f32, f32) = (0.1, 2.0);
/// The most points and rivers of a map, which bound what a file can ask for.
pub const MAX_POINTS: usize = 100_000;
pub const MAX_RIVERS: usize = 5_000;

/// The rivers of a map and their points.
pub type RiverNetwork = Network<Style>;

/// What a river is like from one end to the other, before the factors of its points.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Style {
    pub width_m: f32,
    pub depth_m: f32,
    pub bank_m: f32,
    pub shore_m: f32,
    pub slope: f32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            width_m: 10.0,
            depth_m: 1.5,
            bank_m: 0.5,
            shore_m: 3.0,
            slope: 0.6,
        }
    }
}

impl Style {
    pub fn clamped(self) -> Self {
        let within = |value: f32, (min, max): (f32, f32)| value.clamp(min, max);
        Self {
            width_m: within(self.width_m, WIDTH_M),
            depth_m: within(self.depth_m, DEPTH_M),
            bank_m: within(self.bank_m, BANK_M),
            shore_m: within(self.shore_m, SHORE_M),
            slope: within(self.slope, SLOPE),
        }
    }
}

impl PathStyle for Style {
    const NOUN: &'static str = "River";
    const MAX_PATHS: usize = MAX_RIVERS;
    const MAX_POINTS: usize = MAX_POINTS;

    fn reach(&self) -> f32 {
        0.5 * self.width_m + self.shore_m
    }
}
