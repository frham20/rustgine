//! The lowest place for the eyes of a person walking on the map.

use super::{map::TerrainMap, surroundings::Surroundings, vista::VistaKind};
use crate::roads::carve::highest_in_cell;
use glam::Vec2;
use std::cell::OnceCell;

/// The eyes of a person six feet tall.
pub const EYE_HEIGHT_M: f32 = 1.8288;

/// The camera also stays above the ground this far around it, so that a steep
/// slope that rises toward the lens does not cut the near plane.
const REACH_M: f32 = 0.6;

/// The camera stays this far above the crests of the waves.
const CLEAR_OF_CRESTS_M: f32 = 0.4;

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
    /// ground within reach, plus the height of the eyes, and above the waves of a sea.
    pub fn eye_level(&self, xz: Vec2) -> f32 {
        let standing = self.standing_level(xz) + EYE_HEIGHT_M;
        standing.max(self.over_the_waves())
    }

    /// The lowest elevation from which the camera sees the waves from above; none if the
    /// sea has no waves. Over dry land the ground is higher.
    fn over_the_waves(&self) -> f32 {
        let map = self.map;
        let ocean = &map.atmosphere.ocean;
        if map.vista.kind != VistaKind::Water || !ocean.enabled {
            return f32::MIN;
        }
        // The highest crests rise about this far from rest.
        map.water_level + 0.8 * ocean.significant_height() + CLEAR_OF_CRESTS_M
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

    /// The elevation of the ground as it is drawn near the camera: every cell is cut from
    /// its first corner to the opposite one, as `groundHeight` of the shaders does.
    pub fn drawn(&self, xz: Vec2) -> f32 {
        self.on_roads(xz, |[h00, h10, h01, h11], Vec2 { x: u, y: v }| {
            if u >= v {
                h00 + u * (h10 - h00) + v * (h11 - h10)
            } else {
                h00 + u * (h11 - h01) + v * (h01 - h00)
            }
        })
    }

    /// The elevation of the ground, never under the surface that is drawn: of
    /// the bilinear surface and of the two ways to cut a cell in triangles, the
    /// highest. They agree along the edges of a cell, so this is continuous.
    pub fn ground(&self, xz: Vec2) -> f32 {
        self.on_roads(xz, |corners, at| {
            let [h00, h10, h01, h11] = corners;
            let bilinear = h00
                + at.x * (h10 - h00)
                + at.y * (h01 - h00)
                + at.x * at.y * (h00 - h10 - h01 + h11);
            bilinear.max(highest_in_cell(corners, at))
        })
    }

    /// The elevation that `in_cell` gives from the corners of a cell, at (0, 0), (1, 0),
    /// (0, 1) and (1, 1), and the place in it, or that of the road there.
    fn on_roads(&self, xz: Vec2, in_cell: impl Fn([f32; 4], Vec2) -> f32) -> f32 {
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
        let ground = in_cell([h00, h10, h01, h11], Vec2::new(u, v));
        let road = map.roads.shape().cover.height(xz);
        road.map_or(ground, |road| road.max(ground))
    }
}
