//! The tools of the Asset Library: its trees, biomes, models, materials and textures,
//! and the biome of the map. What they change is written at once, as the library does
//! for what the user changes in it, but for a tree or a biome that is open with edits of
//! the user's, which they leave alone unless told to lose them.

use super::{
    args::{described, rounded, Args, Setter},
    scene::absolute,
    Answer, Context, Outcome, Pending,
};
use crate::{
    biomes::biome::{
        Biome, BiomeTree, GrassLook, Plant, PlantShape, Skin, DEFAULT_TREE_DENSITY,
        MAX_ATLAS_CELLS, MAX_PLANTS,
    },
    cache,
    ecs::{component::Model as ModelComponent, id::ModelId},
    editor::{
        asset_tree::FolderId,
        assets::{bush_for, model_for, Asset},
        file_name::same_name,
        tree_editor,
        ui::{model_panel, Workspace},
        EditorState,
    },
    materials::{self, Map as TextureMap, Slot, SLOTS},
    mcp::Reply,
    models::{
        lods::{self, Auto, Lod, Origin},
        model::{Model, MAX_LEVELS},
        settings,
        solid::{Mode, Shape, MOST_SHAPES},
        voxels::Grid,
    },
    terrain::ground::Ground,
    textures::{self, Compression, Kind, KINDS},
    trees::params::{TreeParams, PRESETS},
};
use serde_json::{json, Map, Value};
use std::path::Path;

const KIND_WORKSPACES: [(&str, Workspace); 6] = [
    ("tree", Workspace::Trees),
    ("biome", Workspace::Biomes),
    ("model", Workspace::Models),
    ("material", Workspace::Materials),
    ("texture", Workspace::Textures),
    ("effect", Workspace::Effects),
];

fn workspace(kind: &str) -> Result<Workspace, String> {
    KIND_WORKSPACES
        .into_iter()
        .find(|(name, _)| *name == kind)
        .map(|(_, workspace)| workspace)
        .ok_or_else(|| "`kind` is tree, biome, model, material, texture or effect.".into())
}

/// The asset of a kind that has this name, in the same letter case if one has it so.
fn find(state: &EditorState, kind: &str, name: &str) -> Result<Asset, String> {
    let assets = state.assets(workspace(kind)?);
    let exact = |asset: &&Asset| state.asset_name(asset) == name;
    let cased = |asset: &&Asset| same_name(&state.asset_name(asset), name);
    assets
        .iter()
        .find(exact)
        .or_else(|| assets.iter().find(cased))
        .cloned()
        .ok_or_else(|| format!("There is no {kind} named {name}."))
}

/// The asset that `kind` and `name` say.
fn named(state: &EditorState, args: Args) -> Result<Asset, String> {
    find(state, args.name("kind")?, args.name("name")?)
}

/// Refuses to lose the edits of the user's to a tree or a biome, unless the client says
/// to.
fn may_lose(state: &EditorState, asset: &Asset, args: Args) -> Result<bool, String> {
    let lose = args.flag("discard_unsaved")? == Some(true);
    if state.is_asset_unsaved(asset) && !lose {
        return Err(format!(
            "The {} {} has edits that are not saved. Ask the user to save it, or whether to \
             set discard_unsaved.",
            asset.kind(),
            state.asset_name(asset)
        ));
    }
    Ok(lose)
}

fn folder_path(state: &EditorState, folder: Option<FolderId>) -> String {
    let mut names = Vec::new();
    let mut up = folder;
    while let Some(id) = up {
        names.extend(state.folders.name(id));
        up = state.folders.parent(id);
    }
    names.reverse();
    names.join("/")
}

/// The folder of a path such as "Rocks/Large", `None` being the top; `make` makes those
/// that are not there.
fn folder(state: &mut EditorState, path: &str, make: bool) -> Result<Option<FolderId>, String> {
    let mut at = None;
    for name in path.split(['/', '\\']).filter(|name| !name.is_empty()) {
        let found = state
            .folders
            .children(at)
            .into_iter()
            .find(|folder| same_name(&folder.name, name))
            .map(|folder| folder.id);
        at = Some(match found {
            Some(id) => id,
            None if make => {
                let id = state.folders.create(at)?;
                if let Err(error) = state.folders.rename(id, name) {
                    state.folders.remove(id)?;
                    return Err(error);
                }
                id
            }
            None => return Err(format!("There is no folder {path}.")),
        });
    }
    Ok(at)
}

/// The folder that `folder` names, made if it is not there; `None` if none is named.
fn asked_folder(state: &mut EditorState, args: Args) -> Result<Option<Option<FolderId>>, String> {
    args.text("folder")?
        .map(|path| folder(state, path, true))
        .transpose()
}

fn entry(state: &EditorState, asset: &Asset) -> Value {
    let mut entry = json!({
        "kind": asset.kind(),
        "name": state.asset_name(asset),
        "folder": folder_path(state, state.folder_of(asset)),
    });
    if state.is_asset_unsaved(asset) {
        entry["unsaved_changes"] = json!(true);
    }
    entry
}

pub fn list(context: &mut Context, args: Args) -> Answer {
    args.only(&["kind", "folder"])?;
    let state = &mut *context.state;
    let kind = args.text("kind")?;
    let only = match kind {
        Some(kind) => Some(workspace(kind)?),
        None => None,
    };
    let within = match args.text("folder")? {
        Some(path) => Some(folder(state, path, false)?),
        None => None,
    };
    let assets: Vec<Value> = state
        .all_assets()
        .into_iter()
        .filter(|(asset, _)| only.is_none_or(|only| asset.workspace() == only))
        .filter(|(asset, _)| within.is_none_or(|folder| state.folder_of(asset) == folder))
        .map(|(asset, _)| entry(state, &asset))
        .collect();
    let mut folders = Vec::new();
    let mut waiting: Vec<FolderId> = state.folders.children(None).iter().map(|f| f.id).collect();
    while let Some(id) = waiting.pop() {
        folders.push(folder_path(state, Some(id)));
        waiting.extend(state.folders.children(Some(id)).iter().map(|f| f.id));
    }
    folders.sort();
    Ok(Outcome::json(
        &json!({ "assets": assets, "folders": folders }),
    ))
}

