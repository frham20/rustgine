//! The squares of samples of a map that an edit of its paths has to work out again.

use crate::terrain::map::{DirtyRect, TerrainMap};
use glam::{UVec2, Vec2};

/// Side of the squares of samples that are worked out together.
pub const TILE: u32 = 16;

pub struct Tiles {
    side: u32,
    marked: Vec<bool>,
}

impl Tiles {
    pub fn new(map: &TerrainMap) -> Self {
        let side = map.samples().div_ceil(TILE);
        Self {
            side,
            marked: vec![false; (side * side) as usize],
        }
    }

    /// Squares along a side of the map.
    pub fn side(&self) -> u32 {
        self.side
    }

    pub fn is_marked(&self, x: u32, z: u32) -> bool {
        self.marked[(z * self.side + x) as usize]
    }

    pub fn mark_rect(&mut self, rect: DirtyRect) {
        if rect.is_empty() {
            return;
        }
        let last = ((rect.max - 1) / TILE).min(UVec2::splat(self.side - 1));
        for z in rect.min.y / TILE..=last.y {
            for x in rect.min.x / TILE..=last.x {
                self.marked[(z * self.side + x) as usize] = true;
            }
        }
    }

    /// Marks the samples from `min` to `max` on the map plane.
    pub fn mark_area(&mut self, map: &TerrainMap, min: Vec2, max: Vec2) {
        let sample = |at: Vec2| (at - map.position(0, 0)) / map.step_m;
        let limit = Vec2::splat(map.samples() as f32);
        self.mark_rect(DirtyRect {
            min: sample(min).floor().clamp(Vec2::ZERO, limit).as_uvec2(),
            max: sample(max).ceil().clamp(Vec2::ZERO, limit).as_uvec2(),
        });
    }
}
