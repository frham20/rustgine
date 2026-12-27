//! Biomes: the flora of a map. A biome is a list of models that the forest sows, each
//! with its density and its range of scales, and the look of the grass. Nothing
//! here touches Direct3D, so the same code feeds the forest of the map, the
//! editor and the files.

pub mod binary;
pub mod biome;
pub mod file;
pub mod preview;