fn tree_value(state: &EditorState, mut params: TreeParams) -> Value {
    let preset = params.preset_name();
    let mut values = Map::new();
    params.visit(&mut |key, field| {
        values.insert(key.to_owned(), described(field));
    });
    let presets: Vec<&str> = PRESETS.iter().map(|(name, _)| *name).collect();
    // The name of the material on each part of the bark, none for the generated one.
    let [trunk, branches] = params.materials().map(|worn| {
        worn.map(|id| {
            state
                .materials
                .name(id)
                .unwrap_or("Missing material")
                .to_owned()
        })
    });
    json!({
        "preset": preset,
        "presets": presets,
        "params": values,
        "trunk_material": trunk,
        "branch_material": branches,
    })
}

fn biome_value(state: &EditorState, biome: &Biome) -> Value {
    // The density of an entry of the undergrowth is the share of the ground that it covers.
    let entry_value = |entry: &BiomeTree, density: &str| {
        let model = state.models.name(entry.model);
        let mut value = json!({
            "name": entry.name,
            "model": model,
            "scale_min": rounded(entry.scale_min),
            "scale_max": rounded(entry.scale_max),
        });
        value[density] = json!(rounded(entry.density));
        // Its model was deleted from the library, so the forest grows nothing of it.
        if model.is_none() {
            value["missing"] = json!(true);
        }
        value
    };
    let models: Vec<Value> = (biome.trees.iter())
        .map(|entry| entry_value(entry, "density"))
        .collect();
    let undergrowth: Vec<Value> = (biome.undergrowth.iter())
        .map(|entry| entry_value(entry, "cover"))
        .collect();
    json!({
        "name": biome.name,
        "forest_density": rounded(biome.forest_density),
        "undergrowth_density": rounded(biome.undergrowth_density),
        "grass": {
            "density_percent": biome.grass.density_percent,
            "height_percent": biome.grass.height_percent,
            "color": biome.grass.color.map(rounded),
            "material": material_name(state, biome.grass.skin),
            "atlas": [biome.grass.skin.columns, biome.grass.skin.rows],
            "plants": plants_value(state, &biome.grass),
        },
        "models": models,
        "undergrowth": undergrowth,
    })
}

fn material_name(state: &EditorState, skin: Skin) -> Option<String> {
    let id = skin.material?;
    Some(
        state
            .materials
            .name(id)
            .unwrap_or("Missing material")
            .to_owned(),
    )
}

fn plants_value(state: &EditorState, grass: &GrassLook) -> Value {
    let plants = grass.plants.iter().flatten().map(|plant| {
        json!({
            "shape": plant.shape.key(),
            "share_percent": plant.share_percent,
            "cover_percent": plant.cover_percent,
            "patch_m": rounded(plant.patch_m),
            "height_m": rounded(plant.height_m),
            "width_m": rounded(plant.width_m),
            "color": plant.color.map(rounded),
            "heart": plant.heart.map(rounded),
            "material": material_name(state, plant.skin),
            "atlas": [plant.skin.columns, plant.skin.rows],
        })
    });
    plants.collect()
}

/// Takes the `material` and `atlas` of `args` into `skin`. An empty name is no material.
fn edit_skin(state: &EditorState, skin: &mut Skin, args: Args) -> Result<(), String> {
    if let Some(name) = args.text("material")? {
        skin.material = if name.is_empty() {
            None
        } else {
            let entries = state.materials.entries();
            let found = entries.iter().find(|entry| same_name(&entry.name, name));
            let found = found.ok_or_else(|| format!("There is no material named {name}."))?;
            Some(found.id)
        };
    }
    let atlas = args.list("atlas")?;
    if !atlas.is_empty() {
        let cells: Option<Vec<u64>> = atlas.iter().map(Value::as_u64).collect();
        let Some(&[columns, rows]) = cells.as_deref() else {
            return Err("`atlas` is [columns, rows].".into());
        };
        skin.columns = u32::try_from(columns).unwrap_or(MAX_ATLAS_CELLS);
        skin.rows = u32::try_from(rows).unwrap_or(MAX_ATLAS_CELLS);
    }
    Ok(())
}

/// The plant that an entry of `plants` describes.
fn plant_of(state: &EditorState, args: Args) -> Result<Plant, String> {
    args.only(&[
        "shape",
        "share_percent",
        "cover_percent",
        "patch_m",
        "height_m",
        "width_m",
        "color",
        "heart",
        "material",
        "atlas",
    ])?;
    let shape = args
        .text("shape")?
        .and_then(PlantShape::from_key)
        .ok_or("`shape` of a plant is \"blade\", \"leaf\" or \"flower\".")?;
    let mut plant = Plant::new(shape);
    plant.share_percent = args.count("share_percent")?.unwrap_or(plant.share_percent);
    plant.cover_percent = args.count("cover_percent")?.unwrap_or(plant.cover_percent);
    plant.patch_m = args.number("patch_m")?.unwrap_or(plant.patch_m);
    plant.height_m = args.number("height_m")?.unwrap_or(plant.height_m);
    plant.width_m = args.number("width_m")?.unwrap_or(plant.width_m);
    plant.color = args.color("color")?.unwrap_or(plant.color);
    plant.heart = args.color("heart")?.unwrap_or(plant.heart);
    edit_skin(state, &mut plant.skin, args)?;
    Ok(plant)
}

fn channel_name(channel: u8) -> &'static str {
    ["r", "g", "b", "a"][usize::from(channel.min(3))]
}

fn slot_key(slot: Slot) -> &'static str {
    match slot {
        Slot::Color => "base_color",
        Slot::Normal => "normal",
        Slot::Roughness => "roughness",
        Slot::Metal => "metallic",
    }
}

fn material_value(state: &EditorState, asset: &Asset) -> Result<Value, String> {
    let Asset::Material(id) = *asset else {
        return Err("It is not a material.".into());
    };
    let path = state.materials.path(id).ok_or("The material is missing.")?;
    let (_, material) = materials::file::load(&path)?;
    let p = material.params;
    let maps: Map<String, Value> = SLOTS
        .into_iter()
        .map(|slot| {
            let map = material.map(slot).map(|map| {
                json!({
                    "texture": state.textures.name(map.texture),
                    "channel": channel_name(map.channel),
                })
            });
            (slot_key(slot).to_owned(), json!(map))
        })
        .collect();
    Ok(json!({
        "color": p.color.map(rounded),
        "metallic": rounded(p.metal),
        "roughness": rounded(p.roughness),
        "specular": rounded(p.specular),
        "normal_strength": rounded(p.normal_strength),
        "tiling": p.tiling.map(rounded),
        "cutoff": rounded(p.cutoff),
        "double_sided": p.double_sided,
        "transparent": p.transparent,
        "opacity": rounded(p.opacity),
        "green_down": p.flip_green,
        "maps": maps,
        "used_by_models": state.models.users(id),
        "used_by_trees": state.trees_wearing(id),
    }))
}

