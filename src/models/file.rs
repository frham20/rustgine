//! `.rgmodel`: a model ready to be drawn, all little-endian.
//!
//! - the magic `RGMODEL\0`, a `u32` version, the identity as a `u64`;
//! - the length in bytes of what follows and its FNV-1a checksum, as `u64`s;
//! - the path of the USD file, then a `u32` count of warnings and the warnings;
//! - the distances: three `f32` where the levels end, then where the model is no
//!   longer drawn (0 for never);
//! - the box, six `f32`;
//! - how many of the last levels were made by simplification, as a `u32`;
//! - a `u32` count of materials, and each: its name, the colour, metal, roughness
//!   and cutoff as `f32`, a `u32` for double-sided, its three pictures as `u32`
//!   (all ones for none), the material of the library that it refers to as a
//!   `u64` (0 for none), its shading as a `u32`, then a `u32` for transparent and its
//!   opacity as an `f32`;
//! - a `u32` count of bones, and each: its name, its parent as a `u32` (all ones for
//!   none) and its place at rest, a matrix of sixteen `f32`, a column after the other;
//! - a `u32` count of levels, and each: its counts of vertices, indices and parts,
//!   the vertices (eight `f32`), the indices, the parts (three `u32`) and, if there
//!   are bones, what moves each vertex (four bones, then four weights, as bytes);
//! - a `u32` count of pictures, and each: its length in bytes, then a PNG.
//!
//! A text is its length in bytes as a `u32`, then UTF-8. Version 1 has no bones, not even
//! their count, versions 1 and 2 no materials of the library, versions 1 to 3 no shading,
//! versions 1 to 4 no count of the made levels, and versions 1 to 7 no transparency.
//! Versions 4 and 5 also have a height after the box, and after the parts of each level a
//! `u32` count of numbers, an `f32` each; both are read past. All are still read.

use super::{
    model::{
        Bone, Distances, Level, Material, Model, Part, Picture, Shading, Skin, Vertex, MAX_BONES,
        MAX_LEVELS, MAX_MATERIALS, MAX_PICTURES, MAX_PICTURE_SIDE, MAX_TRIANGLES, MAX_WARNINGS,
    },
    picture,
};
use crate::ecs::id::{MaterialId, ModelId};
use glam::{Mat4, Vec3};
use rayon::prelude::*;
use std::{fs, io, path::Path};

pub const EXTENSION: &str = "rgmodel";
const MAGIC: [u8; 8] = *b"RGMODEL\0";
const VERSION: u32 = 8;
/// The first version with bones.
const BONES_VERSION: u32 = 2;
/// The first version whose materials can be those of the library.
const LINKS_VERSION: u32 = 3;
/// The first version that says what each material is to the shaders.
const SHADING_VERSION: u32 = 4;
/// The first version that says which levels were made.
const MADE_VERSION: u32 = 5;
/// The first version without the height and the shades of the trees that the program grew.
const PLAIN_VERSION: u32 = 6;
/// The first version with eight levels: before it, three distances were held.
const EIGHT_VERSION: u32 = 7;
/// The first version whose materials can be transparent.
const TRANSPARENT_VERSION: u32 = 8;
const HEADER_BYTES: usize = 36;
const NO_PICTURE: u32 = u32::MAX;
const NO_PARENT: u32 = u32::MAX;
const VERTEX_FLOATS: usize = 8;

pub(crate) fn checksum(bytes: &[u8]) -> u64 {
    // By words of 8 bytes, as a model may be large.
    let (words, rest) = bytes.as_chunks::<8>();
    let step = |hash: u64, word: u64| (hash ^ word).wrapping_mul(0x0000_0100_0000_01B3);
    let hash = words.iter().fold(0xCBF2_9CE4_8422_2325, |hash, &word| {
        step(hash, u64::from_le_bytes(word))
    });
    rest.iter()
        .fold(hash, |hash, &byte| step(hash, u64::from(byte)))
}

#[derive(Default)]
pub(crate) struct Writer(pub Vec<u8>);

impl Writer {
    pub fn word(&mut self, value: u32) {
        self.0.extend(value.to_le_bytes());
    }

    pub fn long(&mut self, value: u64) {
        self.0.extend(value.to_le_bytes());
    }

    pub fn count(&mut self, value: usize) {
        self.word(value as u32);
    }

    pub fn floats(&mut self, values: &[f32]) {
        self.0.extend(values.iter().flat_map(|v| v.to_le_bytes()));
    }

    pub fn text(&mut self, text: &str) {
        self.count(text.len());
        self.0.extend(text.as_bytes());
    }
}

