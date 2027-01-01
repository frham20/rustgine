//! `.model.toml`: a model as text. Its geometry comes from the file of the same name
//! beside it, or from the one of the content that `source` names: a USD file, or an
//! `.rgmodel` when there is no USD file to keep. The text
//! says what the library adds to it: its identity, how far each level of detail is
//! drawn, whether and at which level it casts shadows, what each level is made of, and the materials
//! of the library that it wears.
//!
//! ```toml
//! version = 1
//! id = "4be1c07a99d2305f"
//! levels_end_m = [45.0, 110.0, 240.0]
//! hide_m = 900.0            # 0 for a model that is never hidden
//! cast_shadows = false      # no copy casts a shadow; left out if they can
//! shadow_lod_bias = 1       # shadows drawn a level coarser; left out for 0
//! billboard_lod = 2        # LOD 2 is a billboard; left out without one
//! collision = "manual"     # or "none"; left out for what is found in the mesh
//! collision_foliage = false # the aircraft go through the leaves, in manual mode
//! source = "Props/rock.usdz"  # from the content folder; left out for the file of
//!                           # the same name beside this one
//!
//! # Or, in place of `billboard_lod`, every level, as the editor writes them once one
//! # of them is changed. Left out, the levels are those of the source.
//! [[lods]]                  # LOD 0, the finest of the source
//! level = 0
//! [[lods]]
//! auto = "mesh"             # made from LOD 0
//! [[lods]]
//! file = "Rock.lod2.usdz"   # a file of its own, beside this one
//! # path = "Props/boulder.usdz"  # or any file of the content folder
//! [[lods]]
//! auto = "billboard"
//! atlas = 1024              # the width of its atlas, in pixels
//!
//! # A level of voxels:
//! # auto = "voxels"
//! # voxels = 32             # cubes, along the longest side of the model
//! # voxel_grid = [32, 16, 24]  # or else so many across, up and along
//! # coverage = 15           # percent of a voxel face that the surface must cover
//! # smooth = false          # lit as boxes instead of as the surface
//!
//! [[collision_shapes]]     # in manual mode, in metres in the space of the model
//! shape = "capsule"        # an upright post
//! at = [0.0, 0.0]          # along X and Z
//! bottom_m = 0.0
//! top_m = 6.0
//! radius_m = 0.3
//! [[collision_shapes]]
//! shape = "box"            # or "relief", the top of the mesh, with `margin_m`
//! center = [0.0, 0.5, 0.0]
//! size = [1.0, 1.0, 1.0]
//! turn_deg = 0.0           # about the vertical
//!
//! [[materials]]
//! name = "Paint"            # its name in the source file
//! material = "9f3a61c2d07b4e18"
//! file_pictures = { base_color = "5be0...", normal = "1c9a..." }  # what the file held
//! ```
//!
//! A distance that the file lacks is the one that the size of the model gives.

use super::{
    impostor,
    lods::{Auto, Lod, Origin, ATLAS_WIDTHS},
    model::{Distances, Model, MAX_LEVELS},
    solid::{Collision, Mode, Shape, MOST_SHAPES},
    voxels::{Grid, Voxels, MOST_A_SIDE},
};
use crate::{
    content,
    ecs::id::{MaterialId, ModelId},
    materials::{file::key as slot_key, SLOTS},
    text_file::{self, Reader},
};
use std::{
    io,
    path::{Path, PathBuf},
};
use toml_edit::{ArrayOfTables, DocumentMut, InlineTable, Item, Table};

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
    /// The checksum of the picture that the source file gave each slot when it was last
    /// read, in the order of `SLOTS`. A texture of the library that still holds it was
    /// not changed, and takes the new picture of a file that was.
    pub pictures: Pictures,
}

/// The pictures of a material of a source, as `Worn::pictures` keeps them.
pub type Pictures = [Option<u64>; SLOTS.len()];

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    pub id: ModelId,
    /// Where the first levels of the model end, at most `MAX_LEVELS - 1` of them.
    pub levels_end_m: Option<Vec<f32>>,
    /// 0 for never.
    pub hide_m: Option<f32>,
    /// As `Distances::cast_shadows`.
    pub cast_shadows: bool,
    /// As `Distances::shadow_lod_bias`.
    pub shadow_lod_bias: u32,
    /// The level that is a billboard made of the finest one, in place of it and of
    /// those after it: 1 to `MAX_LEVELS - 1`.
    pub billboard_lod: Option<u32>,
    /// What each level of detail is made of, the finest first; empty for the levels
    /// of the source. With a list, `billboard_lod` says nothing.
    pub lods: Vec<Lod>,
    /// The path of the file of the geometry from the content folder, if it is not the
    /// file of the same name beside the text.
    pub source: Option<String>,
    /// What is solid of it.
    pub collision: Collision,
    /// In the order of the source.
    pub materials: Vec<Worn>,
}

