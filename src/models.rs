//! Models: meshes with materials, brought in from USD files, that the entities of
//! a scene show with their `Model` component. A model is imported once into a `.rgmodel` file, which holds all
//! that drawing needs, and is told apart by an identity that a new import or
//! another name does not change. CPU only, no Direct3D.

pub mod file;
pub mod hit;
pub mod impostor;
pub mod lods;
pub mod model;
pub mod picture;
pub(crate) mod raster;
pub mod rock;
pub mod settings;
pub mod shapes;
pub mod simplify;
pub mod solid;
pub mod tree;
mod triangulate;
pub mod usd;
pub mod voxels;
