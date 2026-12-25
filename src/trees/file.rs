//! `.tree.toml`: the parameters of a tree, which grow the same tree again, and the
//! distances at which its levels of detail end. A value that the file lacks is that of the
//! default tree, and one out of its range comes back into it.
//!
//! The `id` of a file tells its tree apart from every other: biomes and maps refer to a
//! tree by it. It belongs to the file, not to the parameters, so a copy gets its own.
//!
//! `.rgtree`, the `key=value` lines that a tree was before, is still read to bring the old
//! libraries into the content folder.

use super::{
    lod::LodDistances,
    params::{ConiferParams, Field},
};
use crate::{
    ecs::id::TreeId,
    text_file::{self, Reader},
};
use std::{collections::HashMap, fs, io, path::Path};
use toml_edit::DocumentMut;

pub const SUFFIX: &str = ".tree.toml";
pub const OLD_EXTENSION: &str = "rgtree";
const VERSION: u32 = 1;
const ID_KEY: &str = "id";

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

fn document(tree: &Tree, id: TreeId) -> DocumentMut {
    let mut out = text_file::new(VERSION);
    out[ID_KEY] = text_file::identity(id.bits());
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
    file.identity(ID_KEY)?;
    file.finish()?;
    tree.params = tree.params.clamped();
    tree.lod = tree.lod.clamped();
    Ok(tree)
}

pub fn load(path: &Path) -> Result<Tree, String> {
    decode(&text_file::read(path, VERSION)?)
}

/// The identity that the file of a tree has, if it reads and has one.
fn id(path: &Path) -> Option<TreeId> {
    let document = text_file::read(path, VERSION).ok()?;
    let bits = Reader::new(&document).identity(ID_KEY).ok()??;
    TreeId::from_bits(bits)
}

/// The identity of the tree of a file that reads. One that has none, or that of another
/// file (`taken`), which it is then a copy of, gets a new one.
pub fn identify(path: &Path, taken: impl Fn(TreeId) -> bool) -> Option<TreeId> {
    if let Some(id) = id(path).filter(|&id| !taken(id)) {
        return Some(id);
    }
    let tree = load(path).ok()?;
    let id = TreeId::random();
    text_file::save(path, &document(&tree, id)).ok()?;
    Some(id)
}

/// Writes the tree, over its file if it has one, whose comments and identity stay.
pub fn save(tree: &Tree, path: &Path) -> io::Result<()> {
    let id = id(path).unwrap_or_else(TreeId::random);
    text_file::save(path, &document(tree, id))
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
        let text = document(&tree, TreeId::random()).to_string();
        assert_eq!(
            decode(&text_file::parse(&text, VERSION).unwrap()).unwrap(),
            tree
        );
        let old = parse_old("rgtree=1\nseed=7\n").unwrap();
        assert_eq!(old.params.seed, 7);
        assert_eq!(old.lod, LodDistances::DEFAULT);
    }

    /// A file keeps the identity that it has when it is written again, and one without
    /// an identity gets one.
    #[test]
    fn a_tree_file_keeps_its_identity() {
        let path = std::env::temp_dir().join(format!("rustgine-id-{}.toml", std::process::id()));
        fs::write(&path, "# Mine.\nversion = 1\nseed = 7\n").unwrap();
        let first = identify(&path, |_| false).unwrap();
        save(&Tree::default(), &path).unwrap();
        assert_eq!(identify(&path, |_| false), Some(first));
        // A copy of the file has its identity, and gets one of its own.
        assert_ne!(identify(&path, |id| id == first), Some(first));
        assert!(fs::read_to_string(&path).unwrap().starts_with("# Mine."));
        fs::remove_file(path).unwrap();
    }
}
