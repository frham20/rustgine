//! The cache of the assets in the form that the GPU takes, made from the content when
//! it is first asked for. An entry is named by the hash of all that it is made from, so
//! that what changes gets another one and nothing has to be told that it is stale. The
//! folder can be deleted at any time. CPU only, no Direct3D.

use crate::{
    biomes::{
        self,
        biome::{Source, TreeKind},
    },
    content,
    ecs::id::{MaterialId, ModelId, TextureId},
    materials::{self, Pbr, Slot},
    models::{
        self,
        file::{write, Reader, Writer},
        impostor::{self, Atlas, Frame, Surface},
        lods::{self, Auto, Lod, Origin},
        model::{Level, Material, Model, Picture},
        picture,
        settings::{self, Settings},
        simplify, usd,
        voxels::{self, Look, Voxelized, Voxels},
    },
    textures::{self, cook::Cooked, Format},
    trees::{
        self,
        bark::Assigned,
        map_model::map_model,
        params::{ConiferParams, Field},
    },
};
use std::{
    borrow::Cow,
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
const MODEL_VERSION: u32 = 3;
/// Changes when what is grown from the same parameters does.
const TREE_VERSION: u32 = 7;
/// Changes when the atlas of a billboard is drawn otherwise from the same model.
const BILLBOARD_VERSION: u32 = 5;
const BILLBOARD_EXTENSION: &str = "billboard.png";
/// Changes when a level is simplified otherwise from the same one.
const MESH_VERSION: u32 = 1;
const MESH_EXTENSION: &str = "mesh.rgmodel";
/// Changes when the same model is cut into voxels otherwise.
const VOXEL_VERSION: u32 = 3;
const VOXEL_EXTENSION: &str = "voxels.rgmodel";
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

/// A model of the library as it is drawn, and what each of its levels is made of.
pub struct Built {
    pub model: Model,
    /// The list of the text, or else the levels of the source as a list.
    pub lods: Vec<Lod>,
    /// How many levels the source has of its own.
    pub source_levels: usize,
    /// How many voxels each level is made of, 0 for one that is not of voxels.
    pub voxels: Vec<usize>,
    /// Whether something had to be made.
    pub made: bool,
}

/// The model of the `.model.toml` at `path`, from the cache where it can be, or else
/// made and kept. The flag says whether something had to be made.
pub fn model(path: &Path, cache: Option<&Path>) -> Result<(Model, bool), String> {
    let built = build(path, &settings::load(path)?, cache)?;
    Ok((built.model, built.made))
}

/// The model of the text at `path` as `settings` have it.
pub fn build(path: &Path, settings: &Settings, cache: Option<&Path>) -> Result<Built, String> {
    let source = settings::source_path(path).ok_or("The file of its geometry is missing.")?;
    let (mut model, mut made) = geometry(path, &source, settings, cache)?;
    let count = model.levels.len();
    let source_levels = count.saturating_sub(model.made_levels).max(1);
    let mut counts = Vec::new();
    let lods = if settings.lods.is_empty() {
        let lods = lods::default_of(count, model.made_levels, settings.billboard_lod);
        if let Some(last) = lods.last().filter(|lod| lod.auto == Some(Auto::Billboard)) {
            model.levels.truncate(lods.len() - 1);
            made |= billboard(&mut model, last.atlas, content::root().as_deref(), cache);
        }
        lods
    } else {
        made |= assemble(&mut model, path, settings, cache, &mut counts);
        settings.lods.clone()
    };
    // The distances of the levels that it has now.
    settings.space(&mut model);
    counts.resize(lods.len(), 0);
    Ok(Built {
        model,
        lods,
        source_levels,
        voxels: counts,
        made,
    })
}

/// Gives a model the levels that the list of `settings` says, in place of those of its
/// source, and says in `counts` how many voxels each is made of. Returns whether something
/// had to be made.
fn assemble(
    model: &mut Model,
    path: &Path,
    settings: &Settings,
    cache: Option<&Path>,
    counts: &mut Vec<usize>,
) -> bool {
    let from_source = std::mem::take(&mut model.levels);
    let own = from_source.len().saturating_sub(model.made_levels).max(1);
    model.made_levels = 0;
    model
        .warnings
        .retain(|warning| !warning.starts_with(usd::MADE_REMARK));
    let radius = (model.max - model.min).length() * 0.5;
    let distances = settings.distances(model.distances, settings.lods.len());
    model.levels.push(from_source[0].clone());
    let mut made = false;
    for (at, lod) in settings.lods.iter().enumerate().skip(1) {
        // What is drawn when the level cannot be had.
        let before = |model: &Model| model.levels[at - 1].clone();
        let level = match (lod.auto, &lod.origin) {
            (Some(Auto::Billboard), _) => {
                made |= billboard(model, lod.atlas, content::root().as_deref(), cache);
                continue;
            }
            (Some(Auto::Voxels), _) => {
                match voxel_level(model, lod.voxels, content::root().as_deref(), cache) {
                    Ok((voxelized, cut)) if voxelized.count > 0 => {
                        made |= cut;
                        counts.resize(at, 0);
                        counts.push(voxelized.count);
                        lods::append_voxels(model, voxelized);
                        continue;
                    }
                    result => {
                        let why = match result {
                            Err(error) => error,
                            Ok(_) => "No voxel holds enough of the model.".into(),
                        };
                        model
                            .warnings
                            .push(format!("LOD {at}: {why} LOD {} is drawn.", at - 1));
                        before(model)
                    }
                }
            }
            (Some(Auto::Mesh), _) => {
                let (level, simplified) = mesh(model, radius, distances.ends_m[at - 1], cache);
                made |= simplified;
                if level.indices.is_empty() {
                    model.warnings.push(format!(
                        "LOD {at}: nothing is left of the model at that distance, so LOD {} \
                         is drawn.",
                        at - 1
                    ));
                    before(model)
                } else {
                    level
                }
            }
            (None, Origin::Level(level)) if *level < own => from_source[*level].clone(),
            (None, Origin::Level(level)) => {
                model.warnings.push(format!(
                    "LOD {at}: the file of the model has no level {level}, so LOD {} is drawn.",
                    at - 1
                ));
                before(model)
            }
            (None, Origin::File(name)) => match level_file(path, name, settings, cache) {
                Ok((other, imported)) => {
                    made |= imported;
                    let size = (other.max - other.min).length() * 0.5;
                    if size > 1.5 * radius || radius > 1.5 * size {
                        model.warnings.push(format!(
                            "LOD {at}: {name} is not the size of LOD 0. Check its unit and \
                             its up axis."
                        ));
                    }
                    lods::taken(model, other)
                }
                Err(error) => {
                    model
                        .warnings
                        .push(format!("LOD {at}: {error} LOD {} is drawn.", at - 1));
                    before(model)
                }
            },
            (None, Origin::None) => before(model),
        };
        model.levels.push(level);
    }
    made
}

/// The model of the file `name` of a level, which is beside the text at `path`.
fn level_file(
    path: &Path,
    name: &str,
    settings: &Settings,
    cache: Option<&Path>,
) -> Result<(Model, bool), String> {
    let file = path.with_file_name(name);
    if !file.is_file() {
        return Err(format!("The file {name} is missing."));
    }
    geometry(path, &file, settings, cache)
}

/// The finest level of `model` simplified for the distance `start_m`, from the cache if
/// it is there, or else made and kept. The flag says whether it had to be made.
fn mesh(model: &Model, radius: f32, start_m: f32, cache: Option<&Path>) -> (Level, bool) {
    let finest = &model.levels[0];
    // What the simplification looks at in a material, and nothing of its pictures.
    let materials: Vec<Material> = model
        .materials
        .iter()
        .map(|material| Material {
            double_sided: material.double_sided,
            cutoff: material.cutoff,
            ..Material::default()
        })
        .collect();
    let entry = cache.map(|cache| {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&MESH_VERSION.to_le_bytes());
        hasher.update(&radius.to_le_bytes());
        hasher.update(&start_m.to_le_bytes());
        hash_level(&mut hasher, finest);
        for skin in &finest.skins {
            hasher.update(&skin.bones);
            hasher.update(&skin.weights);
        }
        for material in &materials {
            hasher.update(&[u8::from(material.double_sided || material.cutoff > 0.0)]);
        }
        cache.join(format!("{}.{MESH_EXTENSION}", hasher.finalize().to_hex()))
    });
    let held = entry
        .as_ref()
        .and_then(|entry| models::file::load(entry).ok())
        .and_then(|held| held.levels.into_iter().next());
    if let Some(level) = held {
        return (level, false);
    }
    let level = simplify::at_distance(finest, &materials, radius, start_m);
    if let Some(entry) = entry {
        let held = Model {
            id: model.id,
            source: String::new(),
            warnings: Vec::new(),
            distances: model.distances,
            min: model.min,
            max: model.max,
            bones: model.bones.clone(),
            levels: vec![level.clone()],
            materials,
            pictures: Vec::new(),
            made_levels: 0,
            tree_height_m: None,
        };
        let kept = entry
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| models::file::save(&held, &entry));
        if let Err(error) = kept {
            eprintln!("Could not keep a level of detail in the cache: {error}");
        }
    }
    (level, true)
}