const KIND_KEYS: [&str; 4] = ["color", "normal", "grayscale", "packed"];

fn compression_key(compression: Compression) -> &'static str {
    match compression {
        Compression::Auto => "auto",
        Compression::Bc1 => "bc1",
        Compression::Bc3 => "bc3",
        Compression::Bc4 => "bc4",
        Compression::Bc5 => "bc5",
        Compression::Bc7 => "bc7",
        Compression::Uncompressed => "none",
    }
}

fn kind_key(kind: Kind) -> &'static str {
    let at = KINDS.iter().position(|&known| known == kind);
    KIND_KEYS[at.unwrap_or(0)]
}

fn kind_named(name: &str) -> Result<Kind, String> {
    let at = KIND_KEYS.iter().position(|&known| known == name);
    at.map(|at| KINDS[at])
        .ok_or_else(|| "`type` is color, normal, grayscale or packed.".into())
}

fn texture_value(state: &EditorState, asset: &Asset) -> Result<Value, String> {
    let Asset::Texture(id) = *asset else {
        return Err("It is not a texture.".into());
    };
    let path = state.textures.path(id).ok_or("The texture is missing.")?;
    let (_, texture) = textures::file::load(&path)?;
    let allowed: Vec<&str> = (texture.kind.compressions().iter())
        .map(|&c| compression_key(c))
        .collect();
    Ok(json!({
        "type": kind_key(texture.kind),
        "compression": compression_key(texture.compression),
        "compressions_of_its_type": allowed,
        "mipmaps": texture.mipmaps,
        "cutout_coverage": rounded(texture.coverage),
        "size": texture.size,
        "has_alpha": texture.has_alpha,
        "gpu_format": texture.format().name(),
        "gpu_bytes": texture.gpu_bytes(),
        "source": texture.source,
        "picture_file": state.textures.picture(id),
        "used_by_materials": state.materials.users(id),
        "used_by_effects": state.effects.users(id),
    }))
}

fn read_model(state: &EditorState, id: ModelId) -> Result<Model, String> {
    let path = state.models.path(id).ok_or("The model is missing.")?;
    cache::model(&path, cache::root().as_deref()).map(|(model, _)| model)
}

/// The biomes, the entities and the map that show a model.
fn model_users(state: &EditorState, id: ModelId) -> Vec<String> {
    let mut users: Vec<String> = state
        .biomes
        .library
        .names()
        .iter()
        .filter(|name| {
            (state.current_biome(name)).is_ok_and(|biome| biome.models().any(|m| m == id))
        })
        .map(|name| format!("biome {name}"))
        .collect();
    for biome in state.map.ground.biomes.iter().flatten() {
        if biome.models().any(|model| model == id) {
            users.push(format!("biome {} of the map", biome.name));
        }
    }
    let entities = state.entities.components::<ModelComponent>();
    let shown = entities.filter(|(_, component)| component.model == Some(id));
    match shown.count() {
        0 => {}
        count => users.push(format!("{count} entities of the map")),
    }
    users
}

/// What a level of detail is made of, in a few words.
fn lod_value(lod: &Lod) -> String {
    match (lod.auto, &lod.origin) {
        (Some(Auto::Mesh), _) => "simplified from LOD 0".into(),
        (Some(Auto::Billboard), _) => format!("billboard, atlas {} wide", lod.atlas),
        (Some(Auto::Voxels), _) => {
            let grid = match lod.voxels.grid {
                Grid::Cubes(most) => format!("{most} cubes along the longest side"),
                Grid::Counts([across, up, along]) => format!("{across} x {up} x {along}"),
            };
            format!("voxels, {grid}")
        }
        (None, Origin::Level(level)) => format!("level {level} of the file of the model"),
        (None, Origin::File(name) | Origin::Path(name)) => name.clone(),
        (None, Origin::None) => "nothing yet: the level before".into(),
    }
}

fn model_value(state: &EditorState, asset: &Asset) -> Result<Value, String> {
    let Asset::Model(id) = *asset else {
        return Err("It is not a model.".into());
    };
    let path = state.models.path(id).ok_or("The model is missing.")?;
    let settings = settings::load(&path)?;
    let built = cache::build(&path, &settings, cache::root().as_deref())?;
    let model = built.model;
    let levels: Vec<Value> = model
        .levels
        .iter()
        .zip(&built.lods)
        .map(|(level, lod)| {
            json!({
                "vertices": level.vertices.len(),
                "triangles": level.triangles(),
                "made_of": lod_value(lod),
            })
        })
        .collect();
    let materials: Vec<Value> = model
        .own_materials()
        .map(|material| {
            let link = material.link.and_then(|id| state.materials.name(id));
            json!({ "name_in_model": material.name, "library_material": link })
        })
        .collect();
    Ok(json!({
        "source": model.source,
        "model_file": state.models.source(id),
        "size_m": (model.max - model.min).to_array().map(rounded),
        "levels": levels,
        "levels_end_m": model.distances.ends_m[..model.levels.len().saturating_sub(1)]
            .iter()
            .copied()
            .map(rounded)
            .collect::<Vec<_>>(),
        "hide_m": rounded(model.distances.hide_m.unwrap_or(0.0)),
        "cast_shadows": model.distances.cast_shadows,
        "shadow_lod_bias": model.distances.shadow_lod_bias,
        "billboard_lod": model.billboard_level().unwrap_or(0),
        "materials": materials,
        "collision": match settings.collision.mode {
            Mode::Auto => "auto",
            Mode::None => "none",
            Mode::Manual => "manual",
        },
        "collision_foliage": settings.collision.foliage,
        "collision_shapes": settings.collision.shapes.iter().map(shape_value).collect::<Vec<_>>(),
        "warnings": model.warnings,
        "used_by": model_users(state, id),
    }))
}

