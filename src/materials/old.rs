//! `.rgmaterial`: the binary file that a material was before it was text, which is
//! read to bring the old libraries into the content folder (`editor/content_import.rs`).
//! All little-endian:
//!
//! - the magic `RGMATER\0`, a `u32` version, the identity as a `u64`, a hash of the
//!   content as a `u64`;
//! - the length in bytes of what follows and its FNV-1a checksum, as `u64`s;
//! - the kind as a `u32`: 0, the PBR material;
//! - the colour, metal, roughness, strength of the normals, tiling across and down
//!   and cutoff as `f32`, then a `u32` of flags: 1 two-sided, 2 green down;
//! - in version 2, for each of the four slots, a `u32` that says whether it has a
//!   texture, and if so the identity of the texture as a `u64` and the channel as a
//!   `u32`;
//! - version 1 held the pictures themselves: for each slot that has one, the file that
//!   it came from, the channel and the two sides as `u32`, the length in bytes and a
//!   PNG.

use super::{Map, Params, Pbr, FLIP_GREEN_BIT, TWO_SIDED_BIT};
use crate::{
    ecs::id::{MaterialId, TextureId},
    models::file::{checksum, Reader},
};
use std::{fs, path::Path};

pub const EXTENSION: &str = "rgmaterial";
const MAGIC: [u8; 8] = *b"RGMATER\0";
const VERSION: u32 = 2;
/// The version whose files hold their pictures.
const EMBEDDED_VERSION: u32 = 1;
const HEADER_BYTES: usize = 44;
const PBR: u32 = 0;

/// A picture that a file of version 1 holds.
pub struct Embedded {
    /// The file that it came from.
    pub source: String,
    pub channel: u8,
    pub png: Vec<u8>,
}

/// What a file has in its slots.
pub enum Maps {
    Textures(Pbr),
    Pictures(Params, [Option<Embedded>; 4]),
}

fn read_params(reader: &mut Reader) -> Result<Params, String> {
    let color = reader.floats()?;
    let [metal, roughness, normal_strength] = reader.floats()?;
    let tiling = reader.floats()?;
    let [cutoff] = reader.floats()?;
    let flags = reader.word()?;
    Ok(Params {
        color,
        metal,
        roughness,
        normal_strength,
        tiling,
        cutoff,
        double_sided: flags & TWO_SIDED_BIT != 0,
        flip_green: flags & FLIP_GREEN_BIT != 0,
    }
    .clamped())
}

fn open(bytes: &[u8]) -> Result<(MaterialId, Maps), String> {
    let mut reader = Reader(bytes);
    if reader.take(MAGIC.len())? != MAGIC {
        return Err("It is not a Rustgine material.".into());
    }
    let version = reader.word()?;
    if !(EMBEDDED_VERSION..=VERSION).contains(&version) {
        return Err(format!(
            "Its version is {version}, this program reads up to {VERSION}."
        ));
    }
    let id = MaterialId::from_bits(reader.long()?).ok_or("It has no identity.")?;
    // The hash of the content.
    reader.long()?;
    let (length, sum) = (reader.long()?, reader.long()?);
    let body = &bytes[HEADER_BYTES..];
    if body.len() as u64 != length || checksum(body) != sum {
        return Err("It is cut short or damaged.".into());
    }
    let mut reader = Reader(body);
    if reader.word()? != PBR {
        return Err("It is of a kind of material that this program does not know.".into());
    }
    let params = read_params(&mut reader)?;
    if version == EMBEDDED_VERSION {
        return Ok((id, Maps::Pictures(params, read_pictures(&mut reader)?)));
    }
    let mut material = Pbr {
        params,
        ..Pbr::default()
    };
    for map in &mut material.maps {
        if reader.word()? == 0 {
            continue;
        }
        let texture = TextureId::from_bits(reader.long()?).ok_or("A texture has no identity.")?;
        let channel = reader.word()?.min(3) as u8;
        *map = Some(Map { texture, channel });
    }
    Ok((id, Maps::Textures(material)))
}

fn read_pictures(reader: &mut Reader) -> Result<[Option<Embedded>; 4], String> {
    let mut pictures = [None, None, None, None];
    for picture in &mut pictures {
        if reader.word()? == 0 {
            continue;
        }
        let source = reader.text()?;
        let channel = reader.word()?.min(3) as u8;
        // The two sides, which the PNG says too.
        reader.take(2 * size_of::<u32>())?;
        let length = reader.word()? as usize;
        *picture = Some(Embedded {
            source,
            channel,
            png: reader.take(length)?.to_vec(),
        });
    }
    Ok(pictures)
}

pub fn load(path: &Path) -> Result<(MaterialId, Maps), String> {
    open(&fs::read(path).map_err(|error| error.to_string())?)
}
