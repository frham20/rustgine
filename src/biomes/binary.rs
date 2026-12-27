//! The biome as the `.rgterrain` file keeps it: words of four bytes, so that the
//! checksum of the file can read it. In order:
//!
//! - a `u32` count of trees;
//! - the name of the biome, then the name of each tree, each as a `u32` length
//!   in bytes followed by the UTF-8 bytes, padded with zeros to a whole word;
//! - with the file's `MODELS` flag, the identity of the model of each tree as a
//!   `u64`, or 0 for a tree of the tree editor. Without the flag all are those;
//! - the numbers of `Biome::visit`, in its order, one word each (`f32`, or
//!   `u32` for a count). A tree of the tree editor has its density, its two
//!   heights and its `CONIFER_PARAMS` parameters where a model has its density
//!   and its two scales;
//! - with the file's `LODS` flag, after them, four distances of each tree of the
//!   tree editor.
//!
//! Biomes no longer grow the trees of the tree editor: theirs are read past and
//! left out.
//!
//! The length depends on the count of trees, and the section ends where the
//! file's checksum begins.

use super::biome::{clean_name, Biome, BiomeTree, MAX_NAME_BYTES, MAX_TREES};
use crate::{ecs::id::ModelId, trees::params::Field};

/// The parameters that a tree of the tree editor had in this file, a word each.
pub const CONIFER_PARAMS: usize = 20;
/// The distances of the levels of detail that it had, with the `LODS` flag.
const CONIFER_DISTANCES: usize = 4;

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

/// The section of `biome`.
pub fn encode(biome: &Biome) -> Vec<u8> {
    let mut copy = biome.clone();
    let mut bytes = Vec::new();
    bytes.extend((copy.trees.len() as u32).to_le_bytes());
    push_name(&mut bytes, &copy.name);
    for tree in &copy.trees {
        push_name(&mut bytes, &tree.name);
    }
    for tree in &copy.trees {
        bytes.extend(tree.model.bits().to_le_bytes());
    }
    copy.visit(&mut |_, field| match field {
        Field::Number(value, ..) => bytes.extend(value.to_le_bytes()),
        Field::Count(value, ..) => bytes.extend(value.to_le_bytes()),
    });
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

    fn number(&mut self) -> Result<f32, String> {
        let value = f32::from_le_bytes(self.word()?);
        if value.is_finite() {
            Ok(value)
        } else {
            Err("the biome of the file has a value that is not a number".into())
        }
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

/// The biome of a section, and a bit for each tree of it that was left out, the first in
/// the lowest bit.
pub fn decode(bytes: &[u8], lods: bool, models: bool) -> Result<(Biome, u8), String> {
    let mut reader = Reader { bytes, at: 0 };
    let count = u32::from_le_bytes(reader.word()?) as usize;
    if count > MAX_TREES {
        return Err("the biome of the file has too many trees".into());
    }
    let mut biome = Biome {
        name: reader.name()?,
        ..Biome::default()
    };
    let names = (0..count)
        .map(|_| reader.name())
        .collect::<Result<Vec<_>, _>>()?;
    let mut ids = vec![None; count];
    if models {
        for id in &mut ids {
            let mut bits = [0; 8];
            bits[..4].copy_from_slice(&reader.word()?);
            bits[4..].copy_from_slice(&reader.word()?);
            *id = ModelId::from_bits(u64::from_le_bytes(bits));
        }
    }
    // The numbers of the biome itself, which has no tree yet.
    let mut short = Ok(());
    biome.visit(&mut |_, field| {
        let read = match field {
            Field::Number(value, ..) => reader.number().map(|read| *value = read),
            Field::Count(value, ..) => reader.word().map(|word| *value = u32::from_le_bytes(word)),
        };
        short = std::mem::replace(&mut short, Ok(())).and(read);
    });
    short?;
    // The word of the density of a tree is its share: the files with this section are of
    // before each tree had a density.
    let (mut shares, mut lost, mut left_out) = (Vec::new(), 0.0, 0);
    for (at, (name, id)) in names.into_iter().zip(&ids).enumerate() {
        let share = reader.number()?;
        match *id {
            Some(id) => {
                biome.trees.push(BiomeTree {
                    scale_min: reader.number()?,
                    scale_max: reader.number()?,
                    ..BiomeTree::new(&name, id)
                });
                shares.push(share);
            }
            None => {
                // Its two heights and its parameters.
                for _ in 0..2 + CONIFER_PARAMS {
                    reader.word()?;
                }
                left_out |= 1 << at;
                lost += share.max(0.0);
            }
        }
    }
    if lods {
        let conifers = ids.iter().filter(|id| id.is_none()).count();
        for _ in 0..conifers * CONIFER_DISTANCES {
            reader.word()?;
        }
    }
    if reader.at != bytes.len() {
        return Err("the biome of the file has the wrong length".into());
    }
    biome.set_shares(&shares, lost);
    Ok((biome.clamped(), left_out))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(encode(&biome).len() > MIN_BYTES);
        // Densities that add up to 1 are their own shares.
        let rock = ModelId::from_bits(0x9F3A_61C2_D07B_4E18).unwrap();
        for (name, density) in [("Rock", 0.75), ("Bush", 0.25)] {
            biome.trees.push(BiomeTree {
                density,
                ..BiomeTree::new(name, rock)
            });
        }
        let bytes = encode(&biome);
        assert_eq!(decode(&bytes, false, true), Ok((biome, 0)));
        assert!(decode(&bytes[..bytes.len() - 4], false, true).is_err());
        assert!(decode(&[bytes.as_slice(), &[0; 4]].concat(), false, true).is_err());
    }

    /// The trees of the tree editor of a section are read past, with their distances.
    #[test]
    fn the_trees_of_a_section_are_left_out() {
        let mut bytes = Vec::new();
        bytes.extend(1u32.to_le_bytes());
        push_name(&mut bytes, "Old");
        push_name(&mut bytes, "Pine");
        // The densities of the forest and of the grass, its height and its colour.
        for word in [1.0f32.to_bits(), 100, 100, 0, 0, 0] {
            bytes.extend(word.to_le_bytes());
        }
        bytes.extend(vec![0; 4 * (3 + CONIFER_PARAMS + CONIFER_DISTANCES)]);
        let (biome, left_out) = decode(&bytes, true, false).unwrap();
        assert!(biome.trees.is_empty() && left_out == 1);
    }
}