/// Feeds `hasher` the shape of a level: its places, normals, texture coordinates and
/// triangles.
fn hash_level(hasher: &mut blake3::Hasher, level: &Level) {
    let floats = level
        .vertices
        .iter()
        .flat_map(|v| v.position.into_iter().chain(v.normal).chain(v.uv))
        .chain(level.shades.iter().copied());
    for value in floats {
        hasher.update(&value.to_le_bytes());
    }
    let words = level.indices.iter().copied().chain(
        level
            .parts
            .iter()
            .flat_map(|part| [part.material, part.first, part.count]),
    );
    for word in words {
        hasher.update(&word.to_le_bytes());
    }
}

/// The model of `source` with the settings of the text at `path`, without a billboard.
fn geometry(
    path: &Path,
    source: &Path,
    settings: &Settings,
    cache: Option<&Path>,
) -> Result<(Model, bool), String> {
    let is_cooked = source
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(models::file::EXTENSION));
    // It is in the form of the cache already.
    if is_cooked {
        let mut model = models::file::load(source)?;
        settings.apply(&mut model);
        return Ok((model, false));
    }
    let bytes = fs::read(source).map_err(|error| error.to_string())?;
    let entry = cache.map(|cache| model_entry(cache, &bytes, settings));
    let held = entry
        .as_ref()
        .and_then(|entry| models::file::load(entry).ok());
    let made = held.is_none();
    let mut model = match held {
        Some(model) => model,
        None => {
            let (mut model, _) = usd::import(source, settings.id, settings.replaced())?;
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

/// How the triangles of a material of a model look in the views of its billboard.
struct Worn {
    color: [f32; 3],
    tiling: [f32; 2],
    cutoff: f32,
    map: Map,
    roughness: f32,
    metal: f32,
    /// Pictures that multiply the two, and the channel that is read. Only the voxels
    /// look at them.
    roughness_map: Option<(Map, usize)>,
    metal_map: Option<(Map, usize)>,
}

/// Where the colours of a material come from.
enum Map {
    None,
    /// The picture at this place among those of the model.
    Own(usize),
    /// A texture of the library, which is only decoded if the atlas has to be drawn.
    Library(textures::file::Source),
}

/// The material of the library that `id` names, in the content folder `content`.
pub fn library_material(content: &Path, id: MaterialId) -> Option<Pbr> {
    content::files(content, materials::file::SUFFIX)
        .into_iter()
        .filter_map(|(_, path)| materials::file::load(&path).ok())
        .find_map(|(found, material)| (found == id).then_some(material))
}

/// The files of the texture of the library that `id` names.
pub fn library_texture(content: &Path, id: TextureId) -> Option<textures::file::Source> {
    let (_, path) = content::files(content, textures::file::SUFFIX)
        .into_iter()
        .find(|(_, path)| textures::file::load_header(path).is_ok_and(|(found, _)| found == id))?;
    textures::file::Source::read(&path).ok()
}

/// What each material of `model` looks like: the material of the library that it
/// refers to, or else what the model holds itself.
fn worn(model: &Model, content: Option<&Path>) -> Vec<Worn> {
    model
        .materials
        .iter()
        .map(|material| {
            // Another billboard of the model is no part of its finest level.
            if material.shading.of_a_made_level() {
                return Worn {
                    color: [0.0; 3],
                    tiling: [1.0; 2],
                    cutoff: 0.0,
                    map: Map::None,
                    roughness: 1.0,
                    metal: 0.0,
                    roughness_map: None,
                    metal_map: None,
                };
            }
            let linked = material.link.and_then(|id| library_material(content?, id));
            match linked {
                Some(linked) => {
                    let texture = |slot| {
                        let map = linked.map(slot)?;
                        let source = library_texture(content?, map.texture)?;
                        Some((Map::Library(source), usize::from(map.channel)))
                    };
                    Worn {
                        color: linked.params.color,
                        tiling: linked.params.tiling,
                        cutoff: linked.params.cutoff,
                        map: texture(Slot::Color).map_or(Map::None, |(map, _)| map),
                        roughness: linked.params.roughness,
                        metal: linked.params.metal,
                        roughness_map: texture(Slot::Roughness),
                        metal_map: texture(Slot::Metal),
                    }
                }
                None => {
                    let own = |picture: u32| Map::Own(picture as usize);
                    // The roughness is in the green, the metal in the blue.
                    let surface = |channel| Some((own(material.surface_map?), channel));
                    Worn {
                        color: material.color,
                        tiling: [1.0; 2],
                        cutoff: material.cutoff,
                        map: material.color_map.map_or(Map::None, own),
                        roughness: material.roughness,
                        metal: material.metal,
                        roughness_map: surface(1),
                        metal_map: surface(2),
                    }
                }
            }
        })
        .collect()
}

/// Feeds `hasher` the colours of a material: its numbers and its colour picture.
fn hash_worn(hasher: &mut blake3::Hasher, model: &Model, worn: &Worn) {
    let numbers = worn.color.into_iter().chain(worn.tiling);
    for value in numbers.chain([worn.cutoff]) {
        hasher.update(&value.to_le_bytes());
    }
    hash_map(hasher, model, &worn.map);
}

fn hash_map(hasher: &mut blake3::Hasher, model: &Model, map: &Map) {
    match map {
        Map::None => {
            hasher.update(&[0]);
        }
        Map::Own(picture) => {
            hasher.update(&[1]);
            if let Some(picture) = model.pictures.get(*picture) {
                hasher.update(&picture.rgba);
            }
        }
        Map::Library(source) => {
            hasher.update(&[2]);
            source.hash(hasher);
        }
    }
}

/// The picture of `map`, decoded if it is a texture of the library.
fn picture_of<'a>(model: &'a Model, map: &Map) -> Option<Cow<'a, Picture>> {
    match map {
        Map::None => None,
        Map::Own(picture) => model.pictures.get(*picture).map(Cow::Borrowed),
        Map::Library(source) => source.pixels().ok().map(Cow::Owned),
    }
}

