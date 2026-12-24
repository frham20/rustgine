//! The materials of the library: what a surface is made of, for the models to refer to.
//! There is one kind, a PBR material: up to four pictures, and the numbers that
//! multiply them. Each is a `.rgmaterial` file, which holds its pictures, and is told
//! apart by an identity that another name does not change. CPU only, no Direct3D.

pub mod file;

use crate::{
    ecs::id::ModelId,
    models::{
        model::{self, Distances, Level, Model, Part, Picture, Vertex, MAX_LEVELS},
        picture::{self, combine, shrink, Channel, Content},
    },
};
use glam::Vec3;
use std::{
    f32::consts::{PI, TAU},
    fs,
    path::Path,
    sync::Arc,
};

/// The extensions of the pictures that a material takes.
pub const PICTURE_EXTENSIONS: [&str; 3] = ["png", "jpg", "jpeg"];
/// The least and the most times that a material can repeat its pictures.
pub const TILING_RANGE: [f32; 2] = [0.01, 100.0];
/// The most that the relief of a normal map can be multiplied by.
pub const MAX_NORMAL_STRENGTH: f32 = 4.0;

/// A picture that a material can have.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    /// The base colour, sRGB, with the opacity in the alpha.
    Color,
    /// The normal in the space of the texture.
    Normal,
    Roughness,
    Metal,
}

/// The slots, in the order of `Pbr::maps`.
pub const SLOTS: [Slot; 4] = [Slot::Color, Slot::Normal, Slot::Roughness, Slot::Metal];

impl Slot {
    pub fn name(self) -> &'static str {
        match self {
            Self::Color => "Base color",
            Self::Normal => "Normal",
            Self::Roughness => "Roughness",
            Self::Metal => "Metallic",
        }
    }

    /// Whether the slot takes one channel of its picture.
    pub fn is_single(self) -> bool {
        matches!(self, Self::Roughness | Self::Metal)
    }
}

/// The picture of a slot.
#[derive(Clone, PartialEq, Debug)]
pub struct Map {
    /// The file that it came from.
    pub source: String,
    /// The channel that a slot of one value reads: red, green, blue or alpha.
    pub channel: u8,
    pub size: [u32; 2],
    /// Packed, so that a change of a number writes the file without packing it again.
    pub png: Arc<[u8]>,
}

impl Map {
    fn new(source: &str, picture: &Picture) -> Result<Self, String> {
        Ok(Self {
            source: source.to_owned(),
            channel: 0,
            size: picture.size,
            png: picture::encode(picture)
                .map_err(|error| error.to_string())?
                .into(),
        })
    }

    /// The map of a PNG or JPEG file, brought to a size that a material keeps.
    pub fn read(path: &Path, slot: Slot) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        let content = match slot {
            Slot::Color => Content::Color,
            _ => Content::Data,
        };
        let picture = shrink(picture::decode(&bytes)?, content);
        Self::new(&path.to_string_lossy(), &picture)
    }
}

/// The numbers of a PBR material. They multiply the pictures, where there are any.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Params {
    /// Linear.
    pub color: [f32; 3],
    pub metal: f32,
    pub roughness: f32,
    /// What the relief of the normal map is multiplied by.
    pub normal_strength: f32,
    /// How many times the pictures repeat across the texture coordinates of a mesh.
    pub tiling: [f32; 2],
    /// Texels whose alpha is under this are cut out. 0 cuts nothing.
    pub cutoff: f32,
    pub double_sided: bool,
    /// The normal map has its green going down, as Direct3D has it.
    pub flip_green: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            color: [0.5; 3],
            metal: 0.0,
            roughness: 0.5,
            normal_strength: 1.0,
            tiling: [1.0; 2],
            cutoff: 0.0,
            double_sided: false,
            flip_green: false,
        }
    }
}

impl Params {
    /// The same with each number in range.
    pub fn clamped(mut self) -> Self {
        let unit = |value: f32| value.clamp(0.0, 1.0);
        self.color = self.color.map(unit);
        self.metal = unit(self.metal);
        self.roughness = unit(self.roughness);
        self.normal_strength = self.normal_strength.clamp(0.0, MAX_NORMAL_STRENGTH);
        let [least, most] = TILING_RANGE;
        self.tiling = self.tiling.map(|times| times.clamp(least, most));
        self.cutoff = unit(self.cutoff);
        self
    }
}

/// A material lit by its roughness and how metallic it is.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Pbr {
    pub params: Params,
    /// In the order of `SLOTS`.
    pub maps: [Option<Map>; 4],
}

impl Pbr {
    pub fn map(&self, slot: Slot) -> Option<&Map> {
        self.maps[slot as usize].as_ref()
    }

    /// Gives a slot a picture or takes it away. A number that multiplies a first
    /// picture becomes 1, so that the picture shows as it is.
    pub fn set_map(&mut self, slot: Slot, map: Option<Map>) {
        if map.is_some() && self.maps[slot as usize].is_none() {
            match slot {
                Slot::Color => self.params.color = [1.0; 3],
                Slot::Roughness => self.params.roughness = 1.0,
                Slot::Metal => self.params.metal = 1.0,
                Slot::Normal => {}
            }
        }
        self.maps[slot as usize] = map;
    }

