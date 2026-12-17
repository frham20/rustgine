//! Biomes: the flora of a map. A biome is a list of trees, each with its share
//! of the forest and its range of heights, and the look of the grass. Nothing
//! here touches Direct3D, so the same code feeds the forest of the map, the
//! editor and the files.

pub mod binary;
pub mod biome;
pub mod file;
pub mod preview;