/// The voxels of the finest level of `model`, from the cache if they are there, or else
/// made and kept. The flag says whether they had to be made.
fn voxel_level(
    model: &Model,
    voxels: Voxels,
    content: Option<&Path>,
    cache: Option<&Path>,
) -> Result<(Voxelized, bool), String> {
    let finest = &model.levels[0];
    let worn = worn(model, content);
    // Those of the billboards and of the voxels before this level do not count.
    let own = model.own_materials().count();
    let entry = cache.map(|cache| {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&VOXEL_VERSION.to_le_bytes());
        let (kind, counts) = match voxels.grid {
            voxels::Grid::Cubes(most) => (0, [most, 0, 0]),
            voxels::Grid::Counts(counts) => (1, counts),
        };
        let words = [kind, voxels.coverage, u32::from(voxels.smooth)];
        for word in words.into_iter().chain(counts) {
            hasher.update(&word.to_le_bytes());
        }
        hash_level(&mut hasher, finest);
        for skin in &finest.skins {
            hasher.update(&skin.bones);
            hasher.update(&skin.weights);
        }
        for worn in &worn[..own.min(worn.len())] {
            hash_worn(&mut hasher, model, worn);
            for value in [worn.roughness, worn.metal] {
                hasher.update(&value.to_le_bytes());
            }
            for map in [&worn.roughness_map, &worn.metal_map] {
                if let Some((map, channel)) = map {
                    hasher.update(&channel.to_le_bytes());
                    hash_map(&mut hasher, model, map);
                }
                hasher.update(&[u8::from(map.is_some())]);
            }
        }
        cache.join(format!("{}.{VOXEL_EXTENSION}", hasher.finalize().to_hex()))
    });
    let held = entry
        .as_ref()
        .and_then(|entry| models::file::load(entry).ok())
        .and_then(|held| {
            let count = held.source.parse().ok()?;
            let level = held.levels.into_iter().next()?;
            let mut pictures = held.pictures.into_iter();
            Some(Voxelized {
                level,
                color: pictures.next()?,
                surface: pictures.next()?,
                normals: pictures.next(),
                count,
            })
        });
    if let Some(voxelized) = held {
        return Ok((voxelized, false));
    }

    let pictures: Vec<[Option<Cow<Picture>>; 3]> = worn
        .iter()
        .map(|worn| {
            let map = |map: &Option<(Map, usize)>| {
                map.as_ref().and_then(|(map, _)| picture_of(model, map))
            };
            [
                picture_of(model, &worn.map),
                map(&worn.roughness_map),
                map(&worn.metal_map),
            ]
        })
        .collect();
    let looks: Vec<Look> = worn
        .iter()
        .zip(&pictures)
        .map(|(worn, [color, roughness, metal])| {
            let channel = |map: &Option<(Map, usize)>| map.as_ref().map_or(0, |(_, c)| *c);
            Look {
                surface: Surface {
                    color: worn.color,
                    map: color.as_deref(),
                    tiling: worn.tiling,
                    cutoff: worn.cutoff,
                    shaded: false,
                },
                roughness: worn.roughness,
                metal: worn.metal,
                roughness_map: roughness
                    .as_deref()
                    .map(|p| (p, channel(&worn.roughness_map))),
                metal_map: metal.as_deref().map(|p| (p, channel(&worn.metal_map))),
            }
        })
        .collect();
    let (min, max) = (model.min, model.max);
    let voxelized = voxels::voxelize(finest, &looks, [min, max], voxels)?;
    if let Some(entry) = entry {
        let held = Model {
            id: model.id,
            // How many voxels there are, which the mesh does not say.
            source: voxelized.count.to_string(),
            warnings: Vec::new(),
            distances: model.distances,
            min,
            max,
            bones: model.bones.clone(),
            levels: vec![voxelized.level.clone()],
            materials: vec![voxels::material(0, voxelized.normals.is_some())],
            pictures: [&voxelized.color, &voxelized.surface]
                .into_iter()
                .chain(&voxelized.normals)
                .cloned()
                .collect(),
            made_levels: 0,
            tree_height_m: None,
        };
        let kept = entry
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| models::file::save(&held, &entry));
        if let Err(error) = kept {
            eprintln!("Could not keep voxels in the cache: {error}");
        }
    }
    Ok((voxelized, true))
}

