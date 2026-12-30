//! `.texture.toml`: a texture as text, and its picture in a PNG or JPEG file: the one
//! of the same name beside it, or the one of the content that the text names.
//!
//! ```toml
//! version = 1
//! id = "51c09a77e2b4d310"
//! type = "color"            # color, normal, grayscale or packed
//! compression = "auto"      # auto or none
//! mipmaps = true
//! cutout_coverage = 0.0
//! source = "limestone.png"  # where it came from; not read again
//! picture = "Rocks/limestone.png"  # from the content folder; left out for the
//!                                  # file of the same name beside this one
//!
//! [windows]
//! compression = "bc7"       # bc1, bc3, bc4, bc5 or bc7, instead of auto
//! ```
//!
//! What a texture holds is said for every platform; the format of a platform is in a
//! table of its own. A picture larger than the GPU takes is shrunk when it is loaded.

use super::{has_alpha, Compression, Kind, Texture, KINDS};
use crate::{
    content,
    ecs::id::TextureId,
    models::{
        file::{checksum, write},
        model::{Picture, MAX_PICTURE_SIDE},
        picture,
    },
    text_file::{self, Reader},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use toml_edit::{DocumentMut, Item, Table};

pub const SUFFIX: &str = ".texture.toml";
const VERSION: u32 = 1;
/// The bytes that every PNG file starts with.
const PNG_MAGIC: &[u8] = b"\x89PNG";
const PLATFORM: &str = "windows";
/// The extensions that the picture of a texture can have.
pub const PICTURE_EXTENSIONS: [&str; 3] = ["png", "jpg", "jpeg"];

fn kind_key(kind: Kind) -> &'static str {
    match kind {
        Kind::Color => "color",
        Kind::Normal => "normal",
        Kind::Grayscale => "grayscale",
        Kind::Packed => "packed",
    }
}

fn format_key(compression: Compression) -> Option<&'static str> {
    match compression {
        Compression::Auto | Compression::Uncompressed => None,
        Compression::Bc1 => Some("bc1"),
        Compression::Bc3 => Some("bc3"),
        Compression::Bc4 => Some("bc4"),
        Compression::Bc5 => Some("bc5"),
        Compression::Bc7 => Some("bc7"),
    }
}

/// What the text of a file says, which is all of a texture but its picture.
struct Settings {
    id: TextureId,
    kind: Kind,
    compression: Compression,
    mipmaps: bool,
    coverage: f32,
    source: String,
    /// The path of its picture from the content folder, if it is not the file of the
    /// same name beside the text.
    picture: Option<String>,
}

fn document(id: TextureId, texture: &Texture, named: Option<&str>) -> DocumentMut {
    let mut out = text_file::new(VERSION);
    out["id"] = text_file::identity(id.bits());
    out["type"] = text_file::text(kind_key(texture.kind));
    out["compression"] = text_file::text(match texture.compression {
        Compression::Uncompressed => "none",
        _ => "auto",
    });
    out["mipmaps"] = text_file::flag(texture.mipmaps);
    out["cutout_coverage"] = text_file::number(texture.coverage);
    out["source"] = text_file::text(&texture.source);
    if let Some(named) = named {
        out["picture"] = text_file::text(named);
    }
    if let Some(format) = format_key(texture.compression) {
        let mut platform = Table::new();
        platform["compression"] = text_file::text(format);
        out[PLATFORM] = Item::Table(platform);
    }
    out
}

