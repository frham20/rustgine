//! `.biome.toml`: a biome as text. It names each model of the library by its identity, and
//! holds only how the biome sows it. The name of the biome is that of its file.
//!
//! ```toml
//! version = 1
//! forest_density = 1.0
//! grass_density = 100
//!
//! [[trees]]
//! name = "Rock"
//! model = "9f3a61c2d07b4e18"
//! forest_density = 0.6
//! scale_min = 0.8
//! ```
//!
//! The bushes of the undergrowth are `[[undergrowth]]` tables, which hold a `cover` in
//! place of `forest_density`: the share of the ground that their colonies cover.
//! `undergrowth_density` multiplies those covers; a biome without any leaves it out.
//!
//! The plants of the grass are `[[grass_plants]]` tables, and the materials of the grass and
//! of its plants are named by their identities (`grass_material`, `material`).
//!
//! A value that the file lacks is that of the default biome, and a number out of its range
//! comes back into it.
//!
//! An entry without a `model` is a tree of the tree editor, which biomes grew before: it
//! is left out, and `decode` says which entries were.
//!
//! `.rgbiome`, the `key=value` lines that a biome was before, is still read.

use super::biome::{
    clean_name, Biome, BiomeTree, Plant, PlantShape, Skin, DEFAULT_BUSH_COVER, MAX_PLANTS,
    MAX_TREES, MAX_UNDERGROWTH,
};
use crate::{
    ecs::id::{EffectId, MaterialId, ModelId},
    text_file::{self, Reader},
    trees::params::Field,
};
use std::{collections::HashMap, fs, io, path::Path};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table};

pub const SUFFIX: &str = ".biome.toml";
pub const OLD_EXTENSION: &str = "rgbiome";
const VERSION: u32 = 1;
/// The key of a number of a model, `tree.N.key` or `bush.N.key` after `kind`, as the
/// model and the key.
fn of_entry<'a>(key: &'a str, kind: &str) -> Option<(usize, &'a str)> {
    let (at, key) = key.strip_prefix(kind)?.strip_prefix('.')?.split_once('.')?;
    Some((at.parse().ok()?, key))
}

/// The tables of models, each with its name and its identity.
fn model_tables(models: &[BiomeTree]) -> Vec<Table> {
    models
        .iter()
        .map(|model| {
            let mut table = Table::new();
            table["name"] = text_file::text(&model.name);
            table["model"] = text_file::identity(model.model.bits());
            table
        })
        .collect()
}

/// A biome as the keys of a text: those of its own file, and of the biome of a map.
pub fn document(biome: &Biome) -> DocumentMut {
    let mut out = text_file::new(VERSION);
    let mut trees = model_tables(&biome.trees);
    let mut bushes = model_tables(&biome.undergrowth);
    let mut copy = biome.clone();
    copy.visit(&mut |key, field| match of_entry(key, "tree") {
        Some((at, key)) => trees[at][key] = text_file::field(&field),
        None => out[key] = text_file::field(&field),
    });
    let grows_bushes = !bushes.is_empty();
    copy.visit_undergrowth(&mut |key, field| match of_entry(key, "bush") {
        Some((at, key)) => bushes[at][key] = text_file::field(&field),
        // Its density, which says nothing where it keeps its default with no bush.
        None if grows_bushes || biome.undergrowth_density != 1.0 => {
            out[key] = text_file::field(&field)
        }
        None => {}
    });
    let trees: ArrayOfTables = trees.into_iter().collect();
    out["trees"] = Item::ArrayOfTables(trees);
    let bushes: ArrayOfTables = bushes.into_iter().collect();
    if !bushes.is_empty() {
        out["undergrowth"] = Item::ArrayOfTables(bushes);
    }
    if let Some(effect) = biome.ambiance {
        out["ambiance"] = text_file::identity(effect.bits());
    }
    let grass = &biome.grass;
    write_skin(out.as_table_mut(), "grass_", grass.skin);
    let plants: ArrayOfTables = grass.plants.iter().flatten().map(plant_table).collect();
    if !plants.is_empty() {
        out["grass_plants"] = Item::ArrayOfTables(plants);
    }
    out
}

