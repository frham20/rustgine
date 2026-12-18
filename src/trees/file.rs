//! `.rgtree`: the parameters of a tree as `key=value` lines of text, which grow
//! the same tree again, and the distances at which its levels of detail end. A file
//! from before they were kept gives the default ones.

use super::{
    lod::LodDistances,
    params::{ConiferParams, Field},
};
use std::{collections::HashMap, fs, io, path::Path};

pub const EXTENSION: &str = "rgtree";
const VERSION: u32 = 1;

/// What a `.rgtree` file keeps: the tree, and how far each of its levels is drawn.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Tree {
    pub params: ConiferParams,
    pub lod: LodDistances,
}

fn text(tree: &Tree) -> String {
    let mut out = format!("{EXTENSION}={VERSION}\n");
    let mut copy = *tree;
    let mut write = |key: &str, field: Field| {
        out += &match field {
            Field::Number(value, ..) => format!("{key}={value}\n"),
            Field::Count(value, ..) => format!("{key}={value}\n"),
        };
    };
    copy.params.visit(&mut write);
    copy.lod.visit(&mut write);
    out
}

/// A parameter that the file does not give, or gives as something other than a
/// number, is the one of the tree editor's default tree; a number out of its range comes
/// back to it.
fn parse(text: &str) -> Result<Tree, String> {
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
        _ => return Err("It is not a Rustgine tree.".into()),
    }
    let mut tree = Tree::default();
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
    tree.params.visit(&mut read);
    tree.lod.visit(&mut read);
    Ok(Tree {
        params: tree.params.clamped(),
        lod: tree.lod.clamped(),
    })
}

pub fn load(path: &Path) -> Result<Tree, String> {
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    parse(&text)
}

/// Writes beside the file first, so that a failure does not lose the old one.
pub fn save(tree: &Tree, path: &Path) -> io::Result<()> {
    let partial = path.with_extension("partial");
    fs::write(&partial, text(tree))?;
    fs::rename(&partial, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tree comes back from its file with its distances, and a file from before
    /// the distances were kept gives the default ones.
    #[test]
    fn a_tree_comes_back_with_its_distances() {
        let tree = Tree {
            params: ConiferParams::SPRUCE,
            lod: LodDistances {
                ends_m: [20.0, 60.0, 150.0, 1800.0],
            },
        };
        assert_eq!(parse(&text(&tree)).unwrap(), tree);
        let old: String = text(&tree)
            .lines()
            .filter(|line| !line.contains("_end_m"))
            .map(|line| format!("{line}\n"))
            .collect();
        let read = parse(&old).unwrap();
        assert_eq!(read.params, ConiferParams::SPRUCE);
        assert_eq!(read.lod, LodDistances::DEFAULT);
    }
}
