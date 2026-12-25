//! The cache of the assets in the form that the GPU takes, made from the content when
//! it is first asked for. An entry is named by the hash of all that it is made from, so
//! that what changes gets another one and nothing has to be told that it is stale. The
//! folder can be deleted at any time. CPU only, no Direct3D.

use crate::{
    biomes::{self, biome::TreeKind},
    content,
    ecs::id::ModelId,
    models::{
        self,
        file::{write, Reader, Writer},
        model::Model,
        settings::{self, Settings},
        usd,
    },
    textures::{self, cook::Cooked, Format},
    trees::{
        self,
        map_mesh::{map_trees, MapMesh, MapTrees, MapVertex},
        params::{ConiferParams, Field},
        texture::Texture,
    },
};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// What a cache is made for. Another platform would keep its own beside it.
const PLATFORM: &str = "windows-d3d12";
const MAGIC: &[u8; 8] = b"RGCOOKED";
/// Changes when what is cooked from the same texture does.
const TEXTURE_VERSION: u32 = 1;
const TEXTURE_EXTENSION: &str = "tex";
/// Changes when what is imported from the same file does.
const MODEL_VERSION: u32 = 2;
/// Changes when what is grown from the same parameters does.
const TREE_VERSION: u32 = 1;
const TREE_EXTENSION: &str = "tree";
/// The floats of a vertex of a conifer.
const VERTEX_FLOATS: usize = 12;
/// The formats, by the number that an entry gives them.
const FORMATS: [Format; 7] = [
    Format::Rgba8,
    Format::R8,
    Format::Bc1,
    Format::Bc3,
    Format::Bc4,
    Format::Bc5,
    Format::Bc7,
];

/// The folder of the cache: `RG_CACHE`, or else `.cache` beside the content folder.
pub fn root() -> Option<PathBuf> {
    if let Some(folder) = env::var_os("RG_CACHE") {
        return Some(folder.into());
    }
    let content = content::root()?;
    Some(content.parent()?.join(".cache").join(PLATFORM))
}

/// Where this machine keeps the path that a model was imported from, which the text of
/// the model does not say: it would be that of one machine.
pub fn origin_file(cache: &Path, id: ModelId) -> PathBuf {
    cache.join(format!("{:016x}.origin", id.bits()))
}

/// Keeps where a model came from, for Import again. Nothing else depends on it.
pub fn remember_origin(cache: &Path, id: ModelId, source: &Path) {
    let written = fs::create_dir_all(cache).and_then(|()| {
        fs::write(
            origin_file(cache, id),
            source.as_os_str().as_encoded_bytes(),
        )
    });
    if let Err(error) = written {
        eprintln!(
            "Could not remember where {} is from: {error}",
            source.display()
        );
    }
}

fn encode(cooked: &Cooked) -> Vec<u8> {
    let mut out = Writer::default();
    out.0.extend(MAGIC);
    let format = FORMATS.iter().position(|&format| format == cooked.format);
    out.count(format.unwrap_or_default());
    out.word(u32::from(cooked.srgb));
    out.word(cooked.size[0]);
    out.word(cooked.size[1]);
    out.word(cooked.levels);
    out.0.extend_from_slice(&cooked.data);
    out.0
}

/// What an entry holds, if it is whole.
fn decode(bytes: &[u8]) -> Result<Cooked, String> {
    let mut entry = Reader(bytes);
    if entry.take(MAGIC.len())? != MAGIC {
        return Err("It is not an entry of the cache.".into());
    }
    let format = *FORMATS
        .get(entry.word()? as usize)
        .ok_or("Its format is not known.")?;
    let srgb = entry.word()? != 0;
    let size = [entry.word()?, entry.word()?];
    let levels = entry.word()?;
    if size.contains(&0) || !(1..=32).contains(&levels) {
        return Err("It is damaged.".into());
    }
    // The upload reads as much as the levels take.
    let bytes: u64 = (0..levels)
        .map(|level| format.level_bytes(size.map(|side| (side >> level).max(1))))
        .sum();
    if entry.0.len() as u64 != bytes {
        return Err("It is cut short or damaged.".into());
    }
    Ok(Cooked {
        format,
        srgb,
        size,
        levels,
        data: entry.0.to_vec(),
    })
}

