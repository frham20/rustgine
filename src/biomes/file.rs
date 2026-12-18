//! `.rgbiome`: a biome as `key=value` lines of text, like `.rgtree`. It holds the
//! whole parameters of each tree, not a name to look up, so it does not depend on
//! the library of the machine that reads it.
//!
//! ```text
//! rgbiome=1
//! name=Alpine forest
//! forest_density=1
//! grass_density=100
//! tree.0.name=Pine
//! tree.0.share=60
//! tree.0.height_min=11
//! tree.0.lod0_end_m=45
//! ```
//!
//! The trees are `tree.0.` upwards, as many as have a name. A key that the file
//! lacks, or gives as something other than a number, keeps the value of the
//! default biome (for a tree, the default parameters of the tree editor); a
//! number out of its range comes back into it. The distances at which a tree's levels of detail end
//! (`tree.0.lod0_end_m` to `billboard_end_m`) are the default's in a file from
//! before they could be set.

use super::biome::{clean_name, Biome, BiomeTree, MAX_TREES};
use crate::trees::params::{ConiferParams, Field};
use std::{collections::HashMap, fs, io, path::Path};

pub const EXTENSION: &str = "rgbiome";
const VERSION: u32 = 1;

/// The file of `biome`: the version, the names, then every number of
/// `Biome::visit`. The text of a number reads back as the same number.
fn text(biome: &Biome) -> String {
    let mut out = format!("{EXTENSION}={VERSION}\nname={}\n", biome.name);
    for (i, tree) in biome.trees.iter().enumerate() {
        out += &format!("tree.{i}.name={}\n", tree.name);
    }
    let mut copy = biome.clone();
    let mut write = |key: &str, field: Field| {
        out += &match field {
            Field::Number(value, ..) => format!("{key}={value}\n"),
            Field::Count(value, ..) => format!("{key}={value}\n"),
        };
    };
    copy.visit(&mut write);
    copy.visit_lod(&mut write);
    out
}

pub fn parse(text: &str) -> Result<Biome, String> {
    let lines: HashMap<&str, &str> = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect();
    match lines.get(EXTENSION).map(|version| version.parse::<u32>()) {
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
        .map_while(|i| lines.get(format!("tree.{i}.name").as_str()))
        .map(|name| BiomeTree::new(&clean_name(name), ConiferParams::default()))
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

pub fn load(path: &Path) -> Result<Biome, String> {
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    parse(&text)
}

/// Writes beside the file first, so that a failure does not lose the old one.
pub fn save(biome: &Biome, path: &Path) -> io::Result<()> {
    let partial = path.with_extension("partial");
    fs::write(&partial, text(biome))?;
    fs::rename(&partial, path)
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
            params: crate::trees::params::ConiferParams::SPRUCE,
            lod: crate::trees::lod::LodDistances {
                ends_m: [30.0, 80.0, 200.0, 1800.0],
            },
            share: 12.5,
            height_min_m: 9.0,
            height_max_m: 33.3,
        });
        assert_eq!(parse(&text(&biome)).unwrap(), biome);
    }

    /// A file that names two trees and sets some of their numbers reads as that
    /// biome, with the defaults for what it leaves out and the ranges kept.
    #[test]
    fn a_short_file_reads_with_defaults() {
        let text = "rgbiome=1\nname=Test\ntree.0.name=A\ntree.0.share=30\n\
                    tree.1.name=B\ntree.1.height_min=500\ngrass_density=50\n";
        let biome = parse(text).unwrap();
        assert_eq!(biome.name, "Test");
        assert_eq!(biome.trees.len(), 2);
        assert_eq!(biome.trees[0].share, 30.0);
        assert_eq!(biome.trees[1].share, 100.0);
        assert_eq!(biome.trees[1].height_min_m, 60.0);
        assert_eq!(biome.trees[1].height_max_m, 60.0);
        // A file from before the distances could be set has the default ones.
        assert!(biome
            .trees
            .iter()
            .all(|tree| tree.lod == LodDistances::DEFAULT));
        assert_eq!(biome.grass.density_percent, 50);
        assert!(parse("name=Test").is_err());
    }
}
