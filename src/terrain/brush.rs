//! Sculpting tools. Chantier C fills in the bodies.
// Nothing calls these yet.
#![allow(dead_code)]

use super::map::{DirtyRect, TerrainMap};
use glam::Vec2;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum BrushTool {
    #[default]
    Raise,
    Lower,
    Smooth,
    Flatten,
    Noise,
}

#[derive(Clone, Copy)]
pub struct Brush {
    pub tool: BrushTool,
    pub radius_m: f32,
    /// Metres per second at the centre for Raise, Lower and Noise; blend rate per
    /// second for Smooth and Flatten.
    pub strength: f32,
    /// 0 gives a hard edge, 1 fades out from the centre.
    pub falloff: f32,
    /// Elevation that Flatten works toward, taken where the stroke starts.
    pub target_height: f32,
    /// Seed of the Noise pattern.
    pub seed: u32,
}

impl Default for Brush {
    fn default() -> Self {
        Self {
            tool: BrushTool::default(),
            radius_m: 100.0,
            strength: 20.0,
            falloff: 0.5,
            target_height: 0.0,
            seed: 1,
        }
    }
}

/// The samples that one application at `center_m` may modify. History saves this
/// area before `apply` writes it.
pub fn footprint(_map: &TerrainMap, _brush: &Brush, _center_m: Vec2) -> DirtyRect {
    DirtyRect::EMPTY
}

/// Applies the brush for `dt` seconds and returns the modified samples. The
/// result depends only on the arguments.
pub fn apply(_map: &mut TerrainMap, _brush: &Brush, _center_m: Vec2, _dt: f32) -> DirtyRect {
    DirtyRect::EMPTY
}