fn encode(model: &Model) -> Result<Vec<u8>, String> {
    let mut out = Writer::default();
    out.text(&model.source);
    out.count(model.warnings.len());
    for warning in &model.warnings {
        out.text(warning);
    }
    write_distances(&mut out, &model.distances);
    out.floats(&model.min.to_array());
    out.floats(&model.max.to_array());
    out.count(model.made_levels);
    out.count(model.materials.len());
    for material in &model.materials {
        out.text(&material.name);
        out.floats(&material.color);
        out.floats(&[material.metal, material.roughness, material.cutoff]);
        out.word(u32::from(material.double_sided));
        for map in [
            material.color_map,
            material.normal_map,
            material.surface_map,
        ] {
            out.word(map.unwrap_or(NO_PICTURE));
        }
        out.long(material.link.map_or(0, MaterialId::bits));
        out.word(material.shading as u32);
        out.word(u32::from(material.transparent));
        out.floats(&[material.opacity]);
    }
    out.count(model.bones.len());
    for bone in &model.bones {
        out.text(&bone.name);
        out.word(bone.parent.unwrap_or(NO_PARENT));
        out.floats(&bone.rest.to_cols_array());
    }
    out.count(model.levels.len());
    for level in &model.levels {
        out.count(level.vertices.len());
        out.count(level.indices.len());
        out.count(level.parts.len());
        for vertex in &level.vertices {
            out.floats(&vertex.position);
            out.floats(&vertex.normal);
            out.floats(&vertex.uv);
        }
        for &index in &level.indices {
            out.word(index);
        }
        for part in &level.parts {
            for word in [part.material, part.first, part.count] {
                out.word(word);
            }
        }
        for skin in &level.skins {
            out.0.extend(skin.bones);
            out.0.extend(skin.weights);
        }
    }
    let packed: Vec<Vec<u8>> = model
        .pictures
        .par_iter()
        .map(|picture| picture::encode(picture).map_err(|error| error.to_string()))
        .collect::<Result<_, _>>()?;
    out.count(packed.len());
    for png in packed {
        out.count(png.len());
        out.0.extend(png);
    }
    let body = out.0;
    let mut bytes = Vec::with_capacity(HEADER_BYTES + body.len());
    bytes.extend(header(VERSION, model.id, &body));
    bytes.extend(body);
    Ok(bytes)
}

fn header(version: u32, id: ModelId, body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(HEADER_BYTES);
    bytes.extend(MAGIC);
    bytes.extend(version.to_le_bytes());
    bytes.extend(id.bits().to_le_bytes());
    bytes.extend((body.len() as u64).to_le_bytes());
    bytes.extend(checksum(body).to_le_bytes());
    bytes
}

fn write_distances(out: &mut Writer, distances: &Distances) {
    out.floats(&distances.ends_m);
    out.floats(&[distances.hide_m.unwrap_or(0.0)]);
}

/// Reads values out of the body of a file, which is an error once it has run out.
pub(crate) struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn take(&mut self, length: usize) -> Result<&'a [u8], String> {
        let (taken, rest) = self
            .0
            .split_at_checked(length)
            .ok_or("It is cut short or damaged.")?;
        self.0 = rest;
        Ok(taken)
    }

    pub fn long(&mut self) -> Result<u64, String> {
        Ok(u64::from(self.word()?) | u64::from(self.word()?) << 32)
    }

    pub fn word(&mut self) -> Result<u32, String> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn count(&mut self, most: usize) -> Result<usize, String> {
        let count = self.word()? as usize;
        if count > most {
            return Err("It holds more than a model can.".into());
        }
        Ok(count)
    }

    /// `count` words, which are looked for before room is made for them.
    fn words(&mut self, count: usize) -> Result<impl Iterator<Item = u32> + 'a, String> {
        Ok(self
            .take(count * 4)?
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&word| u32::from_le_bytes(word)))
    }

    pub fn floats<const N: usize>(&mut self) -> Result<[f32; N], String> {
        let mut values = [0.0; N];
        for (value, word) in values.iter_mut().zip(self.words(N)?) {
            *value = f32::from_bits(word);
        }
        if values.iter().all(|value| value.is_finite()) {
            Ok(values)
        } else {
            Err("It has a value that is not a number.".into())
        }
    }

    pub fn text(&mut self) -> Result<String, String> {
        let length = self.word()? as usize;
        String::from_utf8(self.take(length)?.to_vec()).map_err(|error| error.to_string())
    }
}

