//! Where each target lives in the descriptor heaps of the renderer, and the
//! register tables of the shaders follow the same order.

use super::{ocean::OCEAN_UAVS, preview::TREE_DESCRIPTOR_COUNT};
use crate::{
    gpu::GBUFFER_FORMATS,
    scene::{GRASS_SPECIES, SHADOW_CASCADES},
    terrain::ground::{DETAILS, LAYERS, MAX_BIOMES},
};
use windows::Win32::Graphics::{Direct3D12::*, Dxgi::Common::*};

pub(super) const BUFFER_COUNT: usize = 2;
/// The pictures of the previews that a frame can draw: an asset and a tree, each in a
/// window of its own.
pub(super) const PREVIEWS: usize = 2;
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
/// The multisampled targets of the previews: that of the assets, then that of the tree.
pub(super) const PREVIEW_RTV: usize = VIEW_RTV + 1;
/// The motion of the scene, for the upscaling.
pub(super) const MOTION_RTV: usize = PREVIEW_RTV + PREVIEWS;
/// How far the march of each texel of the clouds went, and the texels that a frame marches.
pub(super) const CLOUD_LIMIT_RTV: usize = MOTION_RTV + 1;
pub(super) const CLOUD_FRESH_RTV: usize = CLOUD_LIMIT_RTV + 1;
pub(super) const CLOUD_DISTANCE_RTV: usize = CLOUD_FRESH_RTV + 1;
/// The table of the air at the horizon.
pub(super) const HORIZON_RTV: usize = CLOUD_DISTANCE_RTV + 1;
/// The map of the shadows of the particles.
pub(super) const PARTICLE_SHADOW_RTV: usize = HORIZON_RTV + 1;
pub(super) const PARTICLE_SHADOW_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_UNORM;
/// Nothing in the way of the Sun, and no caster.
pub(super) const PARTICLE_SHADOW_CLEAR: [f32; 4] = [1.0; 4];
/// The weighted blend of the transparent surfaces, its two targets in a row, then the mask
/// of the upscaling.
pub(super) const WEIGHTED_RTV: usize = PARTICLE_SHADOW_RTV + 1;
pub(super) const REACTIVE_RTV: usize = WEIGHTED_RTV + 2;
/// What the sea writes beside the water surface.
pub(super) const SEA_RTV: usize = REACTIVE_RTV + 1;
/// Its size, as `HORIZON_TABLE` in `aerial.hlsli`.
pub(super) const HORIZON_SIZE: [u32; 2] = [128, 64];
/// The beams of sunlight are marched at this fraction of the scene's size, as
/// `RAYS_DIVISOR` in `god_rays.hlsl`.
pub(super) const GOD_RAYS_DIVISOR: u32 = 4;
pub(super) const CLOUD_SHADOW_SIZE: u32 = 256;
pub(super) const DEPTH_DSV: usize = 0;
pub(super) const SHADOW_DSV: usize = 1;
/// The shadow map of what moves, after the cascades.
pub(super) const MOVING_SHADOW_DSV: usize = SHADOW_DSV + SHADOW_CASCADES;
/// The multisampled depth of the previews, in the order of `PREVIEW_RTV`.
pub(super) const PREVIEW_DSV: usize = MOVING_SHADOW_DSV + 1;
/// The depth at the size of the picture, when the scene is upscaled.
pub(super) const PICTURE_DSV: usize = PREVIEW_DSV + PREVIEWS;
/// The depth of the scene as it is tested against while a shader reads it.
pub(super) const DEPTH_READ_DSV: usize = PICTURE_DSV + 1;
/// The depth that the sea is drawn against, that of the scene and its own waves.
pub(super) const SEA_DSV: usize = DEPTH_READ_DSV + 1;
pub(super) const COLOR_SRV: usize = 0;
pub(super) const SHADOW_SRV: usize = 1;
/// The shadow map of what moves, bound with the cascades as one table.
pub(super) const MOVING_SHADOW_SRV: usize = SHADOW_SRV + 1;
/// The map of the shadows of the particles, bound with the two above.
pub(super) const PARTICLE_SHADOW_SRV: usize = MOVING_SHADOW_SRV + 1;
pub(super) const GBUFFER_SRV: usize = PARTICLE_SHADOW_SRV + 1;
pub(super) const DEPTH_SRV: usize = GBUFFER_SRV + GBUFFER_FORMATS.len();
pub(super) const TERRAIN_TEXTURES_SRV: usize = DEPTH_SRV + 1;
pub(super) const CLOUD_NOISE_SRV: usize = TERRAIN_TEXTURES_SRV + 1;
pub(super) const CLOUD_SRV: usize = CLOUD_NOISE_SRV + 1;
pub(super) const CLOUD_SHADOW_SRV: usize = CLOUD_SRV + 1;
pub(super) const LANDFORMS_SRV: usize = CLOUD_SHADOW_SRV + 1;
/// The heights of the ground, then its normals, bound as one table.
pub(super) const TERRAIN_SURFACE_SRV: usize = LANDFORMS_SRV + 1;
/// A copy of the lit scene that the water reflections read while they draw into it.
pub(super) const COLOR_COPY_SRV: usize = TERRAIN_SURFACE_SRV + 2;
/// The surface of the water on screen (its normal, its distance and its kind), then what the
/// sea wrote beside it, bound as one table.
pub(super) const WATER_SRV: usize = COLOR_COPY_SRV + 1;
/// One view of each level of the bloom.
pub(super) const BLOOM_SRV: usize = WATER_SRV + 2;
pub(super) const GOD_RAYS_SRV: usize = BLOOM_SRV + BLOOM_LEVELS;
/// `Targets::ground_depth`.
pub(super) const GROUND_DEPTH_SRV: usize = GOD_RAYS_SRV + 1;
/// The pictures that the tree preview wraps on its tree, `TREE_DESCRIPTOR_COUNT` of them.
pub(super) const TREE_SRV: usize = GROUND_DEPTH_SRV + 1;
/// The pictures that the models wear, `PICTURES_PER_MATERIAL` for each material that
/// has any: its colour, its normals, its roughness and its metal, bound as one table. The
/// preview of a texture takes a table of them too. The first
/// ones hold nothing, for the materials without pictures.
pub(super) const MODEL_PICTURES_SRV: usize = TREE_SRV + TREE_DESCRIPTOR_COUNT;
pub(super) const PICTURES_PER_MATERIAL: usize = 4;
/// How many materials with pictures there can be at once, all models together.
pub(super) const MODEL_MATERIALS: usize = 4096;
/// The pictures of the materials of the layers of the ground, a table for each frame
/// slot: the colours of all layers, then their normals, then their roughness; then the
/// same for the materials of each of their details.
pub(super) const GROUND_PICTURES_SRV: usize =
    MODEL_PICTURES_SRV + PICTURES_PER_MATERIAL * MODEL_MATERIALS;
