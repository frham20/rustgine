//! `.rgtexture`: the binary file that a texture was before it was text, which is read
//! to bring the old libraries into the content folder (`editor/content_import.rs`). All
//! little-endian:
//!
//! - the magic `RGTEXTR\0`, a `u32` version, the identity as a `u64`, a hash of the
//!   content as a `u64`;
//! - the length in bytes of what follows and its FNV-1a checksum, as `u64`s;
//! - the kind and the compression as `u32`, a `u32` of flags (1 mipmaps, 2 some texel
//!   not opaque), the coverage as an `f32`, the file that it came from, the two sides
//!   as `u32`, the length in bytes and a PNG.

use super::{file_name_of, Compression, Texture, KINDS};
use crate::{
    ecs::id::TextureId,
    models::{
        file::{checksum, Reader},
        model::MAX_PICTURE_SIDE,
    },
};
use std::{fs, path::Path};

pub const EXTENSION: &str = "rgtexture";
const MAGIC: [u8; 8] = *b"RGTEXTR\0";
const VERSION: u32 = 1;
const HEADER_BYTES: usize = 44;
const UNKNOWN: &str = "It is of a kind that this program does not know.";
const MIPMAPS: u32 = 1;
const ALPHA: u32 = 2;

fn decode(bytes: &[u8]) -> Result<(TextureId, Texture), String> {
    let mut reader = Reader(bytes);
    if reader.take(MAGIC.len())? != MAGIC {
        return Err("It is not a Rustgine texture.".into());
    }
    let version = reader.word()?;
    if version != VERSION {
        return Err(format!(
            "Its version is {version}, this program reads {VERSION}."
        ));
    }
    let id = TextureId::from_bits(reader.long()?).ok_or("It has no identity.")?;
    // The hash of the content.
    reader.long()?;
    let (length, sum) = (reader.long()?, reader.long()?);
    let body = &bytes[HEADER_BYTES..];
    if body.len() as u64 != length || checksum(body) != sum {
        return Err("It is cut short or damaged.".into());
    }
    let mut reader = Reader(body);
    let kind = *KINDS.get(reader.word()? as usize).ok_or(UNKNOWN)?;
    let compression = *Compression::ALL
        .get(reader.word()? as usize)
        .ok_or(UNKNOWN)?;
    let flags = reader.word()?;
    let [coverage] = reader.floats()?;
    let source = reader.text()?;
    let size = [reader.word()?, reader.word()?];
    if size
        .iter()
        .any(|&side| side == 0 || side > MAX_PICTURE_SIDE)
    {
        return Err("It is not valid.".into());
    }
    let length = reader.word()? as usize;
    let texture = Texture {
        kind,
        compression,
        mipmaps: flags & MIPMAPS != 0,
        coverage: coverage.clamp(0.0, 1.0),
        source: file_name_of(&source),
        size,
        has_alpha: flags & ALPHA != 0,
        picture: reader.take(length)?.into(),
    };
    Ok((id, texture))
}

pub fn load(path: &Path) -> Result<(TextureId, Texture), String> {
    decode(&fs::read(path).map_err(|error| error.to_string())?)
}