/// All that `get_asset` says of an asset.
fn value(state: &EditorState, asset: &Asset) -> Result<Value, String> {
    let mut value = match asset {
        Asset::Tree(name) => tree_value(state, state.current_tree(name)?),
        Asset::Biome(name) => biome_value(state, &state.current_biome(name)?),
        Asset::Model(_) => model_value(state, asset)?,
        Asset::Material(_) => material_value(state, asset)?,
        Asset::Texture(_) => texture_value(state, asset)?,
        Asset::Effect(id) => {
            let entry = (state.effects.get(*id)).ok_or("The effect is missing.")?;
            json!({
                "toml": crate::vfx::file::document(*id, &entry.effect).to_string(),
                "used_by": state.effect_users(*id),
            })
        }
    };
    let entry = entry(state, asset);
    for (key, about) in entry.as_object().into_iter().flatten() {
        value[key] = about.clone();
    }
    Ok(value)
}

pub fn get(context: &mut Context, args: Args) -> Answer {
    args.only(&["kind", "name"])?;
    let asset = named(context.state, args)?;
    Ok(Outcome::json(&value(context.state, &asset)?))
}

pub fn show(context: &mut Context, args: Args) -> Answer {
    args.only(&["kind", "name", "discard_unsaved"])?;
    let state = &mut *context.state;
    let asset = named(state, args)?;
    if let Some(open) = state.opened(asset.workspace()) {
        if open != asset {
            may_lose(state, &open, args)?;
        }
    }
    // It is opened here, so that the library asks nothing.
    state.open_asset(&asset)?;
    context.shell.show_asset(state, asset);
    Ok(Outcome::json(&json!({ "shown": true })))
}

const TREE_KEYS: [&str; 4] = ["preset", "params", "trunk_material", "branch_material"];
const MATERIAL_KEYS: [&str; 13] = [
    "color",
    "metallic",
    "roughness",
    "specular",
    "normal_strength",
    "tiling",
    "cutoff",
    "double_sided",
    "transparent",
    "opacity",
    "green_down",
    "maps",
    "name",
];
const TEXTURE_KEYS: [&str; 4] = ["type", "compression", "mipmaps", "cutout_coverage"];
const MODEL_KEYS: [&str; 9] = [
    "collision",
    "collision_foliage",
    "collision_shapes",
    "levels_end_m",
    "hide_m",
    "cast_shadows",
    "shadow_lod_bias",
    "billboard_lod",
    "materials",
];

/// Refuses values that are not those of the kind.
fn only_of(args: Args, keys: &[&str]) -> Result<(), String> {
    let mut known = vec!["kind", "name", "folder", "discard_unsaved"];
    known.extend_from_slice(keys);
    args.only(&known)
}

fn edit_tree(state: &EditorState, tree: &mut TreeParams, args: Args) -> Result<(), String> {
    if let Some(name) = args.text("preset")? {
        *tree = PRESETS
            .iter()
            .find(|(preset, _)| preset.eq_ignore_ascii_case(name))
            .map(|&(_, params): &(&str, TreeParams)| params.wearing(tree))
            .ok_or_else(|| format!("There is no preset named {name}."))?;
    }
    let keys = ["trunk_material", "branch_material"];
    for (key, worn) in keys.into_iter().zip(tree.materials_mut()) {
        let Some(name) = args.text(key)? else {
            continue;
        };
        *worn = match name {
            "" => None,
            name => match find(state, "material", name)? {
                Asset::Material(id) => Some(id),
                _ => return Err("It is not a material.".into()),
            },
        };
    }
    if let Some(params) = args.object("params")? {
        let mut setter = Setter::new(params);
        tree.visit(&mut |key, field| setter.field(key, field));
        setter.finish()?;
    }
    Ok(())
}

/// Changes the file of a material as `args` say.
fn edit_material(state: &mut EditorState, asset: &Asset, args: Args) -> Result<(), String> {
    let Asset::Material(id) = *asset else {
        return Err("It is not a material.".into());
    };
    let path = state.materials.path(id).ok_or("The material is missing.")?;
    let (id, mut material) = materials::file::load(&path)?;
    // The textures first: a first one sets the number that multiplies it, which the
    // values given here then replace.
    if let Some(maps) = args.object("maps")? {
        maps.only(&["base_color", "normal", "roughness", "metallic"])?;
        for slot in SLOTS {
            let key = slot_key(slot);
            if !maps.has(key) {
                continue;
            }
            let map = match maps.object(key)? {
                None => None,
                Some(map) => {
                    map.only(&["texture", "channel"])?;
                    let channel = match map.text("channel")? {
                        None => material.map(slot).map_or(0, |map| map.channel),
                        Some(name) => (0..4)
                            .find(|&channel| channel_name(channel) == name)
                            .ok_or("`channel` is r, g, b or a.")?,
                    };
                    let texture = match find(state, "texture", map.name("texture")?)? {
                        Asset::Texture(id) => id,
                        _ => return Err("It is not a texture.".into()),
                    };
                    Some(TextureMap { texture, channel })
                }
            };
            material.set_map(slot, map);
        }
    }
    let p = &mut material.params;
    p.color = args.color("color")?.unwrap_or(p.color);
    p.metal = args.number("metallic")?.unwrap_or(p.metal);
    p.roughness = args.number("roughness")?.unwrap_or(p.roughness);
    p.specular = args.number("specular")?.unwrap_or(p.specular);
    p.normal_strength = args.number("normal_strength")?.unwrap_or(p.normal_strength);
    p.cutoff = args.number("cutoff")?.unwrap_or(p.cutoff);
    p.double_sided = args.flag("double_sided")?.unwrap_or(p.double_sided);
    p.flip_green = args.flag("green_down")?.unwrap_or(p.flip_green);
    p.transparent = args.flag("transparent")?.unwrap_or(p.transparent);
    p.opacity = args.number("opacity")?.unwrap_or(p.opacity);
    let tiling = args.list("tiling")?;
    if !tiling.is_empty() {
        let tiling: Option<Vec<f32>> = tiling.iter().map(super::args::number).collect();
        p.tiling = match tiling.as_deref() {
            Some(&[u, v]) => [u, v],
            Some(&[both]) => [both; 2],
            _ => return Err("`tiling` is [u, v].".into()),
        };
    }
    material.params = material.params.clamped();
    let textures = &state.textures;
    let name_of = |id| textures.name(id).map(str::to_owned);
    materials::file::save(id, &material, &path, &name_of)
        .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
    state.materials.scan();
    Ok(())
}

