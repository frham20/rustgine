//! The lowest place for the eyes of a person walking on the map.

use super::{map::TerrainMap, surroundings::Surroundings};
use crate::roads::carve::highest_in_cell;
use glam::Vec2;
use std::cell::OnceCell;

/// The eyes of a person six feet tall.
pub const EYE_HEIGHT_M: f32 = 1.8288;

/// The camera also stays above the ground this far around it, so that a steep
/// slope that rises toward the lens does not cut the near plane.
const REACH_M: f32 = 0.6;

/// The ground of a map, with the roads on it, and of the land around it.
pub struct Floor<'a> {
    map: &'a TerrainMap,
    // Only built when the camera leaves the map.
    outside: OnceCell<Surroundings<'a>>,
}

impl<'a> Floor<'a> {
    pub fn new(map: &'a TerrainMap) -> Self {
        Self {
            map,
            outside: OnceCell::new(),
        }
    }

    /// The elevation below which the eyes may not go at `xz`: the highest
    /// ground within reach, plus the height of the eyes.
    pub fn eye_level(&self, xz: Vec2) -> f32 {
        self.standing_level(xz) + EYE_HEIGHT_M
    }

    /// The elevation that the feet of a person at `xz` stand on: the highest
    /// ground within reach of the body.
    pub fn standing_level(&self, xz: Vec2) -> f32 {
        let around = (0..8).map(|i| {
            let angle = i as f32 * std::f32::consts::FRAC_PI_4;
            xz + Vec2::from_angle(angle) * REACH_M
        });
        std::iter::once(xz)
            .chain(around)
            .map(|p| self.ground(p))
            .fold(f32::MIN, f32::max)
    }

    /// The elevation of the ground, never under the surface that is drawn: of
    /// the bilinear surface and of the two ways to cut a cell in triangles, the
    /// highest. They agree along the edges of a cell, so this is continuous.
    pub fn ground(&self, xz: Vec2) -> f32 {
        let map = self.map;
        let cells = map.cells as f32;
        let p = xz / map.step_m + Vec2::splat(cells * 0.5);
        if p.x < 0.0 || p.y < 0.0 || p.x > cells || p.y > cells {
            let around = self.outside.get_or_init(|| Surroundings::new(map));
            return around.height(xz);
        }
        let x = (p.x as u32).min(map.cells - 1);
        let z = (p.y as u32).min(map.cells - 1);
        let (u, v) = (p.x - x as f32, p.y - z as f32);
        let (h00, h10) = (map.height(x, z), map.height(x + 1, z));
        let (h01, h11) = (map.height(x, z + 1), map.height(x + 1, z + 1));
        let bilinear = h00 + u * (h10 - h00) + v * (h01 - h00) + u * v * (h00 - h10 - h01 + h11);
        let ground = bilinear.max(highest_in_cell([h00, h10, h01, h11], Vec2::new(u, v)));
        let road = map.roads.shape().cover.height(xz);
        road.map_or(ground, |road| road.max(ground))
    }
}
