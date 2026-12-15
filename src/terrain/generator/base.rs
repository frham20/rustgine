//! Base relief: ridged multifractal noise, domain warping, uplift mask and
//! presets (chantier E1).

use super::{GeneratorParams, Progress};
use crate::terrain::map::TerrainMap;

/// Writes `map.heights`. The skeleton leaves the map flat.
pub fn shape(_map: &mut TerrainMap, _params: &GeneratorParams, _progress: &Progress) {}
