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
//! ```
//!
//! The trees are `tree.0.` upwards, as many as have a name. A key that the file
//! lacks, or gives as something other than a number, keeps the value of the
//! default biome (the Pine, for the parameters of a tree); a number out of its
//! range comes back into it.

use super::biome::{clean_name, Biome, BiomeTree, MAX_TREES};
use crate::trees::params::Field;
use std::{collections::HashMap, fs, path::Path};

pub const EXTENSION: &str = "rgbiome";
const VERSION: u32 = 1;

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
        .map(|name| BiomeTree {
            name: clean_name(name),
            ..BiomeTree::default()
        })
        .collect();
    biome.visit(&mut |key, field| {
        let Some(text) = lines.get(key) else { return };
        match field {
            Field::Number(value, ..) => {
                if let Some(read) = text.parse::<f32>().ok().filter(|read| read.is_finite()) {
                    *value = read;
                }
            }
            Field::Count(value, ..) => *value = text.parse().unwrap_or(*value),
        }
    });
    Ok(biome.clamped())
}

pub fn load(path: &Path) -> Result<Biome, String> {
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    parse(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file that names two trees and sets some of their numbers reads as that
    /// biome, with the Pine for what it leaves out and the ranges kept.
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
        assert_eq!(biome.grass.density_percent, 50);
        assert!(parse("name=Test").is_err());
    }
}