fn settings(document: &DocumentMut) -> Result<Settings, String> {
    let mut file = Reader::new(document);
    let id = file
        .identity("id")?
        .and_then(TextureId::from_bits)
        .ok_or("It has no `id`.")?;
    let name = file.text("type")?.ok_or("It has no `type`.")?;
    let kind = KINDS
        .into_iter()
        .find(|&kind| kind_key(kind) == name)
        .ok_or_else(|| file.wrong("type", "color, normal, grayscale or packed"))?;
    let mut compression = match file.text("compression")? {
        None | Some("auto") => Compression::Auto,
        Some("none") => Compression::Uncompressed,
        Some(_) => return Err(file.wrong("compression", "auto or none")),
    };
    let mut mipmaps = true;
    file.flag("mipmaps", &mut mipmaps)?;
    let mut coverage = 0.0;
    file.number("cutout_coverage", &mut coverage)?;
    let source = file.text("source")?.unwrap_or_default();
    let picture = file.text("picture")?;
    if picture.is_some_and(|written| !content::is_written(written)) {
        return Err(file.wrong("picture", "a path in the content folder"));
    }
    if let Some(mut platform) = file.table(PLATFORM)? {
        if let Some(format) = platform.text("compression")? {
            compression = kind
                .compressions()
                .iter()
                .copied()
                .find(|&known| format_key(known) == Some(format))
                .ok_or_else(|| platform.wrong("compression", "a format that suits the type"))?;
        }
        platform.finish()?;
    }
    file.finish()?;
    Ok(Settings {
        id,
        kind,
        compression,
        mipmaps,
        coverage: coverage.clamp(0.0, 1.0),
        source: source.to_owned(),
        picture: picture.map(str::to_owned),
    })
}

/// The name of the texture of the file at `path`.
fn name_of(path: &Path) -> &str {
    crate::content::name_of(path, SUFFIX).unwrap_or("texture")
}

/// The path that the text at `path` names its picture by, if it names it.
pub fn named_picture(path: &Path) -> Option<String> {
    let document = text_file::read(path, VERSION).ok()?;
    settings(&document).ok()?.picture
}

/// The picture that has the name of the text at `path`, if there is one.
pub fn own_picture(path: &Path) -> Option<PathBuf> {
    PICTURE_EXTENSIONS
        .iter()
        .map(|extension| path.with_file_name(format!("{}.{extension}", name_of(path))))
        .find(|picture| picture.is_file())
}

fn resolve(path: &Path, named: Option<&str>) -> Option<PathBuf> {
    match named {
        Some(named) => content::file_of(named).filter(|picture| picture.is_file()),
        None => own_picture(path),
    }
}

/// The picture of the texture of the text at `path`, if it is there.
pub fn picture_path(path: &Path) -> Option<PathBuf> {
    resolve(path, named_picture(path).as_deref())
}

/// The settings of the file at `path`, and where its picture is.
fn open(path: &Path) -> Result<(Settings, PathBuf), String> {
    let settings = settings(&text_file::read(path, VERSION)?)?;
    let picture = resolve(path, settings.picture.as_deref()).ok_or_else(|| {
        let name = name_of(path);
        match &settings.picture {
            Some(named) => format!("Its picture, {named}, is missing."),
            None => format!("Its picture, {name}.png or {name}.jpg, is missing."),
        }
    })?;
    Ok((settings, picture))
}

/// What a file says of its texture without its picture being read, which may be
/// missing where the text names it: the path can then be set right.
pub fn load_header(path: &Path) -> Result<(TextureId, Kind), String> {
    let settings = settings(&text_file::read(path, VERSION)?)?;
    if settings.picture.is_none() {
        open(path)?;
    }
    Ok((settings.id, settings.kind))
}

/// Has the text at `path` name its picture by `named`, or take the file of the same
/// name beside it. `source` is the file that the picture came from.
pub fn name_picture(path: &Path, named: Option<&str>, source: Option<&str>) -> Result<(), String> {
    let mut document = text_file::read(path, VERSION)?;
    settings(&document)?;
    match named {
        Some(named) => document["picture"] = text_file::text(named),
        None => {
            document.remove("picture");
        }
    }
    if let Some(source) = source {
        document["source"] = text_file::text(source);
    }
    text_file::save(path, &document)
        .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))
}

/// What the files of a texture hold, its picture not decoded.
pub struct Source {
    settings: Settings,
    picture: Vec<u8>,
}