/// The texture of the file at `path` as the GPU takes it, from the cache if it is
/// there, or else made and kept. The flag says whether it had to be made.
pub fn texture(path: &Path, cache: Option<&Path>) -> Result<(Cooked, bool), String> {
    let source = textures::file::Source::read(path)?;
    let entry = cache.map(|cache| {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&TEXTURE_VERSION.to_le_bytes());
        source.hash(&mut hasher);
        let name = hasher.finalize().to_hex();
        cache.join(format!("{name}.{TEXTURE_EXTENSION}"))
    });
    let held = entry
        .as_ref()
        .and_then(|entry| decode(&fs::read(entry).ok()?).ok());
    if let Some(cooked) = held {
        return Ok((cooked, false));
    }
    let (_, texture) = source.texture()?;
    let cooked = textures::cook::cook(&texture)?;
    if let Some(entry) = entry {
        let kept = entry
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| write(&encode(&cooked), &entry));
        // It is drawn all the same, and cooked again the next time.
        if let Err(error) = kept {
            eprintln!("Could not keep {} in the cache: {error}", path.display());
        }
    }
    Ok((cooked, true))
}

/// Where the model of a USD file is kept: by all that it is made from. The materials of
/// the library that a model wears take the place of its own, pictures included, which
/// is why their names count.
fn model_entry(cache: &Path, source: &[u8], settings: &Settings) -> PathBuf {
    let mut worn: Vec<&str> = settings
        .materials
        .iter()
        .filter(|worn| worn.material.is_some())
        .map(|worn| worn.name.as_str())
        .collect();
    worn.sort_unstable();
    let mut hasher = blake3::Hasher::new();
    hasher.update(&MODEL_VERSION.to_le_bytes());
    for name in worn {
        hasher.update(name.as_bytes());
        hasher.update(&[0]);
    }
    hasher.update(&[0]);
    hasher.update(source);
    let name = hasher.finalize().to_hex();
    cache.join(format!("{name}.{}", models::file::EXTENSION))
}

/// Puts the model that was made of `source` in the cache, for the settings that it
/// has. The materials of the library are already in it.
pub fn keep_model(source: &Path, model: &Model, cache: Option<&Path>) {
    let Some(cache) = cache else {
        return;
    };
    let kept = fs::read(source).and_then(|bytes| {
        let entry = model_entry(cache, &bytes, &Settings::of(model));
        fs::create_dir_all(cache)?;
        models::file::save(model, &entry)
    });
    if let Err(error) = kept {
        eprintln!("Could not keep {} in the cache: {error}", source.display());
    }
}

/// The model of the `.model.toml` at `path`, its geometry from the cache if it is
/// there, or else made and kept. The flag says whether it had to be made.
pub fn model(path: &Path, cache: Option<&Path>) -> Result<(Model, bool), String> {
    let settings = settings::load(path)?;
    let source = settings::source_path(path).ok_or("The file of its geometry is missing.")?;
    let is_cooked = source
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(models::file::EXTENSION));
    // It is in the form of the cache already.
    if is_cooked {
        let mut model = models::file::load(&source)?;
        settings.apply(&mut model);
        return Ok((model, false));
    }
    let bytes = fs::read(&source).map_err(|error| error.to_string())?;
    let entry = cache.map(|cache| model_entry(cache, &bytes, &settings));
    let held = entry
        .as_ref()
        .and_then(|entry| models::file::load(entry).ok());
    let made = held.is_none();
    let mut model = match held {
        Some(model) => model,
        None => {
            let (mut model, _) = usd::import(&source, settings.id, settings.replaced())?;
            // The pictures of the materials that the library has are not kept.
            settings.link(&mut model);
            if let Some(entry) = entry {
                let kept = entry
                    .parent()
                    .map_or(Ok(()), fs::create_dir_all)
                    .and_then(|()| models::file::save(&model, &entry));
                if let Err(error) = kept {
                    eprintln!("Could not keep {} in the cache: {error}", path.display());
                }
            }
            model
        }
    };
    // The entry may be that of another model of the same file.
    settings.apply(&mut model);
    // What it is shown to come from is the file of the content.
    let name = source.file_name().unwrap_or_default();
    model.source = name.to_string_lossy().into_owned();
    Ok((model, made))
}