fn read_level(
    reader: &mut Reader,
    version: u32,
    materials: usize,
    bones: usize,
) -> Result<Level, String> {
    let vertex_count = reader.count(3 * MAX_TRIANGLES)?;
    let index_count = reader.count(3 * MAX_TRIANGLES)?;
    let part_count = reader.count(MAX_MATERIALS)?;
    let numbers: Vec<f32> = reader
        .words(vertex_count * VERTEX_FLOATS)?
        .map(f32::from_bits)
        .collect();
    let vertices = numbers
        .as_chunks::<VERTEX_FLOATS>()
        .0
        .iter()
        .map(|&[px, py, pz, nx, ny, nz, u, v]| Vertex {
            position: [px, py, pz],
            normal: [nx, ny, nz],
            uv: [u, v],
        })
        .collect();
    let indices: Vec<u32> = reader.words(index_count)?.collect();
    let mut parts = Vec::with_capacity(part_count);
    for _ in 0..part_count {
        parts.push(Part {
            material: reader.word()?,
            first: reader.word()?,
            count: reader.word()?,
        });
    }
    let skins: Vec<Skin> = if bones > 0 {
        let bytes = reader.take(vertex_count * size_of::<Skin>())?;
        let of_vertex = |&[a, b, c, d, w, x, y, z]: &[u8; 8]| Skin {
            bones: [a, b, c, d],
            weights: [w, x, y, z],
        };
        bytes.as_chunks::<8>().0.iter().map(of_vertex).collect()
    } else {
        Vec::new()
    };
    if (SHADING_VERSION..PLAIN_VERSION).contains(&version) {
        let shades = reader.count(vertex_count)?;
        reader.take(shades * 4)?;
    }
    let sound = numbers.iter().all(|value| value.is_finite())
        && indices.iter().all(|&index| (index as usize) < vertex_count)
        && parts.iter().all(|part| {
            (part.material as usize) < materials
                && part.count % 3 == 0
                && u64::from(part.first) + u64::from(part.count) <= index_count as u64
        })
        && skins
            .iter()
            .all(|skin| skin.bones.iter().all(|&bone| usize::from(bone) <= bones));
    if !sound {
        return Err("A level of detail is not valid.".into());
    }
    Ok(Level {
        vertices,
        skins,
        indices,
        parts,
    })
}

/// The version and the identity in the header, how long the body is and its checksum.
fn read_header(bytes: &[u8]) -> Result<(u32, ModelId, u64, u64), String> {
    let mut reader = Reader(bytes);
    if reader.take(MAGIC.len())? != MAGIC {
        return Err("It is not a Rustgine model.".into());
    }
    let version = reader.word()?;
    if !(1..=VERSION).contains(&version) {
        return Err(format!(
            "Its version is {version}, this program reads up to {VERSION}."
        ));
    }
    let id = ModelId::from_bits(reader.long()?).ok_or("It has no identity.")?;
    Ok((version, id, reader.long()?, reader.long()?))
}

/// The version and the identity in a file, and the body once its checksum has been checked.
fn open(bytes: &[u8]) -> Result<(u32, ModelId, Reader<'_>), String> {
    let (version, id, length, sum) = read_header(bytes)?;
    let body = &bytes[HEADER_BYTES..];
    if body.len() as u64 != length || checksum(body) != sum {
        return Err("It is cut short or damaged.".into());
    }
    Ok((version, id, Reader(body)))
}

/// The source and the warnings, which the distances follow.
fn read_origin(reader: &mut Reader) -> Result<(String, Vec<String>), String> {
    let source = reader.text()?;
    let mut warnings = Vec::new();
    for _ in 0..reader.count(MAX_WARNINGS)? {
        warnings.push(reader.text()?);
    }
    Ok((source, warnings))
}

fn read_materials(reader: &mut Reader, version: u32) -> Result<Vec<Material>, String> {
    let mut materials = Vec::new();
    for _ in 0..reader.count(MAX_MATERIALS)? {
        let name = reader.text()?;
        let color = reader.floats()?;
        let [metal, roughness, cutoff] = reader.floats()?;
        let double_sided = reader.word()? != 0;
        let mut map = || Ok::<_, String>(Some(reader.word()?).filter(|&map| map != NO_PICTURE));
        let [color_map, normal_map, surface_map] = [map()?, map()?, map()?];
        let link = if version >= LINKS_VERSION {
            MaterialId::from_bits(reader.long()?)
        } else {
            None
        };
        let shading = if version >= SHADING_VERSION {
            Shading::from_number(reader.word()?).ok_or("Its shading is not known.")?
        } else {
            Shading::Surface
        };
        let (transparent, opacity) = if version >= TRANSPARENT_VERSION {
            let transparent = reader.word()? != 0;
            let [opacity] = reader.floats()?;
            (transparent, opacity)
        } else {
            (false, 1.0)
        };
        materials.push(Material {
            name,
            link,
            color,
            metal,
            roughness,
            cutoff,
            double_sided,
            transparent,
            opacity,
            color_map,
            normal_map,
            surface_map,
            shading,
        });
    }
    Ok(materials)
}

