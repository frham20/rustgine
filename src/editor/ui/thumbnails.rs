//! What the panels show of the textures and materials that they refer to.

use super::form::{Candidate, Thumbnail};
use crate::{
    ecs::id::{MaterialId, TextureId},
    editor::{material_library::MaterialLibrary, texture_library::TextureLibrary},
};

/// The gamma that a linear colour is shown with.
const GAMMA: f32 = 2.2;

/// The picture of a texture, or nothing for one that the library does not have.
pub fn texture(textures: &TextureLibrary, id: TextureId) -> Thumbnail {
    let file = textures.files().get(&id);
    file.map_or(Thumbnail::Empty, |file| Thumbnail::Texture(file.clone()))
}

/// The base color texture of a material, or else its colour.
pub fn material(
    materials: &MaterialLibrary,
    textures: &TextureLibrary,
    id: MaterialId,
) -> Thumbnail {
    let Some((map, color)) = materials.base_color(id) else {
        return Thumbnail::Empty;
    };
    let file = map.and_then(|map| textures.files().get(&map));
    match file {
        Some(file) => Thumbnail::Texture(file.clone()),
        None => Thumbnail::Color(color.map(|value| value.powf(1.0 / GAMMA))),
    }
}

/// The textures of the library, to choose one from.
pub fn textures(textures: &TextureLibrary) -> impl Iterator<Item = Candidate> + '_ {
    textures
        .entries()
        .iter()
        .map(move |entry| Candidate::thumbnailed(&*entry.name, texture(textures, entry.id)))
}

/// The materials of the library, to choose one from.
pub fn materials<'a>(
    materials: &'a MaterialLibrary,
    textures: &'a TextureLibrary,
) -> impl Iterator<Item = Candidate> + 'a {
    materials.entries().iter().map(move |entry| {
        Candidate::thumbnailed(&*entry.name, material(materials, textures, entry.id))
    })
}
