//! `.rgmaterial`: a material and the textures that it refers to, all little-endian.
//!
//! - the magic `RGMATER\0`, a `u32` version, the identity as a `u64`, what
//!   `Pbr::content` says of it as a `u64`;
//! - the length in bytes of what follows and its FNV-1a checksum, as `u64`s;
//! - the kind as a `u32`: 0, the PBR material;
//! - the colour, metal, roughness, strength of the normals, tiling across and down
//!   and cutoff as `f32`, then a `u32` of flags: 1 two-sided, 2 green down;
//! - for each of the four slots, a `u32` that says whether it has a texture, and if
//!   so the identity of the texture as a `u64` and the channel as a `u32`.
//!
//! Version 1 held the pictures themselves: for each slot that has one, the file that
//! it came from, the channel and the two sides as `u32`, the length in bytes and a
//! PNG. `load_embedded` reads those, for the library to make textures of them.

use super::{Map, Params, Pbr};
use crate::{
    ecs::id::{MaterialId, TextureId},
    models::file::{checksum, write, Reader, Writer},
};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::Path,
};

pub const EXTENSION: &str = "rgmaterial";
const MAGIC: [u8; 8] = *b"RGMATER\0";
const VERSION: u32 = 2;
/// The version whose files hold their pictures.
const EMBEDDED_VERSION: u32 = 1;
const HEADER_BYTES: usize = 44;
const PBR: u32 = 0;
const TWO_SIDED: u32 = 1;
const GREEN_DOWN: u32 = 2;

/// What a file says of its material before the rest of it is read.
#[derive(Clone, Copy)]
pub struct Header {
    pub id: MaterialId,
    pub content: u64,
    /// The file holds its pictures, as version 1 did: `content` is of no use.
    pub embedded: bool,
}

/// A picture that a file of version 1 holds.
pub struct Embedded {
    /// The file that it came from.
    pub source: String,
    pub channel: u8,
    pub png: Vec<u8>,
}

pub(super) fn write_params(out: &mut Writer, params: &Params) {
    out.floats(&params.color);
    out.floats(&[params.metal, params.roughness, params.normal_strength]);
    out.floats(&params.tiling);
    out.floats(&[params.cutoff]);
    out.word(
        u32::from(params.double_sided) * TWO_SIDED + u32::from(params.flip_green) * GREEN_DOWN,
    );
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
        double_sided: flags & TWO_SIDED != 0,
        flip_green: flags & GREEN_DOWN != 0,
    }
    .clamped())
}

fn encode(id: MaterialId, material: &Pbr) -> Vec<u8> {
    let mut body = Writer::default();
    body.word(PBR);
    write_params(&mut body, &material.params);
    for map in &material.maps {
        body.word(u32::from(map.is_some()));
        if let Some(map) = map {
            body.long(map.texture.bits());
            body.word(u32::from(map.channel));
        }
    }
    let mut out = Writer::default();
    out.0.extend(MAGIC);
    out.word(VERSION);
    out.long(id.bits());
    out.long(material.content());
    out.long(body.0.len() as u64);
    out.long(checksum(&body.0));
    out.0.extend(body.0);
    out.0
}

/// The header, how long the body is and its checksum.
fn read_header(bytes: &[u8]) -> Result<(Header, u64, u64), String> {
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
    let content = reader.long()?;
    let header = Header {
        id,
        content,
        embedded: version == EMBEDDED_VERSION,
    };
    Ok((header, reader.long()?, reader.long()?))
}

/// The header, and the body once its checksum has been checked, after its kind and its
/// numbers, which it starts with in every version.
fn open(bytes: &[u8]) -> Result<(Header, Params, Reader<'_>), String> {
    let (header, length, sum) = read_header(bytes)?;
    let body = &bytes[HEADER_BYTES..];
    if body.len() as u64 != length || checksum(body) != sum {
        return Err("It is cut short or damaged.".into());
    }
    let mut reader = Reader(body);
    let kind = reader.word()?;
    if kind != PBR {
        return Err("It is of a kind of material that this program does not know.".into());
    }
    let params = read_params(&mut reader)?;
    Ok((header, params, reader))
}

fn decode(bytes: &[u8]) -> Result<(MaterialId, Pbr), String> {
    let (header, params, mut reader) = open(bytes)?;
    if header.embedded {
        return Err("It holds its pictures, and they could not be made textures.".into());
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
    Ok((header.id, material))
}

/// The identity, the numbers and the pictures of a file of version 1.
pub fn load_embedded(path: &Path) -> Result<(MaterialId, Params, [Option<Embedded>; 4]), String> {
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    let (header, params, mut reader) = open(&bytes)?;
    if !header.embedded {
        return Err("It refers to its textures already.".into());
    }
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
    Ok((header.id, params, pictures))
}

pub fn load(path: &Path) -> Result<(MaterialId, Pbr), String> {
    decode(&fs::read(path).map_err(|error| error.to_string())?)
}

/// What the header of a file says, without reading the rest.
pub fn load_header(path: &Path) -> Result<Header, String> {
    let mut bytes = [0; HEADER_BYTES];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|error| error.to_string())?;
    read_header(&bytes).map(|(header, ..)| header)
}

pub fn save(id: MaterialId, material: &Pbr, path: &Path) -> io::Result<()> {
    write(&encode(id, material), path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        materials::Slot,
        models::model,
        textures::{Kind, Texture},
    };

    /// What a model holds of a material becomes textures and a material of the library
    /// that refers to them and reads back the same.
    #[test]
    fn a_material_of_a_model_is_saved_and_read_back() {
        let picture = |rgba: [u8; 4]| model::Picture {
            size: [1, 1],
            rgba: rgba.to_vec(),
        };
        let pictures = [picture([200, 10, 10, 255]), picture([255, 128, 255, 255])];
        let own = model::Material {
            color: [1.0; 3],
            roughness: 1.0,
            metal: 0.25,
            color_map: Some(0),
            surface_map: Some(1),
            ..Default::default()
        };
        let mut added: Vec<(Slot, Texture)> = Vec::new();
        let material = Pbr::from_model(&own, &pictures, "rock.usdz", |slot, texture| {
            added.push((slot, texture));
            Ok(TextureId::from_bits(added.len() as u64).unwrap())
        })
        .unwrap();
        // The blue of the surface is all white: only the roughness has a texture.
        let kinds: Vec<_> = added.iter().map(|(slot, t)| (*slot, t.kind)).collect();
        assert_eq!(
            kinds,
            [
                (Slot::Color, Kind::Color),
                (Slot::Roughness, Kind::Grayscale)
            ]
        );
        assert!(material.map(Slot::Metal).is_none());

        let id = MaterialId::random();
        let path = std::env::temp_dir().join(format!("{:x}.{EXTENSION}", id.bits()));
        save(id, &material, &path).unwrap();
        let (header, read) = (load_header(&path), load(&path));
        fs::remove_file(&path).unwrap();
        let header = header.unwrap();
        assert_eq!((header.id, header.content), (id, material.content()));
        assert_eq!(read.unwrap(), (id, material));
    }
}
