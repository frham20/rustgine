//! `.biome.toml`: a biome as text. It names each tree and each model of the library by its
//! identity, and holds only how the biome sows it. The name of the biome is that of its
//! file.
//!
//! ```toml
//! version = 1
//! forest_density = 1.0
//! grass_density = 100
//!
//! [[trees]]
//! name = "Pine"
//! tree = "5be0447ac1d2903f"
//! share = 60.0
//! height_min = 11.0
//!
//! [[trees]]
//! name = "Rock"
//! model = "9f3a61c2d07b4e18"
//! scale_min = 0.8
//! ```
//!
//! A value that the file lacks is that of the default biome, and a number out of its range
//! comes back into it.
//!
//! A conifer without a `tree` holds its parameters and distances itself, as the biomes
//! did before the trees had identities: the editor makes it a tree of the library.
//!
//! `.rgbiome`, the `key=value` lines that a biome was before, is still read.

use super::biome::{clean_name, Biome, BiomeTree, Source, TreeKind, MAX_TREES};
use crate::{
    ecs::id::{ModelId, TreeId},
    text_file::{self, Reader},
    trees::params::{ConiferParams, Field},
};
use std::{collections::HashMap, fs, io, path::Path};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table};

pub const SUFFIX: &str = ".biome.toml";
pub const OLD_EXTENSION: &str = "rgbiome";
const VERSION: u32 = 1;
/// The keys of the numbers of a conifer that a biome holds when it names its tree. The
/// others are those of the tree.
const SOWING: [&str; 3] = ["share", "height_min", "height_max"];

/// The key of a number of a tree, `tree.N.key`, as the tree and the key.
fn of_tree(key: &str) -> Option<(usize, &str)> {
    let (at, key) = key.strip_prefix("tree.")?.split_once('.')?;
    Some((at.parse().ok()?, key))
}

/// The tree of the library that an entry names.
fn reference(tree: &BiomeTree) -> Option<TreeId> {
    match tree.kind {
        TreeKind::Conifer { source, .. } => source.id(),
        TreeKind::Model { .. } => None,
    }
}

/// Whether the file of a biome holds the number `key` of an entry.
fn held(reference: Option<TreeId>, key: &str) -> bool {
    reference.is_none() || SOWING.contains(&key)
}

/// A biome as the keys of a text: those of its own file, and of the biome of a map.
pub fn document(biome: &Biome) -> DocumentMut {
    let mut out = text_file::new(VERSION);
    let mut trees: Vec<Table> = biome
        .trees
        .iter()
        .map(|tree| {
            let mut table = Table::new();
            table["name"] = text_file::text(&tree.name);
            if let Some(id) = tree.model_id() {
                table["model"] = text_file::identity(id.bits());
            }
            if let Some(id) = reference(tree) {
                table["tree"] = text_file::identity(id.bits());
            }
            table
        })
        .collect();
    let mut copy = biome.clone();
    let references: Vec<_> = biome.trees.iter().map(reference).collect();
    let mut write = |key: &str, field: Field| match of_tree(key) {
        Some((at, key)) if held(references[at], key) => trees[at][key] = text_file::field(&field),
        Some(_) => {}
        None => out[key] = text_file::field(&field),
    };
    copy.visit(&mut write);
    copy.visit_lod(&mut write);
    let trees: ArrayOfTables = trees.into_iter().collect();
    out["trees"] = Item::ArrayOfTables(trees);
    out
}