    /// What tells two materials of the same content from others: their numbers and
    /// their pictures, wherever these came from.
    pub fn content(&self) -> u64 {
        let mut out = crate::models::file::Writer::default();
        file::write_params(&mut out, &self.params);
        for map in &self.maps {
            match map {
                Some(map) => {
                    out.word(u32::from(map.channel) + 1);
                    out.long(crate::models::file::checksum(&map.png));
                }
                None => out.word(0),
            }
        }
        crate::models::file::checksum(&out.0)
    }

    /// The pictures that the renderer wears: the colour, the normals, and the surface,
    /// with the roughness in its green and the metal in its blue.
    pub fn pictures(&self) -> Result<[Option<Picture>; 3], String> {
        let read = |slot| -> Result<Option<Picture>, String> {
            self.map(slot)
                .map(|map| picture::decode(&map.png))
                .transpose()
        };
        let (rough, metal) = (read(Slot::Roughness)?, read(Slot::Metal)?);
        let channel = |slot, picture: &'_ Option<Picture>| {
            let index = self
                .map(slot)
                .map_or(0, |map| usize::from(map.channel.min(3)));
            picture.as_ref().map(|picture| (picture.clone(), index))
        };
        let (rough, metal) = (
            channel(Slot::Roughness, &rough),
            channel(Slot::Metal, &metal),
        );
        let surface = (rough.is_some() || metal.is_some()).then(|| {
            fn taken(from: &Option<(Picture, usize)>) -> Channel<'_> {
                match from {
                    Some((picture, index)) => Channel::Of {
                        picture,
                        index: *index,
                        scale: 1.0,
                        bias: 0.0,
                    },
                    None => Channel::Value(255),
                }
            }
            let white = Channel::Value(255);
            combine([white, taken(&rough), taken(&metal), white])
        });
        Ok([read(Slot::Color)?, read(Slot::Normal)?, surface])
    }

    /// The material of the library that holds what a model holds of one of its own,
    /// whose pictures came from `source`.
    pub fn from_model(
        material: &model::Material,
        pictures: &[Picture],
        source: &str,
    ) -> Result<Self, String> {
        let params = Params {
            color: material.color,
            metal: material.metal,
            roughness: material.roughness,
            cutoff: material.cutoff,
            double_sided: material.double_sided,
            ..Params::default()
        };
        let of = |map: Option<u32>| map.and_then(|map| pictures.get(map as usize));
        let surface = of(material.surface_map);
        // A channel that is all white says nothing: there was no picture for it.
        let gray = |index: usize| -> Option<Picture> {
            let surface = surface?;
            let texels = surface.rgba.as_chunks::<4>().0;
            texels.iter().any(|texel| texel[index] < 255).then(|| {
                let value = Channel::Of {
                    picture: surface,
                    index,
                    scale: 1.0,
                    bias: 0.0,
                };
                combine([value, value, value, Channel::Value(255)])
            })
        };
        let map = |picture: Option<&Picture>| {
            picture.map(|picture| Map::new(source, picture)).transpose()
        };
        Ok(Self {
            params: params.clamped(),
            maps: [
                map(of(material.color_map))?,
                map(of(material.normal_map))?,
                map(gray(1).as_ref())?,
                map(gray(2).as_ref())?,
            ],
        })
    }
}

/// A sphere of one metre of radius that stands on the ground, to show a material on.
/// Its pictures go twice around it and once from pole to pole, so that they are not
/// stretched at the equator.
pub fn preview_sphere(id: ModelId) -> Model {
    const AROUND: u32 = 96;
    const DOWN: u32 = 48;
    let mut level = Level::default();
    for row in 0..=DOWN {
        let v = row as f32 / DOWN as f32;
        let (sin_down, cos_down) = (v * PI).sin_cos();
        for column in 0..=AROUND {
            let u = column as f32 / AROUND as f32;
            let (sin, cos) = (u * TAU).sin_cos();
            let normal = Vec3::new(sin_down * sin, cos_down, sin_down * cos);
            level.vertices.push(Vertex {
                position: (normal + Vec3::Y).to_array(),
                normal: normal.to_array(),
                uv: [2.0 * u, v],
            });
        }
    }
    for row in 0..DOWN {
        for column in 0..AROUND {
            let above = row * (AROUND + 1) + column;
            let below = above + AROUND + 1;
            level
                .indices
                .extend([above, below, below + 1, above, below + 1, above + 1]);
        }
    }
    level.parts.push(Part {
        material: 0,
        first: 0,
        count: level.indices.len() as u32,
    });
    Model {
        id,
        source: String::new(),
        warnings: Vec::new(),
        distances: Distances {
            ends_m: [0.0; MAX_LEVELS - 1],
            hide_m: None,
        },
        min: Vec3::new(-1.0, 0.0, -1.0),
        max: Vec3::new(1.0, 2.0, 1.0),
        bones: Vec::new(),
        levels: vec![level],
        materials: vec![model::Material::default()],
        pictures: Vec::new(),
    }
}
