//! The textures of the library: a picture, what it holds, and how the GPU keeps it. The
//! materials refer to them. Each is a `.texture.toml` file of the content, beside its
//! picture, and is told apart by an identity that another name does not change. CPU only,
//! no Direct3D.

pub mod cook;
pub mod file;
pub mod old;

use crate::{
    ecs::id::TextureId,
    models::{
        file::{checksum, Writer},
        model::{words, Picture, MAX_PICTURE_SIDE},
        picture::{self, shrink, Content},
    },
};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Where the file of a texture is, for the renderer to load it from.
#[derive(Clone, PartialEq, Debug)]
pub struct TextureFile {
    pub path: PathBuf,
    /// Changes when the file does.
    pub revision: u64,
}

/// The textures of the library, by their identity.
pub type TextureFiles = HashMap<TextureId, TextureFile>;

/// What a texture holds, which says how it is filtered and compressed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Colours in sRGB, with the opacity in the alpha.
    Color,
    /// Normals in the space of the texture.
    Normal,
    /// One value: roughness, metal, a mask. It is read from the red of the picture.
    Grayscale,
    /// Values of their own in each channel, such as roughness and metal together.
    Packed,
}

pub const KINDS: [Kind; 4] = [Kind::Color, Kind::Normal, Kind::Grayscale, Kind::Packed];

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Color => "Color",
            Self::Normal => "Normal map",
            Self::Grayscale => "Grayscale",
            Self::Packed => "Packed channels",
        }
    }

    /// The compressions that suit it, `Auto` first.
    pub fn compressions(self) -> &'static [Compression] {
        use Compression::*;
        match self {
            Self::Color => &[Auto, Bc1, Bc3, Bc7, Uncompressed],
            Self::Normal => &[Auto, Bc5, Bc7, Uncompressed],
            Self::Grayscale => &[Auto, Bc4, Uncompressed],
            Self::Packed => &[Auto, Bc7, Bc1, Uncompressed],
        }
    }
}

/// How a texture is asked to be compressed on the GPU.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Compression {
    /// The one that suits what it holds.
    #[default]
    Auto,
    Bc1,
    Bc3,
    Bc4,
    Bc5,
    Bc7,
    Uncompressed,
}

impl Compression {
    /// In the order of the numbers of the file.
    const ALL: [Self; 7] = [
        Self::Auto,
        Self::Bc1,
        Self::Bc3,
        Self::Bc4,
        Self::Bc5,
        Self::Bc7,
        Self::Uncompressed,
    ];
}

/// How the texels of a texture are stored on the GPU.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Rgba8,
    R8,
    Bc1,
    Bc3,
    Bc4,
    Bc5,
    Bc7,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Self::Rgba8 => "RGBA 8",
            Self::R8 => "R 8",
            Self::Bc1 => "BC1",
            Self::Bc3 => "BC3",
            Self::Bc4 => "BC4",
            Self::Bc5 => "BC5",
            Self::Bc7 => "BC7",
        }
    }

    pub fn is_compressed(self) -> bool {
        !matches!(self, Self::Rgba8 | Self::R8)
    }

    /// Whether it keeps the red alone.
    pub fn is_single(self) -> bool {
        matches!(self, Self::R8 | Self::Bc4)
    }

    /// The bytes of a level of this size. A block format stores blocks of 4 x 4 texels,
    /// even for a level that is smaller than that.
    pub fn level_bytes(self, [width, height]: [u32; 2]) -> u64 {
        let texels = u64::from(width) * u64::from(height);
        let blocks = u64::from(width.div_ceil(4)) * u64::from(height.div_ceil(4));
        match self {
            Self::Rgba8 => 4 * texels,
            Self::R8 => texels,
            Self::Bc1 | Self::Bc4 => 8 * blocks,
            Self::Bc3 | Self::Bc5 | Self::Bc7 => 16 * blocks,
        }
    }
}

