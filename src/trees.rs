//! Procedural trees: the parameters that describe a conifer, a broadleaf or a shrub, the
//! meshes that they grow into at each level of detail, the pictures of their materials, the
//! files that keep and export them, and the camera and light of the preview.
//! Nothing here touches Direct3D, so the same code feeds the preview (drawn by
//! `renderer/preview/tree.rs`) and the exported files.

pub mod bark;
mod broadleaf;
pub mod file;
mod growth;
mod leaf;
pub mod model;
pub mod params;
mod shrub;
pub mod texture;
pub mod usd;
pub mod view;
mod zip;
