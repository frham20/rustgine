//! Procedural trees: the parameters that describe a conifer, the meshes that
//! they grow into at each level of detail, the pictures of their materials, the
//! files that keep and export them, the meshes of the forest of the map, and the
//! camera and light of the preview.
//! Nothing here touches Direct3D, so the same code feeds the preview (drawn by
//! `renderer/tree_preview.rs`) and the exported files.

pub mod bark;
pub mod billboard;
pub mod file;
pub mod lod;
pub mod map_model;
pub mod model;
pub mod params;
pub mod texture;
pub mod usd;
pub mod view;
mod zip;