/// Where the atlas of the billboard of `model` is kept: by all that it is drawn from.
fn billboard_entry(cache: &Path, model: &Model, worn: &[Worn], width: u32) -> PathBuf {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&BILLBOARD_VERSION.to_le_bytes());
    hasher.update(&width.to_le_bytes());
    hash_level(&mut hasher, &model.levels[0]);
    for worn in worn {
        hash_worn(&mut hasher, model, worn);
    }
    let name = hasher.finalize().to_hex();
    cache.join(format!("{name}.{BILLBOARD_EXTENSION}"))
}

/// Draws the atlas of the billboard of `model` in `frame`.
fn draw_billboard(model: &Model, worn: Vec<Worn>, frame: &Frame, width: u32) -> Atlas {
    let (looks, maps): (Vec<_>, Vec<_>) = worn
        .into_iter()
        .map(|worn| ((worn.color, worn.tiling, worn.cutoff), worn.map))
        .unzip();
    // Those of the library are decoded first, and live as long as the drawing.
    let maps: Vec<Option<Cow<Picture>>> = maps.iter().map(|map| picture_of(model, map)).collect();
    let surfaces: Vec<Surface> = looks
        .into_iter()
        .zip(&maps)
        .map(|((color, tiling, cutoff), map)| Surface {
            color,
            map: map.as_deref(),
            tiling,
            cutoff,
            shaded: false,
        })
        .collect();
    impostor::atlas(&model.levels[0], &surfaces, frame, width)
}

