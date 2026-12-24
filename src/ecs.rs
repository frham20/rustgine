//! A small entity component system. The scene of the editor holds entities: each
//! has a stable 64-bit identity, a unique name, a transform that is relative to
//! its parent, and components (a camera, a light, a model, a logic). CPU only, no Direct3D: the
//! editor depends on it, never the reverse.

pub mod binary;
pub mod component;
pub mod id;
pub mod transform;
pub mod world;
