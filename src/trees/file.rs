//! `.tree.toml`: the parameters of a tree, which grow the same tree again, and the
//! distances at which its levels of detail end. A value that the file lacks is that of the
//! default tree, and one out of its range comes back into it.
//!
//! `.rgtree`, the `key=value` lines that a tree was before, is still read to bring the old
//! libraries into the content folder.

use super::{
    lod::LodDistances,
    params::{ConiferParams, Field},
};
use crate::text_file::{self, Reader};
use std::{collections::HashMap, fs, io, path::Path};
use toml_edit::DocumentMut;

pub const SUFFIX: &str = ".tree.toml";
pub const OLD_EXTENSION: &str = "rgtree";
const VERSION: u32 = 1;

/// What the file of a tree keeps: the tree, and how far each of its levels is drawn.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Tree {
    pub params: ConiferParams,
    pub lod: LodDistances,
}

/// A parameter that the file does not give, or gives as something other than a
/// number, is the one of the tree editor's default tree; a number out of its range comes
/// back to it.
fn parse_old(text: &str) -> Result<Tree, String> {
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

fn document(tree: &Tree) -> DocumentMut {
    let mut out = text_file::new(VERSION);
    let mut copy = *tree;
    let mut write = |key: &str, field: Field| out[key] = text_file::field(&field);
    copy.params.visit(&mut write);
    copy.lod.visit(&mut write);
    out
}

fn decode(document: &DocumentMut) -> Result<Tree, String> {
    let mut file = Reader::new(document);
    let mut tree = Tree::default();
    let mut failed = Ok(());
    let mut read = |key: &str, field: Field| {
        failed = std::mem::replace(&mut failed, Ok(())).and_then(|()| file.field(key, field));
    };
    tree.params.visit(&mut read);
    tree.lod.visit(&mut read);
    failed?;
    file.finish()?;
    tree.params = tree.params.clamped();
    tree.lod = tree.lod.clamped();
    Ok(tree)
}

pub fn load(path: &Path) -> Result<Tree, String> {
    decode(&text_file::read(path, VERSION)?)
}

/// Writes the tree, over its file if it has one, whose comments stay.
pub fn save(tree: &Tree, path: &Path) -> io::Result<()> {
    text_file::save(path, &document(tree))
}

pub fn load_old(path: &Path) -> Result<Tree, String> {
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    parse_old(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tree comes back from its file with its distances, and an old file without
    /// them gives the default ones.
    #[test]
    fn a_tree_comes_back_with_its_distances() {
        let tree = Tree {
            params: ConiferParams::SPRUCE,
            lod: LodDistances {
                ends_m: [20.0, 60.0, 150.0, 1800.0],
            },
        };
        let text = document(&tree).to_string();
        assert_eq!(
            decode(&text_file::parse(&text, VERSION).unwrap()).unwrap(),
            tree
        );
        let old = parse_old("rgtree=1\nseed=7\n").unwrap();
        assert_eq!(old.params.seed, 7);
        assert_eq!(old.lod, LodDistances::DEFAULT);
    }
}
