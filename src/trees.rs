//! Procedural trees: the parameters that describe a conifer, the mesh that they
//! grow into, the picture of a spray of needles, and the camera of the editor's
//! preview. Nothing here touches Direct3D, so the same code feeds the preview
//! and, later, the files that the editor exports.

pub mod model;
pub mod params;
pub mod texture;
pub mod view;
