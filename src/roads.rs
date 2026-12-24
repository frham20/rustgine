//! Roads: splines over the map that share their points where they meet, and the
//! ground that is dug and filled so that each lies level from one edge to the
//! other. Nothing here touches Direct3D: the map carries its roads (`layer`), the
//! editor changes them and the renderer draws what `shape` works out.

pub mod binary;
pub mod carve;
pub mod cover;
pub mod layer;
pub mod mesh;
pub mod network;
pub mod shape;
