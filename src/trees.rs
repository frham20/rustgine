//! Procedural trees: the parameters that describe a conifer, the mesh that they
//! grow into, the picture of a spray of needles, and a software renderer for
//! the editor's preview. Nothing here touches Direct3D, so the same code feeds
//! the preview, the thumbnails and, later, the files that the editor exports.

pub mod model;
pub mod params;
pub mod raster;
pub mod texture;
