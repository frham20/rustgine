//! `.rgtexture`: a texture and its picture, all little-endian.
//!
//! - the magic `RGTEXTR\0`, a `u32` version, the identity as a `u64`, what
//!   `Texture::content` says of it as a `u64`;
//! - the length in bytes of what follows and its FNV-1a checksum, as `u64`s;
//! - the kind and the compression as `u32`, a `u32` of flags (1 mipmaps, 2 some texel
//!   not opaque), the coverage as an `f32`, the file that it came from, the two sides
//!   as `u32`, the length in bytes and a PNG.
//!
//! The smaller levels and the blocks of the compression are not kept: they are made
//! from the PNG when the texture is loaded.

use super::{Compression, Kind, Texture, KINDS};
use crate::{
    ecs::id::TextureId,
    models::{
        file::{checksum, write, Reader, Writer},
        model::MAX_PICTURE_SIDE,
    },
};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::Path,
};

pub const EXTENSION: &str = "rgtexture";
const MAGIC: [u8; 8] = *b"RGTEXTR\0";
const VERSION: u32 = 1;
const HEADER_BYTES: usize = 44;
const UNKNOWN: &str = "It is of a kind that this program does not know.";
const MIPMAPS: u32 = 1;
const ALPHA: u32 = 2;

/// What a file says of its texture before its picture is read.
#[derive(Clone, Copy)]
pub struct Header {
    pub id: TextureId,
    pub content: u64,
    pub kind: Kind,
}

fn encode(id: TextureId, texture: &Texture) -> Vec<u8> {
    let mut body = Writer::default();
    body.word(texture.kind as u32);
    body.word(texture.compression as u32);
    body.word(u32::from(texture.mipmaps) * MIPMAPS + u32::from(texture.has_alpha) * ALPHA);
    body.floats(&[texture.coverage]);
    body.text(&texture.source);
    body.word(texture.size[0]);
    body.word(texture.size[1]);
    body.count(texture.png.len());
    body.0.extend_from_slice(&texture.png);
    let mut out = Writer::default();
    out.0.extend(MAGIC);
    out.word(VERSION);
    out.long(id.bits());
    out.long(texture.content());
    out.long(body.0.len() as u64);
    out.long(checksum(&body.0));
    out.0.extend(body.0);
    out.0
}

/// The header, with the kind that the body starts with, how long the body is and its
/// checksum.
fn read_header(bytes: &[u8]) -> Result<(Header, u64, u64), String> {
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
    let content = reader.long()?;
    let (length, sum) = (reader.long()?, reader.long()?);
    let kind = *KINDS.get(reader.word()? as usize).ok_or(UNKNOWN)?;
    Ok((Header { id, content, kind }, length, sum))
}

fn decode(bytes: &[u8]) -> Result<(TextureId, Texture), String> {
    let (header, length, sum) = read_header(bytes)?;
    let body = &bytes[HEADER_BYTES..];
    if body.len() as u64 != length || checksum(body) != sum {
        return Err("It is cut short or damaged.".into());
    }
    let mut reader = Reader(body);
    // The kind, which the header has.
    reader.word()?;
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
        kind: header.kind,
        compression,
        mipmaps: flags & MIPMAPS != 0,
        coverage: coverage.clamp(0.0, 1.0),
        source,
        size,
        has_alpha: flags & ALPHA != 0,
        png: reader.take(length)?.into(),
    };
    Ok((header.id, texture))
}

pub fn load(path: &Path) -> Result<(TextureId, Texture), String> {
    decode(&fs::read(path).map_err(|error| error.to_string())?)
}

/// What the header of a file says, without reading the rest.
pub fn load_header(path: &Path) -> Result<Header, String> {
    let mut bytes = [0; HEADER_BYTES + size_of::<u32>()];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|error| error.to_string())?;
    read_header(&bytes).map(|(header, ..)| header)
}

pub fn save(id: TextureId, texture: &Texture, path: &Path) -> io::Result<()> {
    write(&encode(id, texture), path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{models::model::Picture, textures::Kind};

    #[test]
    fn a_texture_is_saved_and_read_back() {
        let picture = Picture {
            size: [4, 4],
            rgba: [128, 128, 255, 200].repeat(16),
        };
        let mut texture = Texture::new("rock_normal.png", &picture, Kind::Normal).unwrap();
        texture.compression = Compression::Bc7;
        texture.mipmaps = false;
        texture.coverage = 0.25;

        let id = TextureId::random();
        let path = std::env::temp_dir().join(format!("{:x}.{EXTENSION}", id.bits()));
        save(id, &texture, &path).unwrap();
        let (header, read) = (load_header(&path), load(&path));
        fs::remove_file(&path).unwrap();
        let header = header.unwrap();
        assert_eq!((header.id, header.content), (id, texture.content()));
        assert_eq!(read.unwrap(), (id, texture));
    }
}