/// The keys of a skin, after `prefix`. A plain one writes nothing.
fn write_skin(table: &mut Table, prefix: &str, skin: Skin) {
    if let Some(id) = skin.material {
        table[&format!("{prefix}material")] = text_file::identity(id.bits());
    }
    for (key, mut cells) in [("columns", skin.columns), ("rows", skin.rows)] {
        if cells != 1 {
            table[&format!("{prefix}{key}")] =
                text_file::field(&Field::Count(&mut cells, 1, u32::MAX));
        }
    }
}

fn read_skin(table: &mut Reader, prefix: &str) -> Result<Skin, String> {
    let mut skin = Skin::PLAIN;
    skin.material = table
        .identity(&format!("{prefix}material"))?
        .and_then(MaterialId::from_bits);
    table.count(&format!("{prefix}columns"), &mut skin.columns)?;
    table.count(&format!("{prefix}rows"), &mut skin.rows)?;
    Ok(skin)
}

fn plant_table(plant: &Plant) -> Table {
    let mut table = Table::new();
    table["shape"] = text_file::text(plant.shape.key());
    for (key, mut value) in [
        ("share", plant.share_percent),
        ("cover", plant.cover_percent),
    ] {
        table[key] = text_file::field(&Field::Count(&mut value, 0, 100));
    }
    table["patch_m"] = text_file::number(plant.patch_m);
    table["height_m"] = text_file::number(plant.height_m);
    table["width_m"] = text_file::number(plant.width_m);
    table["color"] = text_file::numbers(&plant.color);
    table["heart"] = text_file::numbers(&plant.heart);
    write_skin(&mut table, "", plant.skin);
    table
}

fn read_plant(mut table: Reader) -> Result<Plant, String> {
    let shape = table
        .text("shape")?
        .and_then(PlantShape::from_key)
        .ok_or_else(|| table.wrong("shape", "\"blade\", \"leaf\" or \"flower\""))?;
    let mut plant = Plant::new(shape);
    table.count("share", &mut plant.share_percent)?;
    table.count("cover", &mut plant.cover_percent)?;
    table.number("patch_m", &mut plant.patch_m)?;
    table.number("height_m", &mut plant.height_m)?;
    table.number("width_m", &mut plant.width_m)?;
    table.numbers("color", &mut plant.color)?;
    table.numbers("heart", &mut plant.heart)?;
    plant.skin = read_skin(&mut table, "")?;
    table.finish()?;
    Ok(plant)
}

/// The biome of the keys that `file` reads, without its name, and a bit for each entry
/// of the file that was left out, the first entry in the lowest bit.
pub fn decode(mut file: Reader) -> Result<(Biome, u8), String> {
    let tables = file.tables("trees")?;
    if tables.len() > MAX_TREES {
        return Err(format!("It has more than {MAX_TREES} trees."));
    }
    let mut biome = Biome::default();
    let mut left_out = 0;
    // Biomes of before each tree had a density gave each a share, 100 if it is left out.
    let (mut shares, mut lost, mut shared) = (Vec::new(), 0.0, false);
    let mut kept = Vec::new();
    for (at, mut table) in tables.into_iter().enumerate() {
        let mut share = -1.0;
        table.number("share", &mut share)?;
        shared |= share >= 0.0;
        let share = if share < 0.0 { 100.0 } else { share };
        let Some(model) = table.identity("model")?.and_then(ModelId::from_bits) else {
            left_out |= 1 << at;
            lost += share;
            continue;
        };
        let name = table
            .text("name")?
            .ok_or_else(|| table.wrong("name", "there"))?;
        biome.trees.push(BiomeTree::new(&clean_name(name), model));
        shares.push(share);
        kept.push(table);
    }
    let mut failed = Ok(());
    biome.visit(&mut |key: &str, field: Field| {
        failed =
            std::mem::replace(&mut failed, Ok(())).and_then(|()| match of_entry(key, "tree") {
                Some((at, key)) => kept[at].field(key, field),
                None => file.field(key, field),
            });
    });
    failed?;
    if shared {
        biome.set_shares(&shares, lost);
    }
    for table in kept {
        table.finish()?;
    }
    let tables = file.tables("undergrowth")?;
    if tables.len() > MAX_UNDERGROWTH {
        return Err(format!(
            "It has more than {MAX_UNDERGROWTH} models in its undergrowth."
        ));
    }
    let mut kept = Vec::new();
    for mut table in tables {
        let model = table
            .identity("model")?
            .and_then(ModelId::from_bits)
            .ok_or_else(|| table.wrong("model", "there"))?;
        let name = table
            .text("name")?
            .ok_or_else(|| table.wrong("name", "there"))?;
        biome.undergrowth.push(BiomeTree {
            density: DEFAULT_BUSH_COVER,
            ..BiomeTree::new(&clean_name(name), model)
        });
        kept.push(table);
    }
    let mut failed = Ok(());
    biome.visit_undergrowth(&mut |key: &str, field: Field| {
        failed =
            std::mem::replace(&mut failed, Ok(())).and_then(|()| match of_entry(key, "bush") {
                Some((at, key)) => kept[at].field(key, field),
                None => file.field(key, field),
            });
    });
    failed?;
    for table in kept {
        table.finish()?;
    }
    biome.ambiance = file.identity("ambiance")?.and_then(EffectId::from_bits);
    biome.grass.skin = read_skin(&mut file, "grass_")?;
    let plants = file.tables("grass_plants")?;
    if plants.len() > MAX_PLANTS {
        return Err(format!(
            "It has more than {MAX_PLANTS} plants in its grass."
        ));
    }
    for (place, table) in biome.grass.plants.iter_mut().zip(plants) {
        *place = Some(read_plant(table)?);
    }
    file.finish()?;
    Ok((biome.clamped(), left_out))
}

