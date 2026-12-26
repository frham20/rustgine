//! What the blades of grass and the plants among them take of the GPU: for each frame
//! slot, a table of the pictures of their materials. The constants of the frame say what
//! each of them is (`GrassSpecies`).

use super::{
    ground::write_nothing,
    layout::{BUFFER_COUNT, GRASS_PICTURES, GRASS_PICTURES_SRV},
    models::Models,
};
use crate::{
    biomes::biome::{GrassLook, PlantShape, Skin, MAX_PLANTS},
    gpu::Descriptors,
    grass::linear,
    scene::{GrassSpecies, GRASS_SPECIES},
};
use windows::Win32::Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM};

/// The roughness of a plant of a plain colour.
const PLAIN_ROUGHNESS: f32 = 0.9;
/// The flag that says that there is a material, beside those of its pictures in
/// `model.hlsl`.
const HAS_MATERIAL: u32 = 32;

/// Gives every slot of the tables a view, so that they can be bound.
pub(super) unsafe fn clear(device: &ID3D12Device, heap: &Descriptors) {
    for place in 0..GRASS_PICTURES * BUFFER_COUNT {
        let srv = heap.cpu(GRASS_PICTURES_SRV + place);
        write_nothing(device, DXGI_FORMAT_R8G8B8A8_UNORM, srv);
    }
}

/// Writes the table of frame slot `slot` and returns what the constants of the frame say
/// of the blades and plants of `look`.
pub(super) unsafe fn prepare(
    device: &ID3D12Device,
    heap: &Descriptors,
    slot: usize,
    look: &GrassLook,
    models: &Models,
) -> [GrassSpecies; GRASS_SPECIES] {
    let mut species = [GrassSpecies::default(); GRASS_SPECIES];
    for (plant, out) in look.plants.iter().zip(&mut species[1..]) {
        let Some(plant) = plant else {
            continue;
        };
        let shape = match plant.shape {
            PlantShape::Blade => 1.0,
            PlantShape::Leaf => 2.0,
            PlantShape::Flower => 3.0,
        };
        out.patches = [
            shape,
            plant.share_percent as f32 / 100.0,
            plant.cover_percent as f32 / 100.0,
            plant.patch_m,
        ];
        out.size = [plant.height_m, plant.width_m, 1.0, 1.0];
        let [r, g, b] = plant.color.map(linear);
        out.color = [r, g, b, PLAIN_ROUGHNESS];
        let [r, g, b] = plant.heart.map(linear);
        out.heart = [r, g, b, 0.0];
    }

    let mut skins = [Skin::PLAIN; 1 + MAX_PLANTS];
    skins[0] = look.skin;
    for (skin, plant) in skins[1..].iter_mut().zip(&look.plants) {
        *skin = plant.map_or(Skin::PLAIN, |plant| plant.skin);
    }
    let table = GRASS_PICTURES_SRV + slot * GRASS_PICTURES;
    for (index, (skin, out)) in skins.into_iter().zip(&mut species).enumerate() {
        let worn = skin.material.and_then(|id| models.ground_material(id));
        for picture in 0..3 {
            let srv = heap.cpu(table + picture * GRASS_SPECIES + index);
            match worn.as_ref().and_then(|worn| worn.views[picture]) {
                Some(view) => device.CopyDescriptorsSimple(
                    1,
                    srv,
                    view,
                    D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                ),
                None => write_nothing(device, DXGI_FORMAT_R8G8B8A8_UNORM, srv),
            }
        }
        out.size[2] = skin.columns as f32;
        out.size[3] = skin.rows as f32;
        let Some(worn) = worn else {
            continue;
        };
        let [r, g, b] = worn.color;
        out.color = [r, g, b, worn.roughness];
        out.heart[3] = worn.normal_strength;
        out.material = [
            f32::from_bits(worn.bits | HAS_MATERIAL),
            worn.cutoff,
            0.0,
            0.0,
        ];
    }
    species
}