/// A texture, as its file holds it: the picture, and what is made of it.
#[derive(Clone, PartialEq, Debug)]
pub struct Texture {
    pub kind: Kind,
    pub compression: Compression,
    /// Whether smaller levels are made for it.
    pub mipmaps: bool,
    /// The alpha that a material cuts its colour out at: the smaller levels keep the
    /// share of the texels that pass it. 0 for a colour that is not cut out.
    pub coverage: f32,
    /// The name of the file that it came from. That one is not read again.
    pub source: String,
    pub size: [u32; 2],
    /// Whether some texel is not opaque.
    pub has_alpha: bool,
    /// The picture, as the bytes of a PNG or of a JPEG file. `size` is that of what
    /// the GPU gets, at most `MAX_PICTURE_SIDE` a side.
    pub picture: Arc<[u8]>,
}

impl Texture {
    pub fn new(source: &str, picture: &Picture, kind: Kind) -> Result<Self, String> {
        Ok(Self {
            kind,
            compression: Compression::Auto,
            mipmaps: true,
            coverage: 0.0,
            source: file_name_of(source),
            size: picture.size,
            has_alpha: has_alpha(picture),
            picture: picture::encode(picture)
                .map_err(|error| error.to_string())?
                .into(),
        })
    }

    /// The texture of a PNG or JPEG file, of the kind that `kind` finds for it. It
    /// keeps the bytes of the file, unless the picture is too large for the GPU.
    pub fn read(path: &Path, kind: impl FnOnce(&Picture) -> Kind) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        let decoded = picture::decode(&bytes)?;
        let kind = kind(&decoded);
        let source = path.to_string_lossy();
        if decoded.size.iter().any(|&side| side > MAX_PICTURE_SIDE) {
            let shrunk = shrink(decoded, content_of(kind, 0.0));
            return Self::new(&source, &shrunk, kind);
        }
        Ok(Self {
            kind,
            compression: Compression::Auto,
            mipmaps: true,
            coverage: 0.0,
            source: file_name_of(&source),
            size: decoded.size,
            has_alpha: has_alpha(&decoded),
            picture: bytes.into(),
        })
    }

    /// Changes what the texture holds. The compression that was chosen for what it
    /// held before may not suit it: it goes back to automatic.
    pub fn set_kind(&mut self, kind: Kind) {
        if self.kind != kind {
            self.kind = kind;
            self.compression = Compression::Auto;
        }
    }

    /// Whether the GPU can keep it in blocks: Direct3D asks for sides that are
    /// multiples of 4.
    pub fn fits_blocks(&self) -> bool {
        self.size.iter().all(|side| side % 4 == 0)
    }

    /// What the GPU stores it as.
    pub fn format(&self) -> Format {
        let single = self.kind == Kind::Grayscale;
        let asked = match self.compression {
            Compression::Auto => match self.kind {
                Kind::Color if !self.has_alpha => Format::Bc1,
                Kind::Color | Kind::Packed => Format::Bc7,
                Kind::Normal => Format::Bc5,
                Kind::Grayscale => Format::Bc4,
            },
            Compression::Bc1 => Format::Bc1,
            Compression::Bc3 => Format::Bc3,
            Compression::Bc4 => Format::Bc4,
            Compression::Bc5 => Format::Bc5,
            Compression::Bc7 => Format::Bc7,
            Compression::Uncompressed if single => Format::R8,
            Compression::Uncompressed => Format::Rgba8,
        };
        match asked {
            Format::Bc4 if !self.fits_blocks() => Format::R8,
            format if format.is_compressed() && !self.fits_blocks() => Format::Rgba8,
            format => format,
        }
    }

    /// How many levels the GPU has of it.
    pub fn levels(&self) -> u32 {
        if self.mipmaps {
            self.size[0].max(self.size[1]).max(1).ilog2() + 1
        } else {
            1
        }
    }

    pub fn level_size(&self, level: u32) -> [u32; 2] {
        self.size.map(|side| (side >> level).max(1))
    }

    /// The video memory that it takes, without what the driver adds.
    pub fn gpu_bytes(&self) -> u64 {
        let format = self.format();
        (0..self.levels())
            .map(|level| format.level_bytes(self.level_size(level)))
            .sum()
    }

    /// What tells two textures of the same content from others: what they hold and
    /// their picture, whatever their compression.
    pub fn content(&self) -> u64 {
        Self::content_of_parts(self.kind, self.coverage, checksum(&self.picture))
    }

    /// The same from what a file says, with the checksum of the bytes of its picture.
    fn content_of_parts(kind: Kind, coverage: f32, picture: u64) -> u64 {
        let mut out = Writer::default();
        out.word(kind as u32);
        out.floats(&[coverage]);
        out.long(picture);
        checksum(&out.0)
    }
}

