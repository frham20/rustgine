//! Depression filling, runoff direction and accumulation, rivers and lakes
//! (chantier E3).

use super::Progress;
use crate::terrain::map::TerrainMap;

/// The water drained through each sample, in the layout of `heights`. Erosion
/// (E2) shares it.
// Waits for chantier E3.
#[allow(dead_code)]
pub fn flow_accumulation(heights: &[f32], _samples: u32) -> Vec<f32> {
    vec![0.0; heights.len()]
}

/// Fills `map.flow` and carves river and lake beds.
pub fn route(_map: &mut TerrainMap, _progress: &Progress) {}
