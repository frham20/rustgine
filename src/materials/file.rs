//! `.material.toml`: a material as text, with the identities of the textures that it
//! refers to.
//!
//! ```toml
//! version = 1
//! id = "9f3a61c2d07b4e18"
//! color = [0.5, 0.5, 0.5]
//! metallic = 0.0
//! roughness = 1.0
//! specular = 0.0            # only for a material with fewer highlights than the 1 of most
//! normal_strength = 1.0
//! tiling = [2.0, 2.0]
//! cutoff = 0.0
//! double_sided = false
//! green_down = false
//! transparent = true        # only for a transparent material, with its opacity
//! opacity = 0.35
//!
//! [maps.base_color]
//! texture = "51c09a77e2b4d310"  # Limestone color
//!
//! [maps.roughness]
//! texture = "07aa41c3be90f12d"  # Limestone ORM
//! channel = "g"
//! ```
//!
//! A value that the file lacks is that of a new material, and a number out of its range
//! comes back into it. A key that is not known is refused.

use super::{Map, Params, Pbr, Slot, SLOTS};
use crate::{
    ecs::id::{MaterialId, TextureId},
    text_file::{self, Reader},
};
use std::{io, path::Path};
use toml_edit::{DocumentMut, Item, Table};

pub const SUFFIX: &str = ".material.toml";
const VERSION: u32 = 1;
const CHANNELS: [&str; 4] = ["r", "g", "b", "a"];

/// What a slot is called in a file.
pub fn key(slot: Slot) -> &'static str {
    match slot {
        Slot::Color => "base_color",
        Slot::Normal => "normal",
        Slot::Roughness => "roughness",
        Slot::Metal => "metallic",
    }
}

/// The text of a material. `name_of` says what a texture is called, to say it beside
/// its identity.
fn document(
    id: MaterialId,
    material: &Pbr,
    name_of: &dyn Fn(TextureId) -> Option<String>,
) -> DocumentMut {
    let params = &material.params;
    let mut out = text_file::new(VERSION);
    out["id"] = text_file::identity(id.bits());
    out["color"] = text_file::numbers(&params.color);
    out["metallic"] = text_file::number(params.metal);
    out["roughness"] = text_file::number(params.roughness);
    // Left out where it is 1, so that the file is as it was.
    if params.specular < 1.0 {
        out["specular"] = text_file::number(params.specular);
    }
    out["normal_strength"] = text_file::number(params.normal_strength);
    out["tiling"] = text_file::numbers(&params.tiling);
    out["cutoff"] = text_file::number(params.cutoff);
    out["double_sided"] = text_file::flag(params.double_sided);
    out["green_down"] = text_file::flag(params.flip_green);
    // Left out of an opaque material, whose file is then as it was.
    if params.transparent {
        out["transparent"] = text_file::flag(true);
        out["opacity"] = text_file::number(params.opacity);
    }
    let mut maps = Table::new();
    maps.set_implicit(true);
    for slot in SLOTS {
        let Some(map) = material.map(slot) else {
            continue;
        };
        let mut table = Table::new();
        let bits = map.texture.bits();
        table["texture"] = match name_of(map.texture) {
            Some(name) => text_file::explained(&format!("{bits:016x}"), &name),
            None => text_file::identity(bits),
        };
        if slot.is_single() {
            table["channel"] = text_file::text(CHANNELS[usize::from(map.channel.min(3))]);
        }
        maps.insert(key(slot), Item::Table(table));
    }
    out["maps"] = Item::Table(maps);
    out
}

fn decode(document: &DocumentMut) -> Result<(MaterialId, Pbr), String> {
    let mut file = Reader::new(document);
    let id = file
        .identity("id")?
        .and_then(MaterialId::from_bits)
        .ok_or("It has no `id`.")?;
    let mut params = Params::default();
    file.numbers("color", &mut params.color)?;
    file.number("metallic", &mut params.metal)?;
    file.number("roughness", &mut params.roughness)?;
    file.number("specular", &mut params.specular)?;
    file.number("normal_strength", &mut params.normal_strength)?;
    file.numbers("tiling", &mut params.tiling)?;
    file.number("cutoff", &mut params.cutoff)?;
    file.flag("double_sided", &mut params.double_sided)?;
    file.flag("green_down", &mut params.flip_green)?;
    file.flag("transparent", &mut params.transparent)?;
    file.number("opacity", &mut params.opacity)?;
    let mut material = Pbr {
        params: params.clamped(),
        ..Pbr::default()
    };
    if let Some(mut maps) = file.table("maps")? {
        for slot in SLOTS {
            let Some(mut table) = maps.table(key(slot))? else {
                continue;
            };
            let texture = table
                .identity("texture")?
                .and_then(TextureId::from_bits)
                .ok_or_else(|| table.wrong("texture", "there"))?;
            let mut channel = 0;
            if let Some(name) = table.text("channel")? {
                channel = CHANNELS
                    .iter()
                    .position(|known| *known == name)
                    .ok_or_else(|| table.wrong("channel", "\"r\", \"g\", \"b\" or \"a\""))?
                    as u8;
            }
            table.finish()?;
            material.maps[slot as usize] = Some(Map { texture, channel });
        }
        maps.finish()?;
    }
    file.finish()?;
    Ok((id, material))
}

pub fn load(path: &Path) -> Result<(MaterialId, Pbr), String> {
    decode(&text_file::read(path, VERSION)?)
}

/// Writes the material, over its file if it has one, whose comments stay.
pub fn save(
    id: MaterialId,
    material: &Pbr,
    path: &Path,
    name_of: &dyn Fn(TextureId) -> Option<String>,
) -> io::Result<()> {
    text_file::save(path, &document(id, material, name_of))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        models::model,
        textures::{Kind, Texture},
    };

    /// What a model holds of a material becomes textures and a material of the library
    /// that refers to them and reads back the same.
    #[test]
    fn a_material_of_a_model_is_saved_and_read_back() {
        let picture = |rgba: [u8; 4]| model::Picture {
            size: [1, 1],
            rgba: rgba.to_vec(),
        };
        let pictures = [picture([200, 10, 10, 255]), picture([255, 128, 255, 255])];
        let own = model::Material {
            color: [1.0; 3],
            roughness: 1.0,
            metal: 0.25,
            color_map: Some(0),
            surface_map: Some(1),
            ..Default::default()
        };
        let mut added: Vec<(Slot, Texture)> = Vec::new();
        let material = Pbr::from_model(&own, &pictures, "rock.usdz", |slot, texture| {
            added.push((slot, texture));
            Ok(TextureId::from_bits(added.len() as u64).unwrap())
        })
        .unwrap();
        // The blue of the surface is all white: only the roughness has a texture.
        let kinds: Vec<_> = added.iter().map(|(slot, t)| (*slot, t.kind)).collect();
        assert_eq!(
            kinds,
            [
                (Slot::Color, Kind::Color),
                (Slot::Roughness, Kind::Grayscale)
            ]
        );
        assert!(material.map(Slot::Metal).is_none());

        let id = MaterialId::random();
        let name = format!("{:x}{SUFFIX}", id.bits());
        let path = std::env::temp_dir().join(name);
        save(id, &material, &path, &|_| Some("Rock".into())).unwrap();
        let read = load(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(read.unwrap(), (id, material));
    }
}