fn edit_texture(state: &mut EditorState, asset: &Asset, args: Args) -> Result<(), String> {
    let Asset::Texture(id) = *asset else {
        return Err("It is not a texture.".into());
    };
    let path = state.textures.path(id).ok_or("The texture is missing.")?;
    let (id, mut texture) = textures::file::load(&path)?;
    if let Some(name) = args.text("type")? {
        texture.set_kind(kind_named(name)?);
    }
    if let Some(name) = args.text("compression")? {
        texture.compression = texture
            .kind
            .compressions()
            .iter()
            .copied()
            .find(|&known| compression_key(known) == name)
            .ok_or_else(|| {
                let allowed: Vec<&str> = (texture.kind.compressions().iter())
                    .map(|&c| compression_key(c))
                    .collect();
                format!(
                    "A {} texture takes {}.",
                    kind_key(texture.kind),
                    allowed.join(", ")
                )
            })?;
    }
    texture.mipmaps = args.flag("mipmaps")?.unwrap_or(texture.mipmaps);
    texture.coverage = args.within("cutout_coverage", [0.0, 1.0], texture.coverage)?;
    textures::file::save(id, &texture, &path)
        .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
    state.textures.scan();
    Ok(())
}

/// A shape of the collision of a model, as `get_asset` says it and `update_asset` takes it.
fn shape_value(shape: &Shape) -> Value {
    let list = |values: &[f32]| {
        values
            .iter()
            .map(|&value| rounded(value))
            .collect::<Vec<_>>()
    };
    match *shape {
        Shape::Capsule {
            at,
            bottom,
            top,
            radius,
        } => json!({
            "shape": "capsule",
            "at": list(&at.to_array()),
            "bottom_m": rounded(bottom),
            "top_m": rounded(top),
            "radius_m": rounded(radius),
        }),
        Shape::Box {
            center,
            size,
            turn_deg,
        } => json!({
            "shape": "box",
            "center": list(&center.to_array()),
            "size": list(&size.to_array()),
            "turn_deg": rounded(turn_deg),
        }),
        Shape::Relief { margin } => json!({ "shape": "relief", "margin_m": rounded(margin) }),
    }
}

fn shape_given(args: Args) -> Result<Shape, String> {
    /// The list of `N` numbers of `key`, or `default` without it.
    fn numbers<const N: usize>(
        args: Args,
        key: &str,
        default: [f32; N],
    ) -> Result<[f32; N], String> {
        if !args.has(key) {
            return Ok(default);
        }
        let given: Option<Vec<f32>> = args.list(key)?.iter().map(super::args::number).collect();
        given
            .and_then(|given| given.try_into().ok())
            .ok_or_else(|| format!("`{key}` is a list of {N} numbers."))
    }
    let number = |key, default| Ok::<_, String>(args.number(key)?.unwrap_or(default));
    let shape = match args.name("shape")? {
        "capsule" => {
            args.only(&["shape", "at", "bottom_m", "top_m", "radius_m"])?;
            Shape::Capsule {
                at: numbers(args, "at", [0.0; 2])?.into(),
                bottom: number("bottom_m", 0.0)?,
                top: number("top_m", 2.0)?,
                radius: number("radius_m", 0.3)?,
            }
        }
        "box" => {
            args.only(&["shape", "center", "size", "turn_deg"])?;
            Shape::Box {
                center: numbers(args, "center", [0.0, 0.5, 0.0])?.into(),
                size: numbers(args, "size", [1.0; 3])?.into(),
                turn_deg: number("turn_deg", 0.0)?,
            }
        }
        "relief" => {
            args.only(&["shape", "margin_m"])?;
            Shape::Relief {
                margin: number("margin_m", 0.0)?,
            }
        }
        _ => return Err("`shape` is capsule, box or relief.".into()),
    };
    Ok(shape.within_limits())
}

fn edit_model(state: &mut EditorState, asset: &Asset, args: Args) -> Result<(), String> {
    let Asset::Model(id) = *asset else {
        return Err("It is not a model.".into());
    };
    if state.models.is_busy(id) {
        return Err("The model is being imported or changed.".into());
    }
    let path = state.models.path(id).ok_or("The model is missing.")?;
    let mut settings = settings::load(&path)?;
    let model = read_model(state, id)?;
    if let Some(mode) = args.text("collision")? {
        settings.collision.mode = match mode {
            "auto" => Mode::Auto,
            "none" => Mode::None,
            "manual" => Mode::Manual,
            _ => return Err("`collision` is auto, none or manual.".into()),
        };
    }
    if let Some(foliage) = args.flag("collision_foliage")? {
        settings.collision.foliage = foliage;
    }
    if args.has("collision_shapes") {
        let given = args.list("collision_shapes")?;
        if given.len() > MOST_SHAPES {
            return Err(format!(
                "`collision_shapes` is at most {MOST_SHAPES} shapes."
            ));
        }
        settings.collision.shapes = (given.iter())
            .map(|value| shape_given(Args::new(value)?))
            .collect::<Result<_, _>>()?;
    }
    let ends = args.list("levels_end_m")?;
    if !ends.is_empty() {
        let ends: Option<Vec<f32>> = ends.iter().map(super::args::number).collect();
        let Some(ends) = ends.filter(|ends| ends.len() < MAX_LEVELS) else {
            let most = MAX_LEVELS - 1;
            return Err(format!("`levels_end_m` is at most {most} distances."));
        };
        // The levels whose distance is not given keep theirs.
        let mut all = model.distances.ends_m;
        for (end, given) in all.iter_mut().zip(&ends) {
            *end = given.max(0.0);
        }
        let used = model.levels.len().saturating_sub(1).max(ends.len());
        settings.levels_end_m = Some(all[..used].to_vec());
    }
    if let Some(hide) = args.number("hide_m")? {
        settings.hide_m = Some(hide.max(0.0));
    }
    if let Some(casts) = args.flag("cast_shadows")? {
        settings.cast_shadows = casts;
    }
    if let Some(bias) = args.number("shadow_lod_bias")? {
        let most = (MAX_LEVELS - 1) as f32;
        if bias.fract() != 0.0 || !(0.0..=most).contains(&bias) {
            return Err(format!("`shadow_lod_bias` is 0 to {most} levels."));
        }
        settings.shadow_lod_bias = bias as u32;
    }
    if let Some(level) = args.number("billboard_lod")? {
        let most = (MAX_LEVELS - 1) as f32;
        if level.fract() != 0.0 || !(0.0..=most).contains(&level) {
            return Err(format!("`billboard_lod` is 0 for none, or 1 to {most}."));
        }
        let level = (level > 0.0).then_some(level as u32);
        if settings.lods.is_empty() {
            settings.billboard_lod = level;
        } else {
            lods::set_billboard(&mut settings.lods, level.map(|level| level as usize));
        }
    }
    if let Some(given) = args.object("materials")? {
        // One entry for each material of the source, in its order.
        let mut worn: Vec<settings::Worn> = model
            .own_materials()
            .map(|material| settings::Worn {
                name: material.name.clone(),
                material: material.link,
                pictures: (settings.materials.iter())
                    .find(|worn| worn.name == material.name)
                    .map_or_else(Default::default, |worn| worn.pictures),
            })
            .collect();
        for (name, value) in given.entries() {
            let link = match value {
                Value::Null => None,
                value => {
                    let wanted = value.as_str().ok_or("A material is given by its name.")?;
                    match find(state, "material", wanted)? {
                        Asset::Material(id) => Some(id),
                        _ => return Err("It is not a material.".into()),
                    }
                }
            };
            let mut found = false;
            for entry in worn.iter_mut().filter(|entry| entry.name == *name) {
                entry.material = link;
                found = true;
            }
            if !found {
                return Err(format!("The model has no material named {name}."));
            }
        }
        settings.materials = worn;
    }
    let materials = &state.materials;
    let name_of = |id| materials.name(id).map(str::to_owned);
    settings::save(&settings, &path, &name_of)
        .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
    state.models.scan();
    Ok(())
}

