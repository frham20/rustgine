//! Thermal and hydraulic erosion with sediment transport, and stream-power
//! valley carving (chantier E2). Flow comes from `hydrology::flow_accumulation`.

use super::Progress;
use crate::terrain::map::TerrainMap;

/// Chantier E2 adds the settings that the generation panel exposes.
#[derive(Clone, Default)]
pub struct ErosionParams {}

/// Modifies `map.heights` and fills `map.sediment`.
pub fn erode(_map: &mut TerrainMap, _params: &ErosionParams, _seed: u32, _progress: &Progress) {}
