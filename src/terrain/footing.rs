//! What is underfoot at a place of a map: the type of the terrain that the game meets
//! there, and how high it is.

use super::{ground::TerrainType, map::TerrainMap, water::Water};
use crate::roads::network::Surface;
use glam::Vec2;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Footing {
    pub terrain: TerrainType,
    /// The elevation of what is met: the ground, or the water over it.
    pub height: f32,
}

impl Footing {
    /// What is at `xz`, where the ground, roads included, stands at `ground`. `water` is
    /// that of the lakes and rivers of the map. Water over the ground comes first, then
    /// the deck of a road, then the layer that covers the most of the ground.
    pub fn at(map: &TerrainMap, water: Option<&Water>, xz: Vec2, ground: f32) -> Self {
        let inland = water.and_then(|water| water.level_at(map, xz));
        let level = inland.map_or(map.water_level, |level| level.max(map.water_level));
        if ground < level {
            return Self {
                terrain: TerrainType::Water,
                height: level,
            };
        }
        let terrain = match map.roads.shape().cover.surface(xz) {
            Some(Surface::Asphalt) => TerrainType::Asphalt,
            Some(Surface::Gravel) => TerrainType::Rocks,
            Some(Surface::Dirt) => TerrainType::Dirt,
            None => map.ground.layer_at(map, xz).terrain,
        };
        Self {
            terrain,
            height: ground,
        }
    }
}
