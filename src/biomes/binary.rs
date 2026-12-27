//! The biome as the `.rgterrain` file keeps it: words of four bytes, so that the
//! checksum of the file can read it. In order:
//!
//! - a `u32` count of trees;
//! - the name of the biome, then the name of each tree, each as a `u32` length
//!   in bytes followed by the UTF-8 bytes, padded with zeros to a whole word;
//! - with the file's `MODELS` flag, the identity of the model of each tree as a
//!   `u64`, or 0 for a conifer. Without the flag all are conifers;
//! - the numbers of `Biome::visit`, in its order, one word each (`f32`, or
//!   `u32` for a count);
//! - with the file's `LODS` flag, after them, the four distances at which the
//!   levels of each conifer end (`trees::lod`), as `f32`, tree after tree.
//!   Without the flag they have the default distances.
//!
//! The length depends on the count of trees, and the section ends where the
//! file's checksum begins.

use super::biome::{clean_name, Biome, BiomeTree, MAX_NAME_BYTES, MAX_TREES};
use crate::{
    ecs::id::ModelId,
    trees::{
        lod::LodDistances,
        params::{ConiferParams, Field},
    },
};

/// The shortest section: the count, the empty name and the numbers of a biome
/// without trees.
pub const MIN_BYTES: usize = 4 + 4 + 4 * 6;
/// The longest section, which bounds what a file can make the loader allocate.
pub const MAX_BYTES: usize = 4096 + (4 * 4 + 8) * MAX_TREES;

fn push_name(bytes: &mut Vec<u8>, name: &str) {
    bytes.extend((name.len() as u32).to_le_bytes());
    bytes.extend(name.as_bytes());
    bytes.resize(bytes.len().next_multiple_of(4), 0);
}

/// Whether a biome has distances that the file has to keep: those that are not the
/// default's.
pub fn has_lods(biome: &Biome) -> bool {
    biome
        .trees
        .iter()
        .any(|tree| tree.lod() != LodDistances::DEFAULT)
}

/// Whether a biome has models, which the file has to name.
pub fn has_models(biome: &Biome) -> bool {
    biome.models().next().is_some()
}

/// The section of `biome`, with the distances of its conifers if `lods` and the models
/// of its trees if `models`.
pub fn encode(biome: &Biome, lods: bool, models: bool) -> Vec<u8> {
    let mut copy = biome.clone();
    let mut bytes = Vec::new();
    bytes.extend((copy.trees.len() as u32).to_le_bytes());
    push_name(&mut bytes, &copy.name);
    for tree in &copy.trees {
        push_name(&mut bytes, &tree.name);
    }
    if models {
        for tree in &copy.trees {
            let bits = tree.model_id().map_or(0, ModelId::bits);
            bytes.extend(bits.to_le_bytes());
        }
    }
    copy.visit(&mut |_, field| match field {
        Field::Number(value, ..) => bytes.extend(value.to_le_bytes()),
        Field::Count(value, ..) => bytes.extend(value.to_le_bytes()),
    });
    if lods {
        copy.visit_lod(&mut |_, field| {
            if let Field::Number(value, ..) = field {
                bytes.extend(value.to_le_bytes());
            }
        });
    }
    bytes
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn word(&mut self) -> Result<[u8; 4], String> {
        let word = self
            .bytes
            .get(self.at..self.at + 4)
            .and_then(|word| <[u8; 4]>::try_from(word).ok())
            .ok_or("the biome of the file is cut short")?;
        self.at += 4;
        Ok(word)
    }

    fn name(&mut self) -> Result<String, String> {
        let length = u32::from_le_bytes(self.word()?) as usize;
        let padded = length.next_multiple_of(4);
        if length > MAX_NAME_BYTES {
            return Err("a name in the biome of the file is too long".into());
        }
        let bytes = self
            .bytes
            .get(self.at..self.at + padded)
            .ok_or("the biome of the file is cut short")?;
        self.at += padded;
        let name = std::str::from_utf8(&bytes[..length])
            .map_err(|_| "a name in the biome of the file is not text")?;
        Ok(clean_name(name))
    }
}