fn decode(bytes: &[u8]) -> Result<Model, String> {
    let (version, id, mut reader) = open(bytes)?;
    let (source, warnings) = read_origin(&mut reader)?;
    let ends_m = if version >= EIGHT_VERSION {
        reader.floats()?
    } else {
        let [first, second, third] = reader.floats()?;
        // Those past them are of no level that such a model has.
        let mut ends = [third; MAX_LEVELS - 1];
        ends[..2].copy_from_slice(&[first, second]);
        ends
    };
    let [hide] = reader.floats()?;
    let distances = Distances {
        ends_m,
        hide_m: (hide > 0.0).then_some(hide),
        // Its `.model.toml` says both.
        cast_shadows: true,
        shadow_lod_bias: 0,
    }
    .ordered();
    let (min, max) = (Vec3::from(reader.floats()?), Vec3::from(reader.floats()?));
    if (SHADING_VERSION..PLAIN_VERSION).contains(&version) {
        let _height: [f32; 1] = reader.floats()?;
    }
    let made_levels = if version >= MADE_VERSION {
        reader.count(MAX_LEVELS - 1)?
    } else {
        0
    };
    let materials = read_materials(&mut reader, version)?;
    let mut bones: Vec<Bone> = Vec::new();
    if version >= BONES_VERSION {
        for index in 0..reader.count(MAX_BONES)? {
            let name = reader.text()?;
            let parent = Some(reader.word()?).filter(|&parent| parent != NO_PARENT);
            if parent.is_some_and(|parent| parent as usize >= index) {
                return Err("Its skeleton is not valid.".into());
            }
            let rest = Mat4::from_cols_array(&reader.floats()?);
            bones.push(Bone { name, parent, rest });
        }
    }
    let mut levels = Vec::new();
    for _ in 0..reader.count(MAX_LEVELS)? {
        let level = read_level(&mut reader, version, materials.len(), bones.len())?;
        levels.push(level);
    }
    let mut packed = Vec::new();
    for _ in 0..reader.count(MAX_PICTURES)? {
        let length = reader.word()? as usize;
        packed.push(reader.take(length)?);
    }
    let pictures: Vec<Picture> = packed
        .into_par_iter()
        .map(picture::decode)
        .collect::<Result<_, _>>()?;
    let mut maps = materials
        .iter()
        .flat_map(|m| [m.color_map, m.normal_map, m.surface_map])
        .flatten();
    if levels.is_empty()
        || maps.any(|map| map as usize >= pictures.len())
        || pictures
            .iter()
            .any(|p| p.size[0].max(p.size[1]) > MAX_PICTURE_SIDE)
    {
        return Err("It is not valid.".into());
    }
    Ok(Model {
        id,
        source,
        warnings,
        distances,
        min,
        max,
        bones,
        levels,
        materials,
        pictures,
        made_levels,
    })
}

pub fn load(path: &Path) -> Result<Model, String> {
    decode(&fs::read(path).map_err(|error| error.to_string())?)
}

pub fn save(model: &Model, path: &Path) -> io::Result<()> {
    write(&encode(model).map_err(io::Error::other)?, path)
}

/// Writes beside the file first, so that a failure does not lose the old one.
pub(crate) fn write(bytes: &[u8], path: &Path) -> io::Result<()> {
    let partial = path.with_extension("partial");
    fs::write(&partial, bytes)?;
    fs::rename(&partial, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_saved_and_read_back() {
        let model = Model {
            id: ModelId::random(),
            source: "C:/models/rock.usdz".into(),
            warnings: vec!["Two lights left out.".into()],
            distances: Distances::for_radius(1.0),
            min: Vec3::ZERO,
            max: Vec3::ONE,
            bones: Vec::new(),
            levels: vec![Level::default()],
            materials: vec![Material {
                link: Some(MaterialId::random()),
                shading: Shading::Voxels,
                ..Material::default()
            }],
            pictures: Vec::new(),
            made_levels: 2,
        };
        let name = format!("{:x}.{EXTENSION}", model.id.bits());
        let path = std::env::temp_dir().join(name);
        save(&model, &path).unwrap();
        let read = load(&path);
        fs::remove_file(&path).unwrap();
        assert_eq!(read.unwrap(), model);
    }
}
