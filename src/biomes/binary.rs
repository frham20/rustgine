//! The biome as the `.rgterrain` file keeps it: words of four bytes, so that the
//! checksum of the file can read it. In order:
//!
//! - a `u32` count of trees;
//! - the name of the biome, then the name of each tree, each as a `u32` length
//!   in bytes followed by the UTF-8 bytes, padded with zeros to a whole word;
//! - the numbers of `Biome::visit`, in its order, one word each (`f32`, or
//!   `u32` for a count).
//!
//! The length depends on the count of trees, and the section ends where the
//! file's checksum begins.

use super::biome::{clean_name, Biome, BiomeTree, MAX_NAME_BYTES, MAX_TREES};
use crate::trees::params::Field;

/// The shortest section: the count, the empty name and the numbers of a biome
/// without trees.
pub const MIN_BYTES: usize = 4 + 4 + 4 * 6;
/// The longest section, which bounds what a file can make the loader allocate.
pub const MAX_BYTES: usize = 4096;

fn push_name(bytes: &mut Vec<u8>, name: &str) {
    bytes.extend((name.len() as u32).to_le_bytes());
    bytes.extend(name.as_bytes());
    bytes.resize(bytes.len().next_multiple_of(4), 0);
}

pub fn encode(biome: &Biome) -> Vec<u8> {
    let mut copy = biome.clone();
    let mut bytes = Vec::new();
    bytes.extend((copy.trees.len() as u32).to_le_bytes());
    push_name(&mut bytes, &copy.name);
    for tree in &copy.trees {
        push_name(&mut bytes, &tree.name);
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

pub fn decode(bytes: &[u8]) -> Result<Biome, String> {
    let mut reader = Reader { bytes, at: 0 };
    let count = u32::from_le_bytes(reader.word()?) as usize;
    if count > MAX_TREES {
        return Err("the biome of the file has too many trees".into());
    }
    let mut biome = Biome {
        name: reader.name()?,
        ..Biome::default()
    };
    biome.trees.clear();
    for _ in 0..count {
        biome.trees.push(BiomeTree {
            name: reader.name()?,
            ..BiomeTree::default()
        });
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
    if short || reader.at != bytes.len() {
        return Err("the biome of the file has the wrong length".into());
    }
    if !finite {
        return Err("the biome of the file has a value that is not a number".into());
    }
    Ok(biome.clamped())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trees::params::ConiferParams;

    /// A biome comes back from its words, and a section of the wrong length is
    /// refused.
    #[test]
    fn a_biome_comes_back_from_its_words() {
        let mut biome = Biome {
            name: "Tést".into(),
            forest_density: 1.5,
            ..Biome::default()
        };
        biome.grass.density_percent = 250;
        biome.trees.push(BiomeTree {
            name: "Spruce".into(),
            params: ConiferParams::SPRUCE,
            share: 30.0,
            height_min_m: 14.0,
            height_max_m: 30.0,
        });
        let bytes = encode(&biome);
        assert_eq!(decode(&bytes), Ok(biome));
        assert!(decode(&bytes[..bytes.len() - 4]).is_err());
        assert!(decode(&[bytes.as_slice(), &[0; 4]].concat()).is_err());
        assert!(encode(&Biome::default()).len() > MIN_BYTES);
    }
}