/// How the smaller pictures of a texture are averaged.
fn content_of(kind: Kind, coverage: f32) -> Content {
    match kind {
        Kind::Color if coverage > 0.0 => Content::Cutout(coverage),
        Kind::Color => Content::Color,
        _ => Content::Data,
    }
}

fn has_alpha(picture: &Picture) -> bool {
    picture.rgba.as_chunks::<4>().0.iter().any(|t| t[3] < 255)
}

/// The name of a file without the folders that lead to it, which are those of one
/// computer.
fn file_name_of(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// Whether a picture is grey, give or take what JPEG does to it.
pub fn is_gray(picture: &Picture) -> bool {
    let texels = picture.rgba.as_chunks::<4>().0;
    texels
        .iter()
        .all(|&[r, g, b, _]| r.abs_diff(g) <= 4 && r.abs_diff(b) <= 4)
}

/// Whether most of a picture points out of its surface, as a normal map does.
fn looks_like_normals(picture: &Picture) -> bool {
    let texels = picture.rgba.as_chunks::<4>().0;
    let near_up = texels
        .iter()
        .filter(|&&[r, g, b, _]| b > 180 && r.abs_diff(128) < 90 && g.abs_diff(128) < 90);
    10 * near_up.count() > 9 * texels.len()
}

/// The kind that the picture of a file is likely to be, from the words of its name and
/// from what it shows.
pub fn guess_kind(name: &str, picture: &Picture) -> Kind {
    let words = words(name);
    let has = |known: &[&str]| words.iter().any(|word| known.contains(&word.as_str()));
    let single = || {
        if is_gray(picture) {
            Kind::Grayscale
        } else {
            Kind::Packed
        }
    };
    if has(&["normal", "normals", "nrm", "nor", "nml"]) {
        Kind::Normal
    } else if has(&["orm", "arm", "mra", "packed"]) {
        Kind::Packed
    } else if has(&[
        "rough",
        "roughness",
        "metal",
        "metallic",
        "metalness",
        "ao",
        "occlusion",
        "height",
        "mask",
        "gray",
        "grey",
    ]) {
        single()
    } else if looks_like_normals(picture) {
        Kind::Normal
    } else {
        Kind::Color
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texture(kind: Kind, size: [u32; 2], alpha: u8) -> Texture {
        let picture = Picture {
            size,
            rgba: [90, 90, 90, alpha].repeat((size[0] * size[1]) as usize),
        };
        Texture::new("a.png", &picture, kind).unwrap()
    }

    #[test]
    fn the_compression_follows_the_kind_and_the_alpha() {
        let format = |kind, alpha| texture(kind, [8, 8], alpha).format();
        assert_eq!(format(Kind::Color, 255), Format::Bc1);
        assert_eq!(format(Kind::Color, 128), Format::Bc7);
        assert_eq!(format(Kind::Normal, 255), Format::Bc5);
        assert_eq!(format(Kind::Grayscale, 255), Format::Bc4);
        assert_eq!(format(Kind::Packed, 255), Format::Bc7);
        // Direct3D takes blocks only for sides that are multiples of 4.
        assert_eq!(texture(Kind::Color, [6, 8], 255).format(), Format::Rgba8);
        assert_eq!(texture(Kind::Grayscale, [8, 2], 255).format(), Format::R8);
        // 8 x 8 in BC1: 4 blocks, then one block for each of the 3 smaller levels.
        let color = texture(Kind::Color, [8, 8], 255);
        assert_eq!((color.levels(), color.gpu_bytes()), (4, 7 * 8));
    }
}