pub fn update(context: &mut Context, args: Args) -> Answer {
    let state = &mut *context.state;
    let asset = named(state, args)?;
    match &asset {
        Asset::Tree(name) => {
            only_of(args, &TREE_KEYS)?;
            let mut tree = if may_lose(state, &asset, args)? {
                state.tree_editor.library.read(name)?
            } else {
                state.current_tree(name)?
            };
            edit_tree(state, &mut tree, args)?;
            state.write_tree(name, tree)?;
        }
        Asset::Biome(_) => return Err("A biome is changed with set_biome.".into()),
        Asset::Effect(_) => return Err("An effect is changed with set_effect.".into()),
        Asset::Material(_) => {
            only_of(args, &MATERIAL_KEYS)?;
            edit_material(state, &asset, args)?;
        }
        Asset::Texture(_) => {
            only_of(args, &TEXTURE_KEYS)?;
            edit_texture(state, &asset, args)?;
        }
        Asset::Model(_) => {
            only_of(args, &MODEL_KEYS)?;
            edit_model(state, &asset, args)?;
        }
    }
    Ok(Outcome::json(&value(state, &asset)?))
}

pub fn create(context: &mut Context, args: Args) -> Answer {
    let state = &mut *context.state;
    let kind = args.name("kind")?;
    let name = args.name("name")?;
    let asset = match kind {
        "tree" => {
            only_of(args, &TREE_KEYS)?;
            let mut tree = TreeParams::default();
            edit_tree(state, &mut tree, args)?;
            let into = asked_folder(state, args)?;
            let asset = Asset::Tree(state.tree_editor.library.add(name, tree)?);
            if let Some(into) = into {
                state.place_asset(&asset, into)?;
            }
            asset
        }
        "biome" => {
            args.only(&["kind", "name", "folder"])?;
            let into = asked_folder(state, args)?;
            let asset = Asset::Biome(state.biomes.library.add(name, Biome::default())?);
            if let Some(into) = into {
                state.place_asset(&asset, into)?;
            }
            asset
        }
        "material" => {
            only_of(args, &MATERIAL_KEYS)?;
            if find(state, "material", name).is_ok() {
                return Err(format!("There is already a material named {name}."));
            }
            let into = asked_folder(state, args)?;
            let id = state.materials.add()?;
            let asset = Asset::Material(id);
            // A mistake in the values leaves no material behind.
            let made = state
                .materials
                .rename(id, name)
                .and_then(|()| edit_material(state, &asset, args));
            if let Err(error) = made {
                state.materials.delete(id)?;
                return Err(error);
            }
            if let Some(into) = into {
                state.place_asset(&asset, into)?;
            }
            asset
        }
        _ => return Err("`kind` is tree, material or biome.".into()),
    };
    Ok(Outcome::json(&value(state, &asset)?))
}

pub fn rename(context: &mut Context, args: Args) -> Answer {
    args.only(&["kind", "name", "new_name"])?;
    let state = &mut *context.state;
    let asset = named(state, args)?;
    let renamed = state.rename_asset(&asset, args.name("new_name")?)?;
    Ok(Outcome::json(&entry(state, &renamed)))
}

pub fn duplicate(context: &mut Context, args: Args) -> Answer {
    args.only(&["kind", "name", "new_name"])?;
    let state = &mut *context.state;
    let asset = named(state, args)?;
    let mut copy = state.duplicate_asset(&asset)?;
    if let Some(name) = args.text("new_name")? {
        copy = state.rename_asset(&copy, name)?;
    }
    Ok(Outcome::json(&entry(state, &copy)))
}

pub fn delete(context: &mut Context, args: Args) -> Answer {
    args.only(&["kind", "name", "force"])?;
    let state = &mut *context.state;
    let asset = named(state, args)?;
    if args.flag("force")? != Some(true) {
        if state.is_asset_unsaved(&asset) {
            return Err("It has edits that are not saved. Ask the user, then set force.".into());
        }
        let users = match asset {
            Asset::Texture(id) => [state.materials.users(id), state.effects.users(id)].concat(),
            Asset::Material(id) => [state.models.users(id), state.trees_wearing(id)].concat(),
            Asset::Model(id) => model_users(state, id),
            Asset::Effect(id) => state.effect_users(id),
            // Nothing refers to a tree: what an export of it became is a model.
            Asset::Tree(_) | Asset::Biome(_) => Vec::new(),
        };
        if !users.is_empty() {
            return Err(format!(
                "It is used by: {}. Ask the user, then set force.",
                users.join(", ")
            ));
        }
    }
    let deleted = entry(state, &asset);
    state.delete_asset(&asset)?;
    Ok(Outcome::json(&json!({ "deleted": deleted })))
}