pub(super) const GROUND_PICTURES: usize = 3 * (1 + DETAILS.len()) * LAYERS;
/// The paint of the ground.
pub(super) const GROUND_PAINT_SRV: usize = GROUND_PICTURES_SRV + GROUND_PICTURES * BUFFER_COUNT;
/// The pictures of the materials of the grass and of its plants, a table for each frame
/// slot: the colours of all of them, then their normals, then their roughness.
pub(super) const GRASS_PICTURES_SRV: usize = GROUND_PAINT_SRV + 1;
pub(super) const GRASS_PICTURES: usize = 3 * GRASS_SPECIES * MAX_BIOMES;
/// The upscaled scene.
pub(super) const UPSCALED_SRV: usize = GRASS_PICTURES_SRV + GRASS_PICTURES * BUFFER_COUNT;
/// The clouds of the last frame, how far their march went, then the texels that this one
/// marched and how far what they see lies, bound as one table.
pub(super) const CLOUD_PAST_SRV: usize = UPSCALED_SRV + 1;
pub(super) const HORIZON_SRV: usize = CLOUD_PAST_SRV + 4;
/// The weighted blend of the transparent surfaces, bound as one table.
pub(super) const WEIGHTED_SRV: usize = HORIZON_SRV + 1;
/// The lists of their fragments, as `FRAGMENTS_ROOT` binds them.
pub(super) const FRAGMENTS_UAV: usize = WEIGHTED_SRV + 2;
/// The textures of the particles, a table of `PARTICLE_PICTURES` for each frame slot.
pub(super) const PARTICLE_PICTURES_SRV: usize = FRAGMENTS_UAV + 3;
/// The textures that the particles of a scene can wear at once, as the array `pictures`
/// of `particles.hlsl`.
pub(super) const PARTICLE_PICTURES: usize = 32;
/// The waves of the sea as the surface reads them: their displacement, their slopes, then
/// the depth of the water beyond the map, bound as one table.
pub(super) const OCEAN_SRV: usize = PARTICLE_PICTURES_SRV + PARTICLE_PICTURES * BUFFER_COUNT;
/// What the passes that make those waves write.
pub(super) const OCEAN_UAV: usize = OCEAN_SRV + 3;
pub(super) const OVERLAY_SRV: usize = OCEAN_UAV + OCEAN_UAVS;

pub(super) const SAMPLE_STATE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