/// The three pictures of an atlas as the cache keeps them, one above the other: the
/// colours, the light, then the sides, whose lines are taken two to a line of the others.
fn stacked(atlas: &Atlas) -> Picture {
    let [width, height] = atlas.color.size;
    Picture {
        size: [width, 2 * height + height / 4],
        rgba: [
            atlas.color.rgba.as_slice(),
            &atlas.light.rgba,
            &atlas.sides.rgba,
        ]
        .concat(),
    }
}

/// The atlas that `stacked` made a picture of.
fn unstacked(picture: Picture) -> Option<Atlas> {
    let [width, stacked] = picture.size;
    let height = width / 2;
    if stacked != 2 * height + height / 4 {
        return None;
    }
    let bytes = 4 * width as usize * height as usize;
    let mut color = picture.rgba;
    let mut light = color.split_off(bytes);
    let sides = light.split_off(bytes);
    let size = [width, height];
    Some(Atlas {
        color: Picture { size, rgba: color },
        light: Picture { size, rgba: light },
        sides: Picture {
            size: size.map(|side| side / 2),
            rgba: sides,
        },
    })
}

/// Gives `model` one more level, its billboard, whose atlas is `width` pixels wide and
/// comes from the cache if it is there, or else is drawn and kept. Returns whether it had
/// to be drawn.
fn billboard(model: &mut Model, width: u32, content: Option<&Path>, cache: Option<&Path>) -> bool {
    let frame = Frame::of(&model.levels[0]);
    let worn = worn(model, content);
    let entry = cache.map(|cache| billboard_entry(cache, model, &worn, width));
    let held = entry
        .as_ref()
        .and_then(|entry| unstacked(picture::decode(&fs::read(entry).ok()?).ok()?));
    let drawn = held.is_none();
    let atlas = held.unwrap_or_else(|| {
        let atlas = draw_billboard(model, worn, &frame, width);
        if let Some(entry) = entry {
            let kept = entry
                .parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| {
                    let bytes = picture::encode(&stacked(&atlas)).map_err(std::io::Error::other)?;
                    write(&bytes, &entry)
                });
            if let Err(error) = kept {
                eprintln!("Could not keep a billboard in the cache: {error}");
            }
        }
        atlas
    });
    impostor::append(model, &frame, atlas);
    drawn
}