/// The biome of the text of an old file.
fn parse_old(text: &str) -> Result<Biome, String> {
    let lines: HashMap<&str, &str> = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect();
    match lines
        .get(OLD_EXTENSION)
        .map(|version| version.parse::<u32>())
    {
        Some(Ok(VERSION)) => {}
        Some(Ok(version)) => {
            return Err(format!(
                "Its version is {version}, this program reads {VERSION}."
            ))
        }
        _ => return Err("It is not a Rustgine biome.".into()),
    }
    let mut biome = Biome::default();
    if let Some(name) = lines.get("name") {
        biome.name = clean_name(name);
    }
    // The entries of the file that are models, by their number there.
    let mut kept = Vec::new();
    let (mut shares, mut lost) = (Vec::new(), 0.0);
    for i in 0..MAX_TREES {
        let Some(name) = lines.get(format!("tree.{i}.name").as_str()) else {
            break;
        };
        let line = lines.get(format!("tree.{i}.share").as_str());
        let share = line.and_then(|text| text.parse::<f32>().ok());
        let share = share.filter(|share| share.is_finite()).unwrap_or(100.0);
        let model = lines
            .get(format!("tree.{i}.model").as_str())
            .and_then(|bits| u64::from_str_radix(bits, 16).ok())
            .and_then(ModelId::from_bits);
        match model {
            Some(model) => {
                biome.trees.push(BiomeTree::new(&clean_name(name), model));
                kept.push(i);
                shares.push(share);
            }
            None => lost += share,
        }
    }
    biome.visit(&mut |key: &str, field: Field| {
        let text = match of_entry(key, "tree") {
            Some((at, key)) => lines.get(format!("tree.{}.{key}", kept[at]).as_str()),
            None => lines.get(key),
        };
        let Some(text) = text else { return };
        match field {
            Field::Number(value, ..) => {
                if let Some(read) = text.parse::<f32>().ok().filter(|read| read.is_finite()) {
                    *value = read;
                }
            }
            Field::Count(value, ..) => *value = text.parse().unwrap_or(*value),
        }
    });
    biome.set_shares(&shares, lost);
    Ok(biome.clamped())
}

/// The biome of a file of the content, or of an old one, which holds its name.
pub fn load(path: &Path) -> Result<Biome, String> {
    let old = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(OLD_EXTENSION));
    if old {
        let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
        return parse_old(&text);
    }
    let (mut biome, _) = decode(Reader::new(&text_file::read(path, VERSION)?))?;
    if let Some(name) = crate::content::name_of(path, SUFFIX) {
        biome.name = clean_name(name);
    }
    Ok(biome)
}