/// The biome of the keys that `file` reads, without its name.
pub fn decode(mut file: Reader) -> Result<Biome, String> {
    let mut tables = file.tables("trees")?;
    if tables.len() > MAX_TREES {
        return Err(format!("It has more than {MAX_TREES} trees."));
    }
    let mut biome = Biome::default();
    for table in &mut tables {
        let name = table
            .text("name")?
            .ok_or_else(|| table.wrong("name", "there"))?;
        let name = clean_name(name);
        let tree = match table.identity("model")?.and_then(ModelId::from_bits) {
            Some(id) => BiomeTree::model(&name, id),
            None => {
                let mut tree = BiomeTree::new(&name, ConiferParams::default());
                if let TreeKind::Conifer { source, .. } = &mut tree.kind {
                    if let Some(id) = table.identity("tree")?.and_then(TreeId::from_bits) {
                        *source = Source::Library(id);
                    }
                }
                tree
            }
        };
        biome.trees.push(tree);
    }
    let references: Vec<_> = biome.trees.iter().map(reference).collect();
    let mut failed = Ok(());
    let mut read = |key: &str, field: Field| {
        failed = std::mem::replace(&mut failed, Ok(())).and_then(|()| match of_tree(key) {
            Some((at, key)) if held(references[at], key) => tables[at].field(key, field),
            Some(_) => Ok(()),
            None => file.field(key, field),
        });
    };
    biome.visit(&mut read);
    biome.visit_lod(&mut read);
    failed?;
    for table in tables {
        table.finish()?;
    }
    file.finish()?;
    Ok(biome.clamped())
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
    biome.trees = (0..MAX_TREES)
        .map_while(|i| Some((i, lines.get(format!("tree.{i}.name").as_str())?)))
        .map(|(i, name)| {
            let name = clean_name(name);
            let model = lines
                .get(format!("tree.{i}.model").as_str())
                .and_then(|bits| u64::from_str_radix(bits, 16).ok())
                .and_then(ModelId::from_bits);
            match model {
                Some(id) => BiomeTree::model(&name, id),
                None => BiomeTree::new(&name, ConiferParams::default()),
            }
        })
        .collect();
    let mut read = |key: &str, field: Field| {
        let Some(text) = lines.get(key) else { return };
        match field {
            Field::Number(value, ..) => {
                if let Some(read) = text.parse::<f32>().ok().filter(|read| read.is_finite()) {
                    *value = read;
                }
            }
            Field::Count(value, ..) => *value = text.parse().unwrap_or(*value),
        }
    };
    biome.visit(&mut read);
    biome.visit_lod(&mut read);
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
    let mut biome = decode(Reader::new(&text_file::read(path, VERSION)?))?;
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
    use crate::trees::lod::LodDistances;

    /// What a biome writes reads back as the same biome.
    #[test]
    fn a_biome_comes_back_from_its_file() {
        let mut biome = Biome {
            name: "Mixed".into(),
            forest_density: 0.75,
            ..Biome::default()
        };
        biome.trees.push(BiomeTree::new(
            "Pine",
            crate::trees::params::ConiferParams::PINE,
        ));
        biome.grass.color = [0.1, 0.55, 0.3];
        biome.grass.density_percent = 240;
        biome.trees.push(BiomeTree {
            name: "Spruce".into(),
            kind: TreeKind::Conifer {
                source: Source::Own,
                params: crate::trees::params::ConiferParams::SPRUCE,
                lod: crate::trees::lod::LodDistances {
                    ends_m: [30.0, 80.0, 200.0, 1800.0],
                },
                height_min_m: 9.0,
                height_max_m: 33.3,
            },
            share: 12.5,
        });
        biome.trees.push(BiomeTree {
            name: "Rock".into(),
            kind: TreeKind::Model {
                id: ModelId::from_bits(0x00C0_FFEE).unwrap(),
                scale_min: 0.5,
                scale_max: 3.0,
            },
            share: 40.0,
        });
        let text = document(&biome).to_string();
        let mut read = decode(Reader::new(&text_file::parse(&text, VERSION).unwrap())).unwrap();
        read.name.clone_from(&biome.name);
        assert_eq!(read, biome, "{text}");
    }

    /// A tree of the library is only named: its shape and distances are not written,
    /// and a file that gives both is refused.
    #[test]
    fn a_referenced_tree_is_only_named() {
        let mut biome = Biome::default();
        let mut tree = BiomeTree::new("Spruce", ConiferParams::default());
        if let TreeKind::Conifer {
            source,
            height_max_m,
            ..
        } = &mut tree.kind
        {
            *source = Source::Library(TreeId::random());
            *height_max_m = 19.5;
        }
        biome.trees.push(tree);
        let text = document(&biome).to_string();
        assert!(!text.contains("seed") && !text.contains("lod0"), "{text}");
        let mut read = decode(Reader::new(&text_file::parse(&text, VERSION).unwrap())).unwrap();
        read.name.clone_from(&biome.name);
        assert_eq!(read, biome, "{text}");
        let both = format!("{text}seed = 3\n");
        assert!(decode(Reader::new(&text_file::parse(&both, VERSION).unwrap())).is_err());
    }

    /// An old file that names two trees and sets some of their numbers reads as that
    /// biome, with the defaults for what it leaves out and the ranges kept.
    #[test]
    fn a_short_file_reads_with_defaults() {
        let text = "rgbiome=1\nname=Test\ntree.0.name=A\ntree.0.share=30\n\
                    tree.1.name=B\ntree.1.height_min=500\ngrass_density=50\n";
        let biome = parse_old(text).unwrap();
        assert_eq!(biome.name, "Test");
        assert_eq!(biome.trees.len(), 2);
        assert_eq!(biome.trees[0].share, 30.0);
        assert_eq!(biome.trees[1].share, 100.0);
        assert_eq!(biome.trees[1].size_range(), [60.0, 60.0]);
        // A file from before the distances could be set has the default ones.
        assert!(biome
            .trees
            .iter()
            .all(|tree| tree.lod() == LodDistances::DEFAULT));
        assert_eq!(biome.grass.density_percent, 50);
        assert!(parse_old("name=Test").is_err());
    }
}
