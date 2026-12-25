//! Where each target lives in the descriptor heaps of the renderer, and the
//! register tables of the shaders follow the same order.

use super::preview::TEXTURE_COUNT;
use crate::{
    biomes::biome::MAX_TREES, gpu::GBUFFER_FORMATS, scene::SHADOW_CASCADES, terrain::ground::LAYERS,
};
use windows::Win32::Graphics::Direct3D12::*;

pub(super) const BUFFER_COUNT: usize = 2;
pub(super) const COLOR_RTV: usize = 0;
pub(super) const GBUFFER_RTV: usize = COLOR_RTV + 1;
pub(super) const CLOUD_RTV: usize = GBUFFER_RTV + GBUFFER_FORMATS.len();
pub(super) const CLOUD_SHADOW_RTV: usize = CLOUD_RTV + 1;
pub(super) const WATER_RTV: usize = CLOUD_SHADOW_RTV + 1;
pub(super) const BLOOM_RTV: usize = WATER_RTV + 1;
/// The most levels of the bloom, the first one half the size of the scene.
pub(super) const BLOOM_LEVELS: usize = 6;
pub(super) const GOD_RAYS_RTV: usize = BLOOM_RTV + BLOOM_LEVELS;
pub(super) const VIEW_RTV: usize = GOD_RAYS_RTV + 1;
/// The multisampled target of the previews.
pub(super) const PREVIEW_RTV: usize = VIEW_RTV + 1;
/// The beams of sunlight are marched at this fraction of the scene's size, as
/// `RAYS_DIVISOR` in `god_rays.hlsl`.
pub(super) const GOD_RAYS_DIVISOR: u32 = 4;
pub(super) const CLOUD_SHADOW_SIZE: u32 = 256;
pub(super) const DEPTH_DSV: usize = 0;
pub(super) const SHADOW_DSV: usize = 1;
/// The multisampled depth of the previews, after the shadow cascades.
pub(super) const PREVIEW_DSV: usize = SHADOW_DSV + SHADOW_CASCADES;
pub(super) const COLOR_SRV: usize = 0;
pub(super) const SHADOW_SRV: usize = 1;
pub(super) const GBUFFER_SRV: usize = SHADOW_SRV + 1;
pub(super) const DEPTH_SRV: usize = GBUFFER_SRV + GBUFFER_FORMATS.len();
pub(super) const TERRAIN_TEXTURES_SRV: usize = DEPTH_SRV + 1;
pub(super) const CLOUD_NOISE_SRV: usize = TERRAIN_TEXTURES_SRV + 1;
pub(super) const CLOUD_SRV: usize = CLOUD_NOISE_SRV + 1;
pub(super) const CLOUD_SHADOW_SRV: usize = CLOUD_SRV + 1;
pub(super) const DETAIL_SLOPES_SRV: usize = CLOUD_SHADOW_SRV + 1;
pub(super) const LANDFORMS_SRV: usize = DETAIL_SLOPES_SRV + 1;
/// The heights of the ground, then its normals, bound as one table.
pub(super) const TERRAIN_SURFACE_SRV: usize = LANDFORMS_SRV + 1;
/// A copy of the lit scene that the water reflections read while they draw into it.
pub(super) const COLOR_COPY_SRV: usize = TERRAIN_SURFACE_SRV + 2;
/// The surface of the water on screen: its normal, its distance and its kind.
pub(super) const WATER_SRV: usize = COLOR_COPY_SRV + 1;
/// One view of each level of the bloom.
pub(super) const BLOOM_SRV: usize = WATER_SRV + 1;
pub(super) const GOD_RAYS_SRV: usize = BLOOM_SRV + BLOOM_LEVELS;
/// `Targets::ground_depth`.
pub(super) const GROUND_DEPTH_SRV: usize = GOD_RAYS_SRV + 1;
/// The pictures that the tree preview wraps on its tree, `TEXTURE_COUNT` of them.
pub(super) const TREE_SRV: usize = GROUND_DEPTH_SRV + 1;
/// The pictures that the trees of the forest wear, a pair for each tree of the
/// biome: the picture of a spray of needles, then the picture of the tree seen
/// from the side, which its crossed cards wear. The pair of a tree is bound as one
/// table.
pub(super) const FOREST_PICTURES_SRV: usize = TREE_SRV + TEXTURE_COUNT;
/// The pictures that the models wear, `PICTURES_PER_MATERIAL` for each material that
/// has any: its colour, its normals, its roughness and its metal, bound as one table. The
/// preview of a texture takes a table of them too. The first
/// ones hold nothing, for the materials without pictures.
pub(super) const MODEL_PICTURES_SRV: usize = FOREST_PICTURES_SRV + 2 * MAX_TREES;
pub(super) const PICTURES_PER_MATERIAL: usize = 4;
/// How many materials with pictures there can be at once, all models together.
pub(super) const MODEL_MATERIALS: usize = 4096;
/// The pictures of the materials of the layers of the ground, a table for each frame
/// slot: the colours of all layers, then their normals, then their roughness.
pub(super) const GROUND_PICTURES_SRV: usize =
    MODEL_PICTURES_SRV + PICTURES_PER_MATERIAL * MODEL_MATERIALS;
pub(super) const GROUND_PICTURES: usize = 3 * LAYERS;
/// The paint of the ground.
pub(super) const GROUND_PAINT_SRV: usize = GROUND_PICTURES_SRV + GROUND_PICTURES * BUFFER_COUNT;
pub(super) const OVERLAY_SRV: usize = GROUND_PAINT_SRV + 1;

pub(super) const SAMPLE_STATE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