/// Writes the biome, over its file if it has one, whose comments stay.
pub fn save(biome: &Biome, path: &Path) -> io::Result<()> {
    text_file::save(path, &document(biome))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::biomes::biome::MAX_SCALE;

    fn read(text: &str) -> Result<(Biome, u8), String> {
        decode(Reader::new(&text_file::parse(text, VERSION)?))
    }

    fn model(name: &str, bits: u64) -> BiomeTree {
        BiomeTree::new(name, ModelId::from_bits(bits).unwrap())
    }

    /// What a biome writes reads back as the same biome.
    #[test]
    fn a_biome_comes_back_from_its_file() {
        let mut biome = Biome {
            name: "Mixed".into(),
            forest_density: 0.75,
            undergrowth_density: 1.5,
            ..Biome::default()
        };
        biome.grass.color = [0.1, 0.55, 0.3];
        biome.grass.density_percent = 240;
        biome.grass.skin.material = MaterialId::from_bits(0x1234);
        biome.grass.plants[0] = Some(Plant {
            share_percent: 25,
            skin: Skin {
                material: MaterialId::from_bits(0x5678),
                columns: 4,
                rows: 2,
            },
            ..Plant::new(PlantShape::Flower)
        });
        biome.grass.plants[1] = Some(Plant::new(PlantShape::Leaf));
        biome.trees.push(BiomeTree {
            scale_min: 0.5,
            scale_max: 3.0,
            density: 0.4,
            ..model("Rock", 0x00C0_FFEE)
        });
        biome.trees.push(model("Bush", 7));
        biome.undergrowth.push(BiomeTree {
            scale_min: 0.6,
            density: 0.7,
            ..model("Blueberry", 9)
        });
        let text = document(&biome).to_string();
        let (mut back, left_out) = read(&text).unwrap();
        back.name.clone_from(&biome.name);
        assert_eq!((back, left_out), (biome, 0), "{text}");
    }

    /// The trees of the tree editor of a file are left out, and the file says which they
    /// were. The models keep the part of the forest that they had.
    #[test]
    fn the_trees_of_a_file_are_left_out() {
        let text = "version = 1\n\
                    [[trees]]\nname = \"Pine\"\ntree = \"00000000000000a1\"\nheight_min = 9.0\nshare = 30\n\
                    [[trees]]\nname = \"Rock\"\nmodel = \"0000000000000007\"\nshare = 90\n\
                    [[trees]]\nname = \"Fir\"\nseed = 3\nshare = 80\n";
        let (biome, left_out) = read(text).unwrap();
        assert_eq!(left_out, 0b101);
        assert_eq!(biome.trees.len(), 1);
        assert_eq!(biome.trees[0].name, "Rock");
        assert_eq!(biome.trees[0].density, 0.45);
        let typo = "version = 1\n[[trees]]\nname = \"Rock\"\nmodel = \"0000000000000007\"\nscale_mon = 2\n";
        assert!(read(typo).is_err());
    }

    /// An old file that names two models and sets some of their numbers reads as that
    /// biome, with the defaults for what it leaves out and the ranges kept.
    #[test]
    fn a_short_file_reads_with_defaults() {
        let text = "rgbiome=1\nname=Test\ntree.0.name=Pine\ntree.0.share=60\n\
                    tree.1.name=A\ntree.1.model=7\ntree.1.share=30\n\
                    tree.2.name=B\ntree.2.model=8\ntree.2.scale_min=500\ngrass_density=50\n";
        let biome = parse_old(text).unwrap();
        assert_eq!(biome.name, "Test");
        assert_eq!(biome.trees.len(), 2);
        // Their shares, 30 and the 100 of one left out, as parts of the whole of the file.
        assert_eq!(biome.trees[0].density, 30.0 / 190.0);
        assert_eq!(biome.trees[1].density, 100.0 / 190.0);
        assert_eq!(biome.trees[1].size_range(), [MAX_SCALE, MAX_SCALE]);
        assert_eq!(biome.grass.density_percent, 50);
        assert!(parse_old("name=Test").is_err());
    }
}