pub fn decode(bytes: &[u8], lods: bool, models: bool) -> Result<Biome, String> {
    let mut reader = Reader { bytes, at: 0 };
    let count = u32::from_le_bytes(reader.word()?) as usize;
    if count > MAX_TREES {
        return Err("the biome of the file has too many trees".into());
    }
    let mut biome = Biome {
        name: reader.name()?,
        ..Biome::default()
    };
    for _ in 0..count {
        biome
            .trees
            .push(BiomeTree::new(&reader.name()?, ConiferParams::default()));
    }
    if models {
        for tree in &mut biome.trees {
            let mut bits = [0; 8];
            bits[..4].copy_from_slice(&reader.word()?);
            bits[4..].copy_from_slice(&reader.word()?);
            if let Some(id) = ModelId::from_bits(u64::from_le_bytes(bits)) {
                *tree = BiomeTree::model(&tree.name, id);
            }
        }
    }
    let mut short = false;
    let mut finite = true;
    biome.visit(&mut |_, field| {
        let word = reader.word().unwrap_or_else(|_| {
            short = true;
            [0; 4]
        });
        match field {
            Field::Number(value, ..) => {
                *value = f32::from_le_bytes(word);
                finite &= value.is_finite();
            }
            Field::Count(value, ..) => *value = u32::from_le_bytes(word),
        }
    });
    if lods {
        biome.visit_lod(&mut |_, field| {
            let word = reader.word().unwrap_or_else(|_| {
                short = true;
                [0; 4]
            });
            if let Field::Number(value, ..) = field {
                *value = f32::from_le_bytes(word);
                finite &= value.is_finite();
            }
        });
    }
    if short || reader.at != bytes.len() {
        return Err("the biome of the file has the wrong length".into());
    }
    if !finite {
        return Err("the biome of the file has a value that is not a number".into());
    }
    // The word of the density of a tree is its share: the files with this section are of
    // before each tree had a density.
    let shares: Vec<f32> = biome.trees.iter().map(|tree| tree.density).collect();
    biome.set_shares(&shares);
    Ok(biome.clamped())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::biomes::biome::{Source, TreeKind};

    /// A biome comes back from its words, and a section of the wrong length is
    /// refused.
    #[test]
    fn a_biome_comes_back_from_its_words() {
        let mut biome = Biome {
            name: "Tést".into(),
            forest_density: 0.5,
            ..Biome::default()
        };
        biome.grass.density_percent = 250;
        // Densities that add up to 1 are their own shares.
        biome.trees.push(BiomeTree {
            density: 0.75,
            ..BiomeTree::new("Pine", ConiferParams::PINE)
        });
        biome.trees.push(BiomeTree {
            name: "Spruce".into(),
            kind: TreeKind::Conifer {
                source: Source::Own,
                params: ConiferParams::SPRUCE,
                lod: LodDistances {
                    ends_m: [20.0, 60.0, 120.0, 900.0],
                },
                height_min_m: 14.0,
                height_max_m: 30.0,
            },
            density: 0.25,
        });
        assert!(has_lods(&biome) && !has_models(&biome));
        let bytes = encode(&biome, true, false);
        assert_eq!(decode(&bytes, true, false), Ok(biome.clone()));
        assert!(decode(&bytes[..bytes.len() - 4], true, false).is_err());
        assert!(decode(&[bytes.as_slice(), &[0; 4]].concat(), true, false).is_err());
        // Without the distances in the section, the trees have the default ones.
        let plain = encode(&biome, false, false);
        assert_eq!(plain.len() + 4 * 4 * 2, bytes.len());
        let read = decode(&plain, false, false).unwrap();
        assert!(read
            .trees
            .iter()
            .all(|tree| tree.lod() == LodDistances::DEFAULT));
        assert!(!has_lods(&read));
        assert!(decode(&plain, true, false).is_err());
        assert!(encode(&Biome::default(), false, false).len() > MIN_BYTES);
        // A model is kept by its identity, between conifers.
        let rock = ModelId::from_bits(0x9F3A_61C2_D07B_4E18).unwrap();
        biome.trees[0].density = 0.5;
        biome.trees.insert(1, BiomeTree::model("Rock", rock));
        assert!(has_models(&biome));
        let bytes = encode(&biome, true, true);
        assert_eq!(decode(&bytes, true, true), Ok(biome));
    }
}