fn encode_trees(trees: &MapTrees) -> Vec<u8> {
    let mut out = Writer::default();
    out.0.extend(MAGIC);
    for mesh in &trees.levels {
        out.count(mesh.vertices.len());
        out.count(mesh.indices.len());
        for vertex in &mesh.vertices {
            out.floats(&vertex.position);
            out.floats(&vertex.normal);
            out.floats(&vertex.uv);
            out.floats(&[vertex.occlusion]);
            out.floats(&vertex.color);
        }
        for &index in &mesh.indices {
            out.word(index);
        }
    }
    let picture = &trees.billboard_picture;
    out.word(picture.size[0]);
    out.word(picture.size[1]);
    out.0.extend_from_slice(&picture.rgba);
    out.0
}

fn decode_mesh(entry: &mut Reader) -> Result<MapMesh, String> {
    let (vertices, indices) = (entry.word()? as usize, entry.word()? as usize);
    let bytes = vertices.checked_mul(4 * VERTEX_FLOATS);
    // Looked for before room is made for them.
    let bytes = entry.take(bytes.ok_or("It is damaged.")?)?;
    let vertices: Vec<MapVertex> = bytes
        .as_chunks::<{ 4 * VERTEX_FLOATS }>()
        .0
        .iter()
        .map(|vertex| {
            let value: [f32; VERTEX_FLOATS] =
                std::array::from_fn(|i| f32::from_le_bytes(vertex.as_chunks::<4>().0[i]));
            let [x, y, z, a, b, c, u, v, occlusion, red, green, blue] = value;
            MapVertex {
                position: [x, y, z],
                normal: [a, b, c],
                uv: [u, v],
                occlusion,
                color: [red, green, blue],
            }
        })
        .collect();
    let bytes = indices.checked_mul(4);
    let indices: Vec<u32> = entry
        .take(bytes.ok_or("It is damaged.")?)?
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&index| u32::from_le_bytes(index))
        .collect();
    if indices
        .iter()
        .any(|&index| index as usize >= vertices.len())
    {
        return Err("It is damaged.".into());
    }
    Ok(MapMesh { vertices, indices })
}

/// What an entry of a conifer holds, if it is whole.
fn decode_trees(bytes: &[u8]) -> Result<MapTrees, String> {
    let mut entry = Reader(bytes);
    if entry.take(MAGIC.len())? != MAGIC {
        return Err("It is not an entry of the cache.".into());
    }
    let mut levels = std::array::from_fn(|_| MapMesh::default());
    for level in &mut levels {
        *level = decode_mesh(&mut entry)?;
    }
    let size = [entry.word()?, entry.word()?];
    let bytes = 4 * u64::from(size[0]) * u64::from(size[1]);
    if entry.0.len() as u64 != bytes {
        return Err("It is cut short or damaged.".into());
    }
    Ok(MapTrees {
        levels,
        billboard_picture: Texture {
            size,
            rgba: entry.0.to_vec(),
        },
    })
}

/// The meshes and the picture of a conifer of the forest, from the cache if they are
/// there, or else grown and kept. The flag says whether they had to be grown.
pub fn conifer(params: &ConiferParams, cache: Option<&Path>) -> (MapTrees, bool) {
    let entry = cache.map(|cache| {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&TREE_VERSION.to_le_bytes());
        let mut params = params.clamped();
        params.visit(&mut |_, field| {
            let value = match field {
                Field::Number(value, ..) => value.to_bits(),
                Field::Count(value, ..) => *value,
            };
            hasher.update(&value.to_le_bytes());
        });
        let name = hasher.finalize().to_hex();
        cache.join(format!("{name}.{TREE_EXTENSION}"))
    });
    let held = entry
        .as_ref()
        .and_then(|entry| decode_trees(&fs::read(entry).ok()?).ok());
    if let Some(trees) = held {
        return (trees, false);
    }
    let trees = map_trees(params);
    if let Some(entry) = entry {
        let kept = entry
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| write(&encode_trees(&trees), &entry));
        if let Err(error) = kept {
            eprintln!("Could not keep a conifer in the cache: {error}");
        }
    }
    (trees, true)
}