impl Source {
    pub fn read(path: &Path) -> Result<Self, String> {
        let (settings, picture) = open(path)?;
        let picture = fs::read(picture).map_err(|error| error.to_string())?;
        Ok(Self { settings, picture })
    }

    /// Adds to `hasher` all that the form of the texture on the GPU is made from.
    pub fn hash(&self, hasher: &mut blake3::Hasher) {
        let settings = &self.settings;
        let compression = match settings.compression {
            Compression::Uncompressed => "none",
            compression => format_key(compression).unwrap_or("auto"),
        };
        for word in [kind_key(settings.kind), compression] {
            hasher.update(word.as_bytes());
            hasher.update(&[0]);
        }
        hasher.update(&[u8::from(settings.mipmaps)]);
        hasher.update(&settings.coverage.to_le_bytes());
        hasher.update(&self.picture);
    }

    /// The pixels of its picture.
    pub fn pixels(&self) -> Result<Picture, String> {
        picture::decode(&self.picture)
    }

    /// The texture, its picture decoded.
    pub fn texture(self) -> Result<(TextureId, Texture), String> {
        let decoded =
            picture::decode(&self.picture).map_err(|error| format!("Its picture: {error}"))?;
        let settings = self.settings;
        let texture = Texture {
            kind: settings.kind,
            compression: settings.compression,
            mipmaps: settings.mipmaps,
            coverage: settings.coverage,
            source: settings.source,
            size: shrunk(decoded.size),
            has_alpha: has_alpha(&decoded),
            picture: self.picture.into(),
        };
        Ok((settings.id, texture))
    }
}

/// The identity of a texture and what `Texture::content` says of it, without its
/// picture being decoded.
pub fn load_content(path: &Path) -> Result<(TextureId, u64), String> {
    let Source { settings, picture } = Source::read(path)?;
    let content = Texture::content_of_parts(settings.kind, settings.coverage, checksum(&picture));
    Ok((settings.id, content))
}

/// The sides of a picture once it is shrunk to what the GPU takes.
fn shrunk(mut size: [u32; 2]) -> [u32; 2] {
    while size[0].max(size[1]) > MAX_PICTURE_SIDE {
        size = size.map(|side| (side / 2).max(1));
    }
    size
}

pub fn load(path: &Path) -> Result<(TextureId, Texture), String> {
    Source::read(path)?.texture()
}

/// Writes the text of a texture, over its file if it has one, and its picture if that
/// is not the one of the file already. A picture that the text names is not its own,
/// and is not written.
pub fn save(id: TextureId, texture: &Texture, path: &Path) -> io::Result<()> {
    let named = named_picture(path);
    text_file::save(path, &document(id, texture, named.as_deref()))?;
    if named.is_some() {
        return Ok(());
    }
    let before = own_picture(path);
    let same = |there: Vec<u8>| there == *texture.picture;
    if before
        .as_ref()
        .is_some_and(|before| fs::read(before).is_ok_and(same))
    {
        return Ok(());
    }
    let extension = if texture.picture.starts_with(PNG_MAGIC) {
        "png"
    } else {
        "jpg"
    };
    let picture = path.with_file_name(format!("{}.{extension}", name_of(path)));
    write(&texture.picture, &picture)?;
    // A picture of the other format takes the place of the one that was there.
    match before.filter(|before| *before != picture) {
        Some(before) => fs::remove_file(before),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let folder = std::env::temp_dir().join(format!("rustgine-texture-{:x}", id.bits()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(format!("Rock normal{SUFFIX}"));
        save(id, &texture, &path).unwrap();
        let (header, content, read) = (load_header(&path), load_content(&path), load(&path));
        let picture = folder.join("Rock normal.png").is_file();
        assert_eq!(picture_path(&path), Some(folder.join("Rock normal.png")));
        fs::remove_dir_all(folder).unwrap();
        assert!(picture);
        assert_eq!(header.unwrap(), (id, Kind::Normal));
        assert_eq!(content.unwrap(), (id, texture.content()));
        assert_eq!(read.unwrap(), (id, texture));
    }
}