/// The identity of the model of the conifer that `params` grow: of all that it is grown
/// from, the materials of its bark included, so that the same name the same model.
fn conifer_hash(params: &ConiferParams, bark: &[Option<Assigned>; 2]) -> blake3::Hash {
    let mut hasher = blake3::Hasher::new();
    // Told apart from the model of a file.
    hasher.update(b"conifer");
    hasher.update(&TREE_VERSION.to_le_bytes());
    let mut params = params.clamped();
    params.visit(&mut |_, field| {
        let value = match field {
            Field::Number(value, ..) => value.to_bits(),
            Field::Count(value, ..) => *value,
        };
        hasher.update(&value.to_le_bytes());
    });
    // Two materials are two parts of the model, whatever they look like.
    hasher.update(&[u8::from(params.trunk_material != params.branch_material)]);
    for bark in bark {
        hasher.update(&[u8::from(bark.is_some())]);
        if let Some(bark) = bark {
            bark.hash(&mut hasher);
        }
    }
    hasher.finalize()
}

fn id_of(hash: &blake3::Hash) -> ModelId {
    let mut bits = [0; 8];
    bits.copy_from_slice(&hash.as_bytes()[..8]);
    // Never zero, which names no model.
    ModelId::from_bits(u64::from_le_bytes(bits).max(1)).expect("an identity that is not zero")
}

/// The model of a conifer of the forest, from the cache if it is there, or else grown
/// and kept. The materials of its bark are those of the content folder `content`. The flag
/// says whether it had to be grown.
pub fn conifer(
    params: &ConiferParams,
    content: Option<&Path>,
    cache: Option<&Path>,
) -> (Model, bool) {
    let bark = Assigned::of(content, params);
    let hash = conifer_hash(params, &bark);
    let entry = cache.map(|cache| {
        let name = hash.to_hex();
        cache.join(format!("{name}.{}", models::file::EXTENSION))
    });
    let held = entry
        .as_ref()
        .and_then(|entry| models::file::load(entry).ok())
        .filter(|model| model.tree_height_m.is_some());
    if let Some(model) = held {
        return (model, false);
    }
    let bark = bark.map(|bark| bark.map(Assigned::bark));
    let model = map_model(id_of(&hash), params, bark);
    if let Some(entry) = entry {
        let kept = entry
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| models::file::save(&model, &entry));
        if let Err(error) = kept {
            eprintln!("Could not keep a conifer in the cache: {error}");
        }
    }
    (model, true)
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
    // The conifers of the trees, and those that a biome holds itself.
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
                TreeKind::Conifer {
                    source: Source::Own,
                    params,
                    ..
                } => Some(params),
                TreeKind::Conifer { .. } | TreeKind::Model { .. } => None,
            })),
            Err(error) => report.failed.push(format!("{}: {error}", path.display())),
        }
    }
    // Each one once, though several biomes may have it.
    let mut seen: Vec<ConiferParams> = Vec::new();
    for params in conifers {
        if !seen.contains(&params) {
            seen.push(params);
            if self::conifer(&params, Some(content), Some(cache)).1 {
                report.made += 1;
            } else {
                report.there += 1;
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
        let (grown, made) = conifer(&params, None, Some(&cache));
        assert!(made);
        let (held, made) = conifer(&params, None, Some(&cache));
        assert!(!made);
        assert_eq!(held, grown);
        fs::remove_dir_all(cache).unwrap();
    }
}
