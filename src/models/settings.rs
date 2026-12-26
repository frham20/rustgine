//! `.model.toml`: a model as text. Its geometry comes from the file of the same name
//! beside it, a USD file, or an `.rgmodel` when there is no USD file to keep. The text
//! says what the library adds to it: its identity, how far each level of detail is
//! drawn, which level is a billboard, and the materials of the library that it wears.
//!
//! ```toml
//! version = 1
//! id = "4be1c07a99d2305f"
//! levels_end_m = [45.0, 110.0, 240.0]
//! hide_m = 900.0            # 0 for a model that is never hidden
//! billboard_lod = 2         # LOD 2 is a billboard; left out without one
//!
//! [[materials]]
//! name = "Paint"            # its name in the source file
//! material = "9f3a61c2d07b4e18"
//! ```
//!
//! A distance that the file lacks is the one that the size of the model gives.

use super::model::{Model, MAX_LEVELS};
use crate::{
    ecs::id::{MaterialId, ModelId},
    text_file::{self, Reader},
};
use std::{
    io,
    path::{Path, PathBuf},
};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table};

pub const SUFFIX: &str = ".model.toml";
const VERSION: u32 = 1;
/// The extensions of the file that the geometry comes from, the first that is there.
pub const SOURCES: [&str; 5] = ["usdz", "usdc", "usda", "usd", super::file::EXTENSION];

/// A material of the source, and the one of the library that it is.
#[derive(Clone, PartialEq, Debug)]
pub struct Worn {
    /// Its name in the source file.
    pub name: String,
    pub material: Option<MaterialId>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    pub id: ModelId,
    pub levels_end_m: Option<[f32; 3]>,
    /// 0 for never.
    pub hide_m: Option<f32>,
    /// The level that is a billboard made of the finest one, in place of it and of
    /// those after it: 1 to `MAX_LEVELS - 1`.
    pub billboard_lod: Option<u32>,
    /// In the order of the source.
    pub materials: Vec<Worn>,
}

impl Settings {
    /// What says `model` as it is.
    pub fn of(model: &Model) -> Self {
        Self {
            id: model.id,
            levels_end_m: Some(model.distances.ends_m),
            hide_m: Some(model.distances.hide_m.unwrap_or(0.0)),
            // A model does not say which of its levels was asked for.
            billboard_lod: None,
            materials: model
                .own_materials()
                .map(|material| Worn {
                    name: material.name.clone(),
                    material: material.link,
                })
                .collect(),
        }
    }

    /// The material of the library that the text gives the one at `index` of the
    /// source, which is called `name`.
    fn worn(&self, index: usize, name: &str) -> Option<MaterialId> {
        let same = |worn: &&Worn| worn.name == name;
        let here = self.materials.get(index).filter(same);
        here.or_else(|| self.materials.iter().find(same))?.material
    }

    /// The names of the materials of the source that wear one of the library.
    pub fn replaced(&self) -> Vec<String> {
        let linked = self.materials.iter().filter(|worn| worn.material.is_some());
        linked.map(|worn| worn.name.clone()).collect()
    }

    /// Has a model, as its source holds it, wear the materials of the library that
    /// the text says.
    pub fn link(&self, model: &mut Model) {
        for index in 0..model.materials.len() {
            if let Some(material) = self.worn(index, &model.materials[index].name) {
                model.link(index, material);
            }
        }
    }

    /// Gives a model the distances that the text says.
    pub fn space(&self, model: &mut Model) {
        let mut distances = model.distances;
        distances.ends_m = self.levels_end_m.unwrap_or(distances.ends_m);
        if let Some(hide) = self.hide_m {
            distances.hide_m = (hide > 0.0).then_some(hide);
        }
        model.distances = distances.fitted(model.levels.len());
    }

    /// Gives a model, as its source holds it, all that the text says.
    pub fn apply(&self, model: &mut Model) {
        model.id = self.id;
        self.link(model);
        self.space(model);
    }
}