/// What `cook_all` did.
#[derive(Default)]
pub struct Report {
    /// Cooked now.
    pub made: u32,
    /// Already there.
    pub there: u32,
    /// The files that could not be cooked, and why.
    pub failed: Vec<String>,
}

/// Puts in the cache all that the content needs and it does not hold yet.
pub fn cook_all(content: &Path, cache: &Path) -> Report {
    let mut report = Report::default();
    for (_, path) in content::files(content, textures::file::SUFFIX) {
        match texture(&path, Some(cache)) {
            Ok((_, true)) => report.made += 1,
            Ok((_, false)) => report.there += 1,
            Err(error) => report.failed.push(format!("{}: {error}", path.display())),
        }
    }
    for (_, path) in content::files(content, settings::SUFFIX) {
        match model(&path, Some(cache)) {
            Ok((_, true)) => report.made += 1,
            Ok((_, false)) => report.there += 1,
            Err(error) => report.failed.push(format!("{}: {error}", path.display())),
        }
    }
    // The conifers of the trees and of the biomes.
    let mut conifers = Vec::new();
    for (_, path) in content::files(content, trees::file::SUFFIX) {
        match trees::file::load(&path) {
            Ok(tree) => conifers.push(tree.params),
            Err(error) => report.failed.push(format!("{}: {error}", path.display())),
        }
    }
    for (_, path) in content::files(content, biomes::file::SUFFIX) {
        match biomes::file::load(&path) {
            Ok(biome) => conifers.extend(biome.trees.iter().filter_map(|tree| match tree.kind {
                TreeKind::Conifer { params, .. } => Some(params),
                TreeKind::Model { .. } => None,
            })),
            Err(error) => report.failed.push(format!("{}: {error}", path.display())),
        }
    }
    // Each one once, though several biomes may have it.
    let mut seen: Vec<ConiferParams> = Vec::new();
    for params in conifers {
        if !seen.contains(&params) {
            seen.push(params);
            match self::conifer(&params, Some(cache)) {
                (_, true) => report.made += 1,
                (_, false) => report.there += 1,
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ecs::id::TextureId,
        models::model::Picture,
        textures::{Kind, Texture},
    };

    /// A texture is cooked once, again when what it is made from changes, and again
    /// when its entry is damaged.
    #[test]
    fn a_texture_is_cooked_once() {
        let picture = Picture {
            size: [8, 8],
            rgba: (0..8 * 8 * 4).map(|i| (i % 253) as u8).collect(),
        };
        let mut texture = Texture::new("a.png", &picture, Kind::Color).unwrap();
        let id = TextureId::random();
        let folder = env::temp_dir().join(format!("rustgine-cache-{:x}", id.bits()));
        let (content, cache) = (folder.join("content"), folder.join("cache"));
        fs::create_dir_all(&content).unwrap();
        let path = content.join(format!("A{}", textures::file::SUFFIX));
        textures::file::save(id, &texture, &path).unwrap();

        let made = cook_all(&content, &cache);
        assert_eq!((made.made, made.there), (1, 0));
        let (cooked, made) = super::texture(&path, Some(&cache)).unwrap();
        assert!(!made);
        assert_eq!(cooked.data, textures::cook::cook(&texture).unwrap().data);

        texture.mipmaps = false;
        textures::file::save(id, &texture, &path).unwrap();
        let (cooked, made) = super::texture(&path, Some(&cache)).unwrap();
        assert!(made && cooked.levels == 1);

        for entry in fs::read_dir(&cache).unwrap() {
            fs::write(entry.unwrap().path(), MAGIC).unwrap();
        }
        assert!(super::texture(&path, Some(&cache)).unwrap().1);
        fs::remove_dir_all(folder).unwrap();
    }

    /// A conifer that the cache has is the one that was grown.
    #[test]
    fn a_conifer_is_grown_once() {
        let id = TextureId::random();
        let cache = env::temp_dir().join(format!("rustgine-conifer-{:x}", id.bits()));
        let params = ConiferParams::default();
        let (grown, made) = conifer(&params, Some(&cache));
        assert!(made);
        let (held, made) = conifer(&params, Some(&cache));
        assert!(!made);
        assert_eq!(encode_trees(&held), encode_trees(&grown));
        fs::remove_dir_all(cache).unwrap();
    }
}
