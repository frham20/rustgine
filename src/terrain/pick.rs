//! Finds the terrain point under the mouse. Chantier C fills in the body.
// Nothing calls this yet.
#![allow(dead_code)]

use super::map::TerrainMap;
use glam::Vec3;

/// Returns the first point where the world-space ray meets the map.
pub fn pick(_map: &TerrainMap, _origin: Vec3, _direction: Vec3) -> Option<Vec3> {
    None
}
