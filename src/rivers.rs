//! Rivers: splines over the map that share their points where they join, the channels that
//! are dug along them, and the level of their water. Nothing here touches Direct3D: the map
//! carries its rivers (`layer`), the editor changes them, the generator makes them (`build`)
//! and the water of the map is laid along what `shape` works out.

pub mod build;
pub mod carve;
pub mod layer;
pub mod network;
pub mod shape;