pub fn move_to(context: &mut Context, args: Args) -> Answer {
    args.only(&["kind", "name", "folder"])?;
    let state = &mut *context.state;
    let asset = named(state, args)?;
    let into = folder(state, args.name("folder")?, true)?;
    state.place_asset(&asset, into)?;
    Ok(Outcome::json(&entry(state, &asset)))
}

pub fn edit_folder(context: &mut Context, args: Args) -> Answer {
    args.only(&["action", "folder", "new_name", "into"])?;
    let state = &mut *context.state;
    let path = args.name("folder")?;
    let action = args.name("action")?;
    let found = folder(state, path, action == "create")?.ok_or("The top is not a folder.")?;
    match action {
        "create" => {}
        "rename" => state.folders.rename(found, args.name("new_name")?)?,
        "move" => {
            let into = folder(state, args.name("into")?, true)?;
            state.folders.move_folder(found, into)?;
        }
        "remove" => state.folders.remove(found)?,
        _ => return Err("`action` is create, rename, move or remove.".into()),
    }
    // Their files have moved.
    state.scan_libraries();
    let now = (action != "remove").then(|| folder_path(state, Some(found)));
    Ok(Outcome::json(&json!({ "folder": now })))
}

pub fn import_texture(context: &mut Context, args: Args) -> Answer {
    args.only(&["path", "type", "name", "folder"])?;
    let state = &mut *context.state;
    let path = absolute(args.name("path")?)?;
    let kind = args.text("type")?.map(kind_named).transpose()?;
    let into = asked_folder(state, args)?;
    let before = state.assets(Workspace::Textures);
    let id = state.textures.import(&path, |stem, picture| {
        kind.unwrap_or_else(|| textures::guess_kind(stem, picture))
    })?;
    let mut asset = Asset::Texture(id);
    // One that was there already keeps its name and its place.
    let added = !before.contains(&asset);
    if added {
        if let Some(name) = args.text("name")? {
            asset = state.rename_asset(&asset, name)?;
        }
        if let Some(into) = into {
            state.place_asset(&asset, into)?;
        }
    }
    let mut about = value(state, &asset)?;
    about["added"] = json!(added);
    Ok(Outcome::json(&about))
}

pub fn replace_picture(context: &mut Context, args: Args) -> Answer {
    args.only(&["name", "path"])?;
    let state = &mut *context.state;
    let asset = find(state, "texture", args.name("name")?)?;
    let path = absolute(args.name("path")?)?;
    let Asset::Texture(id) = asset else {
        return Err("It is not a texture.".into());
    };
    state.textures.select(id);
    state.textures.set_picture(&path)?;
    Ok(Outcome::json(&value(state, &asset)?))
}

pub fn import_model(context: &mut Context, args: Args) -> Answer {
    args.only(&["path", "name", "folder"])?;
    let state = &mut *context.state;
    if state.models.working().is_some() {
        return Err("A model is being imported. Import the next one after it.".into());
    }
    let path = absolute(args.name("path")?)?;
    if !path.is_file() {
        return Err(format!("There is no file {}.", path.display()));
    }
    let name = args.text("name")?.map(str::to_owned);
    let into = asked_folder(state, args)?;
    let deposit = state.materials.deposit(&state.textures)?;
    state.models.import(Path::new(&path), deposit)?;
    state.import_into = into.flatten();
    Ok(Outcome::Later(Pending::Import { name }))
}

pub fn reimport_model(context: &mut Context, args: Args) -> Answer {
    args.only(&["name"])?;
    let state = &mut *context.state;
    if state.models.working().is_some() {
        return Err("A model is being imported.".into());
    }
    let Asset::Model(id) = find(state, "model", args.name("name")?)? else {
        return Err("It is not a model.".into());
    };
    state.models.select(id);
    let deposit = state.materials.deposit(&state.textures)?;
    state.models.import_again(deposit)?;
    state.import_into = None;
    Ok(Outcome::Later(Pending::Import { name: None }))
}

/// The answer to an import of a model, once it has ended.
pub fn imported(context: &mut Context, name: Option<&str>) -> Option<Result<Reply, String>> {
    let state = &mut *context.state;
    if let Some(result) = model_panel::take_in_import(state) {
        return Some(result.and_then(|()| {
            let id = state.models.selected().ok_or("The model is missing.")?;
            let mut asset = Asset::Model(id);
            if let Some(name) = name {
                asset = state.rename_asset(&asset, name)?;
            }
            value(state, &asset).map(|value| Reply::json(&value))
        }));
    }
    if state.models.working().is_some() {
        return None;
    }
    // The panels took it in first, with what it said.
    Some(Ok(Reply::json(&json!({
        "done": true,
        "note": "Check with list_assets that the model is there.",
    }))))
}

pub fn export_tree(context: &mut Context, args: Args) -> Answer {
    args.only(&["name", "path", "overwrite"])?;
    let state = &mut *context.state;
    let Asset::Tree(name) = find(state, "tree", args.name("name")?)? else {
        return Err("It is not a tree.".into());
    };
    let path = absolute(args.name("path")?)?;
    let usdz = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("usdz"));
    if !usdz {
        return Err("The file of an export is a .usdz.".into());
    }
    if path.exists() && args.flag("overwrite")? != Some(true) {
        return Err(format!(
            "{} is there already. Ask the user, then set overwrite.",
            path.display()
        ));
    }
    let params = state.current_tree(&name)?;
    let content = state.tree_editor.content();
    tree_editor::write_usdz(&params, content, &path)?;
    Ok(Outcome::json(
        &json!({ "saved": path.display().to_string() }),
    ))
}

pub fn get_biome(context: &mut Context, args: Args) -> Answer {
    args.only(&["asset", "map"])?;
    let state = &*context.state;
    let biome = match (args.text("asset")?, args.text("map")?) {
        (Some(_), Some(_)) => return Err("Name a biome of the library or of the map.".into()),
        (Some(name), None) => {
            let Asset::Biome(name) = find(state, "biome", name)? else {
                return Err("It is not a biome.".into());
            };
            state.current_biome(&name)?
        }
        (None, Some(name)) => {
            let slot = map_biome(&state.map.ground, name)?;
            state.map.ground.biomes[slot].clone().unwrap_or_default()
        }
        (None, None) => {
            let biomes: Vec<Value> = (state.map.ground.biomes.iter().flatten())
                .map(|biome| biome_value(state, biome))
                .collect();
            return Ok(Outcome::json(&json!({ "biomes_of_the_map": biomes })));
        }
    };
    Ok(Outcome::json(&biome_value(state, &biome)))
}

