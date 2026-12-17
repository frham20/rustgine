//! Procedural trees: the parameters that describe a conifer, the mesh that they
//! grow into, the picture of a spray of needles, and the camera and light of the
//! preview. Nothing here touches Direct3D, so the same code feeds the preview
//! (drawn by `renderer/tree_preview.rs`), and later the thumbnails and the files
//! that the editor exports.

pub mod model;
pub mod params;
pub mod texture;
pub mod view;