impl Settings {
    /// What says `model` as it is.
    pub fn of(model: &Model) -> Self {
        Self {
            id: model.id,
            levels_end_m: Some(
                model.distances.ends_m[..model.levels.len().saturating_sub(1)].to_vec(),
            ),
            hide_m: Some(model.distances.hide_m.unwrap_or(0.0)),
            cast_shadows: model.distances.cast_shadows,
            shadow_lod_bias: model.distances.shadow_lod_bias,
            // A model does not say which of its levels was asked for.
            billboard_lod: None,
            lods: Vec::new(),
            source: None,
            collision: Collision::default(),
            materials: model
                .own_materials()
                .map(|material| Worn {
                    name: material.name.clone(),
                    material: material.link,
                    pictures: Pictures::default(),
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

    /// The distances of a model of `levels` levels: those that the text says, and for
    /// the others those of `own`.
    pub fn distances(&self, own: Distances, levels: usize) -> Distances {
        let mut distances = own;
        let said = self.levels_end_m.iter().flatten();
        for (end, &said) in distances.ends_m.iter_mut().zip(said) {
            *end = said;
        }
        if let Some(hide) = self.hide_m {
            distances.hide_m = (hide > 0.0).then_some(hide);
        }
        distances.cast_shadows = self.cast_shadows;
        distances.shadow_lod_bias = self.shadow_lod_bias;
        distances.fitted(levels)
    }

    /// Gives a model the distances that the text says.
    pub fn space(&self, model: &mut Model) {
        model.distances = self.distances(model.distances, model.levels.len());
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
    if let Some(ends) = settings
        .levels_end_m
        .as_ref()
        .filter(|ends| !ends.is_empty())
    {
        out["levels_end_m"] = text_file::numbers(ends);
    }
    if let Some(hide) = settings.hide_m {
        out["hide_m"] = text_file::number(hide);
    }
    if !settings.cast_shadows {
        out["cast_shadows"] = text_file::flag(false);
    }
    if settings.shadow_lod_bias > 0 {
        out["shadow_lod_bias"] = text_file::integer(settings.shadow_lod_bias);
    }
    if let Some(level) = settings.billboard_lod {
        out["billboard_lod"] = text_file::integer(level);
    }
    if let Some(source) = &settings.source {
        out["source"] = text_file::text(source);
    }
    let collision = &settings.collision;
    match collision.mode {
        Mode::Auto => {}
        Mode::None => out["collision"] = text_file::text("none"),
        Mode::Manual => out["collision"] = text_file::text("manual"),
    }
    if !collision.foliage {
        out["collision_foliage"] = text_file::flag(false);
    }
    if !collision.shapes.is_empty() {
        let shapes: ArrayOfTables = collision.shapes.iter().map(shape_table).collect();
        out["collision_shapes"] = Item::ArrayOfTables(shapes);
    }
    if !settings.lods.is_empty() {
        let lods: ArrayOfTables = settings.lods.iter().map(lod_table).collect();
        out["lods"] = Item::ArrayOfTables(lods);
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
            let mut pictures = InlineTable::new();
            for (slot, picture) in SLOTS.into_iter().zip(worn.pictures) {
                if let Some(picture) = picture {
                    pictures.insert(slot_key(slot), format!("{picture:016x}").into());
                }
            }
            if !pictures.is_empty() {
                table["file_pictures"] = Item::Value(pictures.into());
            }
            table
        })
        .collect();
    out["materials"] = Item::ArrayOfTables(materials);
    out
}

fn lod_table(lod: &Lod) -> Table {
    let mut table = Table::new();
    if let Some(auto) = lod.auto {
        table["auto"] = text_file::text(match auto {
            Auto::Mesh => "mesh",
            Auto::Billboard => "billboard",
            Auto::Voxels => "voxels",
        });
    }
    if lod.auto == Some(Auto::Billboard) || lod.atlas != impostor::WIDTH {
        table["atlas"] = text_file::integer(lod.atlas);
    }
    let voxels = lod.voxels;
    if lod.auto == Some(Auto::Voxels) || voxels != Voxels::default() {
        match voxels.grid {
            Grid::Cubes(most) => table["voxels"] = text_file::integer(most),
            Grid::Counts(counts) => table["voxel_grid"] = text_file::counts(&counts),
        }
        table["coverage"] = text_file::integer(voxels.coverage);
        table["smooth"] = text_file::flag(voxels.smooth);
    }
    match &lod.origin {
        Origin::None => {}
        Origin::Level(level) => table["level"] = text_file::integer(*level as u32),
        Origin::File(name) => table["file"] = text_file::text(name),
        Origin::Path(path) => table["path"] = text_file::text(path),
    }
    table
}

fn shape_table(shape: &Shape) -> Table {
    let mut table = Table::new();
    let numbers = |values: &[f32]| text_file::numbers(values);
    match *shape {
        Shape::Capsule {
            at,
            bottom,
            top,
            radius,
        } => {
            table["shape"] = text_file::text("capsule");
            table["at"] = numbers(&at.to_array());
            table["bottom_m"] = text_file::number(bottom);
            table["top_m"] = text_file::number(top);
            table["radius_m"] = text_file::number(radius);
        }
        Shape::Box {
            center,
            size,
            turn_deg,
        } => {
            table["shape"] = text_file::text("box");
            table["center"] = numbers(&center.to_array());
            table["size"] = numbers(&size.to_array());
            table["turn_deg"] = text_file::number(turn_deg);
        }
        Shape::Relief { margin } => {
            table["shape"] = text_file::text("relief");
            table["margin_m"] = text_file::number(margin);
        }
    }
    table
}

fn decode_shape(mut table: Reader) -> Result<Shape, String> {
    let shape = match table.text("shape")? {
        Some("capsule") => {
            let mut at = [0.0; 2];
            table.numbers("at", &mut at)?;
            let (mut bottom, mut top, mut radius) = (0.0, 2.0, 0.3);
            table.number("bottom_m", &mut bottom)?;
            table.number("top_m", &mut top)?;
            table.number("radius_m", &mut radius)?;
            Shape::Capsule {
                at: at.into(),
                bottom,
                top,
                radius,
            }
        }
        Some("box") => {
            let (mut center, mut size) = ([0.0, 0.5, 0.0], [1.0; 3]);
            table.numbers("center", &mut center)?;
            table.numbers("size", &mut size)?;
            let mut turn_deg = 0.0;
            table.number("turn_deg", &mut turn_deg)?;
            Shape::Box {
                center: center.into(),
                size: size.into(),
                turn_deg,
            }
        }
        Some("relief") => {
            let mut margin = 0.0;
            table.number("margin_m", &mut margin)?;
            Shape::Relief { margin }
        }
        _ => return Err(table.wrong("shape", "\"capsule\", \"box\" or \"relief\"")),
    };
    table.finish()?;
    Ok(shape.within_limits())
}

/// What the text says is solid.
fn decode_collision(file: &mut Reader) -> Result<Collision, String> {
    let mode = match file.text("collision")? {
        None | Some("auto") => Mode::Auto,
        Some("none") => Mode::None,
        Some("manual") => Mode::Manual,
        Some(_) => return Err(file.wrong("collision", "\"auto\", \"none\" or \"manual\"")),
    };
    let mut foliage = true;
    file.flag("collision_foliage", &mut foliage)?;
    let shapes: Vec<Shape> = file
        .tables("collision_shapes")?
        .into_iter()
        .map(decode_shape)
        .collect::<Result<_, _>>()?;
    if shapes.len() > MOST_SHAPES {
        return Err(format!(
            "There are more than {MOST_SHAPES} `[[collision_shapes]]`."
        ));
    }
    Ok(Collision {
        mode,
        foliage,
        shapes,
    })
}

/// Whether the end of `name` is that of a file of geometry.
fn is_geometry(name: &str) -> bool {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    extension.is_some_and(|extension| {
        SOURCES
            .iter()
            .any(|source| source.eq_ignore_ascii_case(extension))
    })
}

/// Whether `name` is that of a file of geometry in the folder of the text: it cannot
/// lead anywhere else.
fn is_beside(name: &str) -> bool {
    !name.contains(['/', '\\', ':']) && !name.starts_with('.') && is_geometry(name)
}

fn decode_lod(mut table: Reader) -> Result<Lod, String> {
    let auto = match table.text("auto")? {
        None => None,
        Some("mesh") => Some(Auto::Mesh),
        Some("billboard") => Some(Auto::Billboard),
        Some("voxels") => Some(Auto::Voxels),
        Some(_) => return Err(table.wrong("auto", "\"mesh\", \"billboard\" or \"voxels\"")),
    };
    let mut atlas = impostor::WIDTH;
    table.count("atlas", &mut atlas)?;
    // The nearest width below, or else the least.
    let atlas = ATLAS_WIDTHS
        .into_iter()
        .rev()
        .find(|&width| width <= atlas)
        .unwrap_or(ATLAS_WIDTHS[0]);
    let mut level = u32::MAX;
    table.count("level", &mut level)?;
    let file = table.text("file")?;
    if file.is_some_and(|name| !is_beside(name)) {
        return Err(table.wrong("file", "the name of a USD file beside this one"));
    }
    let path = table.text("path")?;
    if path.is_some_and(|path| !content::is_written(path) || !is_geometry(path)) {
        return Err(table.wrong("path", "the path of a USD file in the content folder"));
    }
    let origin = match (file, path) {
        (Some(name), _) => Origin::File(name.to_owned()),
        (None, Some(path)) => Origin::Path(path.to_owned()),
        (None, None) if level != u32::MAX => Origin::Level(level as usize),
        (None, None) => Origin::None,
    };
    let voxels = decode_voxels(&mut table)?;
    table.finish()?;
    Ok(Lod {
        auto,
        origin,
        atlas,
        voxels,
    })
}

fn decode_voxels(table: &mut Reader) -> Result<Voxels, String> {
    let mut voxels = Voxels::default();
    let side = |count: u32| count.clamp(1, MOST_A_SIDE);
    let mut most = u32::MAX;
    table.count("voxels", &mut most)?;
    let counts = table.counts("voxel_grid")?;
    match counts[..] {
        [] if most != u32::MAX => voxels.grid = Grid::Cubes(side(most)),
        [] => {}
        [across, up, along] => voxels.grid = Grid::Counts([across, up, along].map(side)),
        _ => return Err(table.wrong("voxel_grid", "three numbers")),
    }
    table.count("coverage", &mut voxels.coverage)?;
    voxels.coverage = voxels.coverage.min(100);
    // Files written while there was a setting for the number of colours have it.
    table.count("colors", &mut 0)?;
    table.flag("smooth", &mut voxels.smooth)?;
    Ok(voxels)
}

fn decode(document: &DocumentMut) -> Result<Settings, String> {
    let mut file = Reader::new(document);
    let id = file
        .identity("id")?
        .and_then(ModelId::from_bits)
        .ok_or("It has no `id`.")?;
    let ends = file.number_list("levels_end_m", MAX_LEVELS - 1)?;
    let mut hide = f32::NAN;
    file.number("hide_m", &mut hide)?;
    let mut cast_shadows = true;
    file.flag("cast_shadows", &mut cast_shadows)?;
    let mut shadow_lod_bias = 0;
    file.count("shadow_lod_bias", &mut shadow_lod_bias)?;
    let mut billboard = 0;
    file.count("billboard_lod", &mut billboard)?;
    let lods: Vec<Lod> = file
        .tables("lods")?
        .into_iter()
        .map(decode_lod)
        .collect::<Result<_, _>>()?;
    let finest = Lod::from_file(Origin::Level(0));
    if lods.len() > MAX_LEVELS {
        return Err(format!("There are more than {MAX_LEVELS} `[[lods]]`."));
    }
    if lods.first().is_some_and(|lod| *lod != finest) {
        return Err("The first `[[lods]]` is the finest of the source: `level = 0`.".into());
    }
    let source = file.text("source")?;
    if source.is_some_and(|source| !content::is_written(source) || !is_geometry(source)) {
        return Err(file.wrong("source", "the path of a USD file in the content folder"));
    }
    let source = source.map(str::to_owned);
    let collision = decode_collision(&mut file)?;
    let mut materials = Vec::new();
    for mut table in file.tables("materials")? {
        let name = table
            .text("name")?
            .ok_or_else(|| table.wrong("name", "there"))?
            .to_owned();
        let material = table.identity("material")?.and_then(MaterialId::from_bits);
        let mut pictures = Pictures::default();
        if let Some(mut read) = table.table("file_pictures")? {
            for (slot, picture) in SLOTS.into_iter().zip(&mut pictures) {
                *picture = read.identity(slot_key(slot))?;
            }
            read.finish()?;
        }
        table.finish()?;
        materials.push(Worn {
            name,
            material,
            pictures,
        });
    }
    file.finish()?;
    Ok(Settings {
        id,
        // A number that was read is finite.
        levels_end_m: ends,
        hide_m: hide.is_finite().then_some(hide),
        cast_shadows,
        shadow_lod_bias: shadow_lod_bias.min(MAX_LEVELS as u32 - 1),
        // The finest level is never a billboard.
        billboard_lod: (billboard > 0).then_some(billboard.min(MAX_LEVELS as u32 - 1)),
        lods,
        source,
        collision,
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

/// The path that the text at `path` names the file of its geometry by, if it names it.
pub fn named_source(path: &Path) -> Option<String> {
    load(path).ok()?.source
}

/// The file that the geometry of the model of `path` comes from, if it is there.
pub fn source_path(path: &Path) -> Option<PathBuf> {
    match named_source(path) {
        Some(named) => content::file_of(&named).filter(|source| source.is_file()),
        None => own_source(path),
    }
}

/// The file of geometry that has the name of the text at `path`, if there is one.
pub fn own_source(path: &Path) -> Option<PathBuf> {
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
            levels_end_m: Some(vec![10.0, 20.0, 30.0]),
            hide_m: Some(0.0),
            cast_shadows: false,
            shadow_lod_bias: 2,
            billboard_lod: Some(2),
            source: Some("Props/rock.usdz".into()),
            collision: Collision {
                mode: Mode::Manual,
                foliage: false,
                shapes: vec![
                    Shape::Capsule {
                        at: [0.5, -0.5].into(),
                        bottom: 0.0,
                        top: 4.0,
                        radius: 0.25,
                    },
                    Shape::Box {
                        center: [0.0, 1.0, 0.0].into(),
                        size: [2.0, 2.0, 1.0].into(),
                        turn_deg: 30.0,
                    },
                    Shape::Relief { margin: -0.1 },
                ],
            },
            lods: vec![
                Lod::from_file(Origin::Level(0)),
                Lod::made(Auto::Mesh),
                Lod {
                    auto: Some(Auto::Billboard),
                    origin: Origin::File("Rock.lod2.usdz".into()),
                    atlas: 512,
                    voxels: Voxels {
                        grid: Grid::Counts([8, 4, 6]),
                        coverage: 30,
                        smooth: false,
                    },
                },
                Lod::from_file(Origin::Path("Props/boulder.usdc".into())),
                Lod::from_file(Origin::None),
            ],
            materials: vec![
                Worn {
                    name: "Paint".into(),
                    material: Some(MaterialId::random()),
                    pictures: [Some(7), None, Some(u64::MAX), None],
                },
                Worn {
                    name: "Glass".into(),
                    material: None,
                    pictures: Pictures::default(),
                },
            ],
        };
        let text = document(&settings, &|_| Some("Red".into())).to_string();
        let read = decode(&text_file::parse(&text, VERSION).unwrap()).unwrap();
        assert_eq!(read, settings);

        let bare = format!("version = 1\nid = \"{:016x}\"\n", settings.id.bits());
        let read = decode(&text_file::parse(&bare, VERSION).unwrap()).unwrap();
        assert_eq!((read.levels_end_m, read.hide_m), (None, None));
        assert_eq!((read.cast_shadows, read.shadow_lod_bias), (true, 0));
        assert_eq!(read.billboard_lod, None);
        assert!(read.lods.is_empty());

        // A level cannot name a file of another folder.
        let outside = format!("{bare}[[lods]]\nlevel = 0\n[[lods]]\nfile = \"../a.usdz\"\n");
        let read = decode(&text_file::parse(&outside, VERSION).unwrap());
        assert!(read.is_err());
    }
}