/// The text of a model. `name_of` says what a material is called, to say it beside its
/// identity.
fn document(settings: &Settings, name_of: &dyn Fn(MaterialId) -> Option<String>) -> DocumentMut {
    let mut out = text_file::new(VERSION);
    out["id"] = text_file::identity(settings.id.bits());
    if let Some(ends) = settings.levels_end_m {
        out["levels_end_m"] = text_file::numbers(&ends);
    }
    if let Some(hide) = settings.hide_m {
        out["hide_m"] = text_file::number(hide);
    }
    if let Some(level) = settings.billboard_lod {
        out["billboard_lod"] = text_file::integer(level);
    }
    let materials: ArrayOfTables = settings
        .materials
        .iter()
        .map(|worn| {
            let mut table = Table::new();
            table["name"] = text_file::text(&worn.name);
            if let Some(id) = worn.material {
                let bits = id.bits();
                table["material"] = match name_of(id) {
                    Some(name) => text_file::explained(&format!("{bits:016x}"), &name),
                    None => text_file::identity(bits),
                };
            }
            table
        })
        .collect();
    out["materials"] = Item::ArrayOfTables(materials);
    out
}

fn decode(document: &DocumentMut) -> Result<Settings, String> {
    let mut file = Reader::new(document);
    let id = file
        .identity("id")?
        .and_then(ModelId::from_bits)
        .ok_or("It has no `id`.")?;
    let mut ends = [f32::NAN; 3];
    file.numbers("levels_end_m", &mut ends)?;
    let mut hide = f32::NAN;
    file.number("hide_m", &mut hide)?;
    let mut billboard = 0;
    file.count("billboard_lod", &mut billboard)?;
    let mut materials = Vec::new();
    for mut table in file.tables("materials")? {
        let name = table
            .text("name")?
            .ok_or_else(|| table.wrong("name", "there"))?
            .to_owned();
        let material = table.identity("material")?.and_then(MaterialId::from_bits);
        table.finish()?;
        materials.push(Worn { name, material });
    }
    file.finish()?;
    Ok(Settings {
        id,
        // A number that was read is finite.
        levels_end_m: ends[0].is_finite().then_some(ends),
        hide_m: hide.is_finite().then_some(hide),
        // The finest level is never a billboard.
        billboard_lod: (billboard > 0).then_some(billboard.min(MAX_LEVELS as u32 - 1)),
        materials,
    })
}

pub fn load(path: &Path) -> Result<Settings, String> {
    decode(&text_file::read(path, VERSION)?)
}

/// Writes the text of a model, over its file if it has one, whose comments stay.
pub fn save(
    settings: &Settings,
    path: &Path,
    name_of: &dyn Fn(MaterialId) -> Option<String>,
) -> io::Result<()> {
    text_file::save(path, &document(settings, name_of))
}

/// The name of the model of the text at `path`.
fn name_of(path: &Path) -> &str {
    crate::content::name_of(path, SUFFIX).unwrap_or("model")
}

/// The file beside the text at `path` with the extension `extension`.
pub fn beside(path: &Path, extension: &str) -> PathBuf {
    path.with_file_name(format!("{}.{extension}", name_of(path)))
}

/// The file that the geometry of the model of `path` comes from, if it is there.
pub fn source_path(path: &Path) -> Option<PathBuf> {
    SOURCES
        .iter()
        .map(|extension| beside(path, extension))
        .find(|source| source.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is written is what is read back, and what the file does not say is left
    /// to the model.
    #[test]
    fn the_settings_of_a_model_are_read_back() {
        let settings = Settings {
            id: ModelId::random(),
            levels_end_m: Some([10.0, 20.0, 30.0]),
            hide_m: Some(0.0),
            billboard_lod: Some(2),
            materials: vec![
                Worn {
                    name: "Paint".into(),
                    material: Some(MaterialId::random()),
                },
                Worn {
                    name: "Glass".into(),
                    material: None,
                },
            ],
        };
        let text = document(&settings, &|_| Some("Red".into())).to_string();
        let read = decode(&text_file::parse(&text, VERSION).unwrap()).unwrap();
        assert_eq!(read, settings);

        let bare = format!("version = 1\nid = \"{:016x}\"\n", settings.id.bits());
        let read = decode(&text_file::parse(&bare, VERSION).unwrap()).unwrap();
        assert_eq!((read.levels_end_m, read.hide_m), (None, None));
        assert_eq!(read.billboard_lod, None);
    }
}