/// Where the ground of the map keeps its biome of that name.
fn map_biome(ground: &Ground, name: &str) -> Result<usize, String> {
    (ground.biomes.iter())
        .position(|biome| {
            biome
                .as_ref()
                .is_some_and(|biome| same_name(&biome.name, name))
        })
        .ok_or_else(|| {
            format!("The map has no biome named {name}: give it to a layer with set_ground.")
        })
}

/// Sets the scales and the density of a model of a biome.
fn edit_entry(biome: &mut Biome, at: usize, args: Args) -> Result<(), String> {
    let entry = &mut biome.trees[at];
    entry.density = args.number("density")?.unwrap_or(entry.density);
    entry.scale_min = args.number("scale_min")?.unwrap_or(entry.scale_min);
    entry.scale_max = args.number("scale_max")?.unwrap_or(entry.scale_max);
    Ok(())
}

/// Changes a biome as `args` say.
fn edit_biome(state: &EditorState, biome: &mut Biome, args: Args) -> Result<(), String> {
    biome.forest_density = args
        .number("forest_density")?
        .unwrap_or(biome.forest_density);
    biome.undergrowth_density = args
        .number("undergrowth_density")?
        .unwrap_or(biome.undergrowth_density);
    if let Some(grass) = args.object("grass")? {
        grass.only(&[
            "density_percent",
            "height_percent",
            "color",
            "material",
            "atlas",
            "plants",
        ])?;
        let look = &mut biome.grass;
        look.density_percent = grass
            .count("density_percent")?
            .unwrap_or(look.density_percent);
        look.height_percent = grass
            .count("height_percent")?
            .unwrap_or(look.height_percent);
        look.color = grass.color("color")?.unwrap_or(look.color);
        edit_skin(state, &mut look.skin, grass)?;
        if grass.has("plants") {
            let plants = grass.list("plants")?;
            if plants.len() > MAX_PLANTS {
                return Err(format!("The grass holds at most {MAX_PLANTS} plants."));
            }
            look.plants = [None; MAX_PLANTS];
            for (place, plant) in look.plants.iter_mut().zip(plants) {
                *place = Some(plant_of(state, Args::new(plant)?)?);
            }
        }
    }
    if args.has("undergrowth") {
        let entries = args.list("undergrowth")?;
        biome.undergrowth.clear();
        for entry in entries {
            let entry = Args::new(entry)?;
            entry.only(&["model", "cover", "scale_min", "scale_max"])?;
            let asset = find(state, "model", entry.name("model")?)?;
            let Asset::Model(id) = asset else {
                return Err("It is not a model.".into());
            };
            let mut bush = bush_for(biome, &state.asset_name(&asset), id)?;
            bush.density = entry.number("cover")?.unwrap_or(bush.density);
            bush.scale_min = entry.number("scale_min")?.unwrap_or(bush.scale_min);
            bush.scale_max = entry.number("scale_max")?.unwrap_or(bush.scale_max);
            biome.undergrowth.push(bush);
        }
    }
    let at = |biome: &Biome, name: &str| {
        biome
            .trees
            .iter()
            .position(|tree| same_name(&tree.name, name))
            .ok_or_else(|| format!("The biome has no model named {name}."))
    };
    for name in args.list("remove")? {
        let name = name.as_str().ok_or("`remove` is a list of names.")?;
        let at = at(biome, name)?;
        biome.trees.remove(at);
    }
    for added in args.list("add")? {
        let added = Args::new(added)?;
        added.only(&["model", "density", "scale_min", "scale_max"])?;
        let asset = find(state, "model", added.name("model")?)?;
        let Asset::Model(id) = asset else {
            return Err("It is not a model.".into());
        };
        let entry = model_for(biome, &state.asset_name(&asset), id, DEFAULT_TREE_DENSITY)?;
        biome.trees.push(entry);
        edit_entry(biome, biome.trees.len() - 1, added)?;
    }
    for change in args.list("change")? {
        let change = Args::new(change)?;
        change.only(&["name", "density", "scale_min", "scale_max"])?;
        let at = at(biome, change.name("name")?)?;
        edit_entry(biome, at, change)?;
    }
    *biome = biome.clone().clamped();
    Ok(())
}

pub fn set_biome(context: &mut Context, args: Args) -> Answer {
    args.only(&[
        "asset",
        "map",
        "load",
        "forest_density",
        "undergrowth_density",
        "grass",
        "undergrowth",
        "add",
        "change",
        "remove",
        "discard_unsaved",
    ])?;
    let state = &mut *context.state;
    let load = args.text("load")?;
    let biome = match (args.text("asset")?, args.text("map")?) {
        (Some(name), None) => {
            if load.is_some() {
                return Err("`load` is for a biome of the map.".into());
            }
            let asset = find(state, "biome", name)?;
            let Asset::Biome(name) = &asset else {
                return Err("It is not a biome.".into());
            };
            let mut biome = if may_lose(state, &asset, args)? {
                state.biomes.library.read(name)?
            } else {
                state.current_biome(name)?
            };
            edit_biome(state, &mut biome, args)?;
            state.write_biome(name, biome.clone())?;
            biome
        }
        (None, Some(name)) => {
            let slot = map_biome(&state.map.ground, name)?;
            let mut ground = state.map.ground.clone();
            let mut biome = match load {
                Some(name) => {
                    let Asset::Biome(name) = find(state, "biome", name)? else {
                        return Err("It is not a biome.".into());
                    };
                    state.current_biome(&name)?
                }
                None => ground.biomes[slot].clone().unwrap_or_default(),
            };
            edit_biome(state, &mut biome, args)?;
            ground.biomes[slot] = Some(biome.clone());
            state.edit_ground(ground);
            state.history.commit_ground(&state.map);
            biome
        }
        _ => return Err("Name one biome: `asset` of the library or `map` of the map.".into()),
    };
    Ok(Outcome::json(&biome_value(state, &biome)))
}
