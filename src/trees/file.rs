//! `.tree.toml`: the parameters of a tree, which grow the same tree again, and the
//! materials of the library that it wears. A value that the file lacks is that of the
//! default tree, and one out of its range comes back into it.

use super::params::{ConiferParams, Field};
use crate::{
    ecs::id::MaterialId,
    text_file::{self, Reader},
};
use std::{io, path::Path};
use toml_edit::DocumentMut;

pub const SUFFIX: &str = ".tree.toml";
const VERSION: u32 = 1;
/// The keys of the materials of the trunk and of the branches, absent without one.
const MATERIAL_KEYS: [&str; 2] = ["trunk_material", "branch_material"];
/// The keys of files of when the map grew the trees: the identity that biomes named one
/// by, and how far each level of detail was drawn. They are dropped when it is saved.
const DROPPED_KEYS: [&str; 5] = [
    "id",
    "lod0_end_m",
    "lod1_end_m",
    "lod2_end_m",
    "billboard_end_m",
];

fn document(tree: &ConiferParams) -> DocumentMut {
    let mut out = text_file::new(VERSION);
    let mut copy = *tree;
    copy.visit(&mut |key, field| out[key] = text_file::field(&field));
    for (key, material) in MATERIAL_KEYS.into_iter().zip(tree.materials()) {
        if let Some(material) = material {
            out[key] = text_file::identity(material.bits());
        }
    }
    out
}

fn decode(document: &DocumentMut) -> Result<ConiferParams, String> {
    let mut file = Reader::new(document);
    let mut tree = ConiferParams::default();
    let mut failed = Ok(());
    let mut read = |key: &str, field: Field| {
        failed = std::mem::replace(&mut failed, Ok(())).and_then(|()| file.field(key, field));
    };
    tree.visit(&mut read);
    failed?;
    let [trunk, branch] = MATERIAL_KEYS;
    tree.trunk_material = file.identity(trunk)?.and_then(MaterialId::from_bits);
    tree.branch_material = file.identity(branch)?.and_then(MaterialId::from_bits);
    for key in DROPPED_KEYS {
        file.skip(key);
    }
    file.finish()?;
    Ok(tree.clamped())
}

pub fn load(path: &Path) -> Result<ConiferParams, String> {
    decode(&text_file::read(path, VERSION)?)
}

/// Writes the tree, over its file if it has one, whose comments stay.
pub fn save(tree: &ConiferParams, path: &Path) -> io::Result<()> {
    text_file::save(path, &document(tree))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<ConiferParams, String> {
        decode(&text_file::parse(text, VERSION)?)
    }

    /// A tree comes back from its file, and a file of when the map grew the trees still
    /// reads.
    #[test]
    fn a_tree_comes_back_from_its_file() {
        let tree = ConiferParams {
            branch_material: MaterialId::from_bits(5),
            ..ConiferParams::SPRUCE
        };
        let text = document(&tree).to_string();
        assert_eq!(read(&text), Ok(tree));
        let old = format!("{text}id = \"00000000000000a1\"\nlod0_end_m = 45.0\n");
        assert_eq!(read(&old), Ok(tree));
        assert!(read(&format!("{text}sead = 3\n")).is_err());
    }
}
