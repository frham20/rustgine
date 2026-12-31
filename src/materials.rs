//! The materials of the library: what a surface is made of, for the models to refer to.
//! There is one kind, a PBR material: up to four textures of the library, and the
//! numbers that multiply them. Each is a `.material.toml` file of the content, and is told
//! apart by an identity that another name does not change. CPU only, no Direct3D.

pub mod file;

use crate::{
    ecs::id::{ModelId, TextureId},
    models::{
        model::{self, Distances, Level, Model, Part, Picture, Vertex, MAX_LEVELS},
        picture::{combine, Channel},
    },
    textures::{self, Kind, Texture},
};
use glam::Vec3;
use std::f32::consts::{PI, TAU};

/// The extensions of the pictures that a texture is made from.
pub const PICTURE_EXTENSIONS: [&str; 3] = ["png", "jpg", "jpeg"];
/// The least and the most times that a material can repeat its pictures.
pub const TILING_RANGE: [f32; 2] = [0.01, 100.0];
/// The most that the relief of a normal map can be multiplied by.
pub const MAX_NORMAL_STRENGTH: f32 = 4.0;
/// The flags of a material as a number, which old files keep and its content hashes.
const TWO_SIDED_BIT: u32 = 1;
const FLIP_GREEN_BIT: u32 = 2;
const TRANSPARENT_BIT: u32 = 4;

/// A texture that a material can have.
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

    /// Whether the slot takes one channel of its texture.
    pub fn is_single(self) -> bool {
        matches!(self, Self::Roughness | Self::Metal)
    }

    /// What the name of a texture made for this slot ends with.
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Color => "color",
            Self::Normal => "normal",
            Self::Roughness => "roughness",
            Self::Metal => "metallic",
        }
    }

    /// The kind of the texture that a picture makes for this slot. One that is not
    /// grey holds other things in its other channels, such as an ORM picture.
    pub fn kind_of(self, picture: &Picture) -> Kind {
        match self {
            Self::Color => Kind::Color,
            Self::Normal => Kind::Normal,
            Self::Roughness | Self::Metal if textures::is_gray(picture) => Kind::Grayscale,
            Self::Roughness | Self::Metal => Kind::Packed,
        }
    }
}

/// The texture of a slot.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Map {
    pub texture: TextureId,
    /// The channel that a slot of one value reads: red, green, blue or alpha. A
    /// texture that keeps the red alone is read there whatever this says.
    pub channel: u8,
}

/// The numbers of a PBR material. They multiply the pictures, where there are any.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Params {
    /// Linear.
    pub color: [f32; 3],
    pub metal: f32,
    pub roughness: f32,
    /// How much of the highlights of the Sun and of the lights the surface shows: 0 none.
    pub specular: f32,
    /// What the relief of the normal map is multiplied by.
    pub normal_strength: f32,
    /// How many times the pictures repeat across the texture coordinates of a mesh.
    pub tiling: [f32; 2],
    /// Texels whose alpha is under this are cut out. 0 cuts nothing.
    pub cutoff: f32,
    pub double_sided: bool,
    /// The normal map has its green going down, as Direct3D has it.
    pub flip_green: bool,
    /// Seen through: it covers what is behind it by `opacity` times the alpha of its colour.
    pub transparent: bool,
    pub opacity: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            color: [0.5; 3],
            metal: 0.0,
            roughness: 0.5,
            specular: 1.0,
            normal_strength: 1.0,
            tiling: [1.0; 2],
            cutoff: 0.0,
            double_sided: false,
            flip_green: false,
            transparent: false,
            // Seen only once `transparent` is, which then shows at once.
            opacity: 0.5,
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
        self.specular = unit(self.specular);
        self.normal_strength = self.normal_strength.clamp(0.0, MAX_NORMAL_STRENGTH);
        let [least, most] = TILING_RANGE;
        self.tiling = self.tiling.map(|times| times.clamp(least, most));
        self.cutoff = unit(self.cutoff);
        self.opacity = unit(self.opacity);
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
    pub fn map(&self, slot: Slot) -> Option<Map> {
        self.maps[slot as usize]
    }

    /// Gives a slot a texture or takes it away. A number that multiplies a first
    /// texture becomes 1, so that the texture shows as it is.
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
    /// their textures.
    pub fn content(&self) -> u64 {
        let params = &self.params;
        let mut out = crate::models::file::Writer::default();
        out.floats(&params.color);
        out.floats(&[params.metal, params.roughness, params.normal_strength]);
        out.floats(&params.tiling);
        out.floats(&[params.cutoff]);
        out.word(
            u32::from(params.double_sided) * TWO_SIDED_BIT
                + u32::from(params.flip_green) * FLIP_GREEN_BIT
                + u32::from(params.transparent) * TRANSPARENT_BIT,
        );
        // An opaque material hashes as it did before there were others.
        if params.transparent {
            out.floats(&[params.opacity]);
        }
        // As does one with all its highlights.
        if params.specular < 1.0 {
            out.floats(&[params.specular]);
        }
        for map in &self.maps {
            match map {
                Some(map) => {
                    out.word(u32::from(map.channel) + 1);
                    out.long(map.texture.bits());
                }
                None => out.word(0),
            }
        }
        crate::models::file::checksum(&out.0)
    }

    /// The material of the library that holds what a model holds of one of its own,
    /// whose pictures came from `source`. `add` puts a texture in the library, or
    /// finds the one that is already there.
    pub fn from_model(
        material: &model::Material,
        pictures: &[Picture],
        source: &str,
        mut add: impl FnMut(Slot, Texture) -> Result<TextureId, String>,
    ) -> Result<Self, String> {
        let params = Params {
            color: material.color,
            metal: material.metal,
            roughness: material.roughness,
            cutoff: material.cutoff,
            double_sided: material.double_sided,
            transparent: material.transparent,
            ..Params::default()
        };
        // An opaque material keeps the opacity of a new one, which its file does not hold.
        let params = Params {
            opacity: if material.transparent {
                material.opacity
            } else {
                params.opacity
            },
            ..params
        }
        .clamped();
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
        let mut map = |slot: Slot, picture: Option<&Picture>| -> Result<Option<Map>, String> {
            let Some(picture) = picture else {
                return Ok(None);
            };
            let mut texture = Texture::new(source, picture, slot.kind_of(picture))?;
            if slot == Slot::Color {
                texture.coverage = params.cutoff;
            }
            Ok(Some(Map {
                texture: add(slot, texture)?,
                channel: 0,
            }))
        };
        Ok(Self {
            params,
            maps: [
                map(Slot::Color, of(material.color_map))?,
                map(Slot::Normal, of(material.normal_map))?,
                map(Slot::Roughness, gray(1).as_ref())?,
                map(Slot::Metal, gray(2).as_ref())?,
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
            cast_shadows: true,
            shadow_lod_bias: 0,
        },
        min: Vec3::new(-1.0, 0.0, -1.0),
        max: Vec3::new(1.0, 2.0, 1.0),
        bones: Vec::new(),
        levels: vec![level],
        materials: vec![model::Material::default()],
        pictures: Vec::new(),
        made_levels: 0,
    }
}
