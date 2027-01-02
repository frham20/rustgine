//! The tools of the whole of the scene: what is open, the camera, the undo, the files of
//! the maps and the sky.

use super::{
    args::{described, Args, Setter},
    Answer, Context, Outcome,
};
use crate::{
    atmosphere::Atmosphere,
    camera::Camera,
    clouds::{Shape, PRESETS},
    editor::{
        map_file, map_text,
        tools::{history::History, sculpt},
        ui::{file_menu, Workspace},
    },
    terrain::{
        map::{TerrainMap, DEFAULT_SIDE_M, DEFAULT_STEP_M, MAX_SIDE_M, MIN_SIDE_M},
        vista::VistaKind,
    },
};
use glam::{Vec2, Vec3};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// The most edits that one call undoes.
const MAX_STEPS: u32 = 100;

/// A path that a client gives. It has no folder of its own to start from.
pub fn absolute(path: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(path);
    if !path.is_absolute() {
        return Err(format!("{} is not an absolute path.", path.display()));
    }
    Ok(path)
}

fn metres(value: f32) -> Value {
    json!((f64::from(value) * 10.0).round() / 10.0)
}

pub fn vista_name(kind: VistaKind) -> &'static str {
    let known = VistaKind::ALL.iter().find(|(known, _)| *known == kind);
    known.map_or("", |(_, name)| name)
}

fn place(point: Vec3) -> Value {
    json!([metres(point.x), metres(point.y), metres(point.z)])
}

pub fn status(context: &mut Context, args: Args) -> Answer {
    args.only(&[])?;
    let state = &*context.state;
    let map = &state.map;
    let count = |workspace| state.assets(workspace).len();
    let camera = context.shell.view_camera(&state.entities);
    let biomes: Vec<Value> = (map.ground.biomes.iter().enumerate())
        .filter_map(|(slot, biome)| {
            let biome = biome.as_ref()?;
            let models: Vec<&str> = biome.trees.iter().map(|t| t.name.as_str()).collect();
            let undergrowth: Vec<&str> =
                biome.undergrowth.iter().map(|b| b.name.as_str()).collect();
            let layers: Vec<&str> = (map.ground.layers.iter())
                .filter(|layer| layer.biome.map(usize::from) == Some(slot))
                .map(|layer| layer.name.as_str())
                .collect();
            Some(json!({
                "name": biome.name,
                "models": models,
                "undergrowth": undergrowth,
                "layers": layers,
            }))
        })
        .collect();
    let layers: Vec<&str> = (map.ground.layers.iter())
        .map(|layer| layer.name.as_str())
        .collect();
    Ok(Outcome::json(&json!({
        "map": {
            "file": state.path.as_ref().map(|path| path.display().to_string()),
            "unsaved_changes": state.unsaved,
            "side_m": metres(map.side_m()),
            "spacing_m": map.step_m,
            "water_level": metres(map.water_level),
            "vista": vista_name(map.vista.kind),
            "trees_placed_by_hand": map.trees.placed.len(),
            "ground_layers": layers,
        },
        "biomes": biomes,
        "camera": {
            "position": place(camera.eye),
            "looks_toward": place(camera.forward()),
        },
        "library": {
            "trees": count(Workspace::Trees),
            "biomes": count(Workspace::Biomes),
            "models": count(Workspace::Models),
            "materials": count(Workspace::Materials),
            "textures": count(Workspace::Textures),
            "effects": count(Workspace::Effects),
            "content_folder": state.folders.root().map(|root| root.display().to_string()),
        },
        "entities": state.entities.len(),
        "playing": context.shell.playing.is_some(),
        "generating": state.generation_running(),
    })))
}

/// A point given as `[x, z]`, whose elevation is `above` the ground, or as `[x, y, z]`.
pub(super) fn point(
    args: Args,
    key: &str,
    map: &TerrainMap,
    above: f32,
) -> Result<Option<Vec3>, String> {
    let wrong = || format!("`{key}` must be [x, z] or [x, y, z] in metres.");
    let Some(value) = args.get(key) else {
        return Ok(None);
    };
    let numbers: Option<Vec<f32>> = value
        .as_array()
        .and_then(|list| list.iter().map(super::args::number).collect());
    match numbers.as_deref() {
        Some(&[x, z]) => {
            let ground = map.height_at(Vec2::new(x, z)).max(map.water_level);
            Ok(Some(Vec3::new(x, ground + above, z)))
        }
        Some(&[x, y, z]) => Ok(Some(Vec3::new(x, y, z))),
        _ => Err(wrong()),
    }
}

pub fn set_camera(context: &mut Context, args: Args) -> Answer {
    args.only(&["position", "target", "height_m", "frame_map"])?;
    let shell = &mut *context.shell;
    // A camera of the scene that the view looks through stays where it is.
    shell.through = None;
    if args.flag("frame_map")? == Some(true) {
        shell.frame_map(context.state);
    }
    let map = &context.state.map;
    let above = args.within("height_m", [1.0, 10_000.0], 100.0)?;
    let camera: &mut Camera = &mut shell.camera;
    if let Some(position) = point(args, "position", map, above)? {
        camera.eye = position;
    }
    if let Some(target) = point(args, "target", map, 0.0)? {
        camera.look_along(target - camera.eye);
    }
    Ok(Outcome::json(&json!({
        "position": place(camera.eye),
        "looks_toward": place(camera.forward()),
    })))
}

pub fn undo(context: &mut Context, args: Args) -> Answer {
    args.only(&["steps", "redo"])?;
    let redo = args.flag("redo")? == Some(true);
    let steps = args.count("steps")?.unwrap_or(1).clamp(1, MAX_STEPS);
    let state = &mut *context.state;
    let mut done = 0;
    while done < steps {
        if redo {
            if !state.history.can_redo() {
                break;
            }
            sculpt::travel(state, History::redo);
        } else {
            if !state.history.can_undo() {
                break;
            }
            sculpt::travel(state, History::undo);
        }
        done += 1;
    }
    Ok(Outcome::json(&json!({
        "steps": done,
        "can_undo": state.history.can_undo(),
        "can_redo": state.history.can_redo(),
    })))
}

/// Refuses to throw away a map that has unsaved changes, unless the client says so.
fn may_replace(context: &Context, args: Args) -> Result<(), String> {
    if context.state.unsaved && args.flag("discard_unsaved")? != Some(true) {
        return Err(
            "The map has unsaved changes. Save it with save_map, or ask the user and set \
             discard_unsaved."
                .into(),
        );
    }
    Ok(())
}

pub fn new_map(context: &mut Context, args: Args) -> Answer {
    args.only(&["side_m", "spacing_m", "discard_unsaved"])?;
    may_replace(context, args)?;
    let side = args.within("side_m", [MIN_SIDE_M, MAX_SIDE_M], DEFAULT_SIDE_M)?;
    let step = args.number("spacing_m")?.unwrap_or(DEFAULT_STEP_M);
    let map = TerrainMap::flat(side, step);
    let (side, step) = (map.side_m(), map.step_m);
    file_menu::replace(context.state, map, None);
    Ok(Outcome::json(
        &json!({ "side_m": metres(side), "spacing_m": step }),
    ))
}

pub fn open_map(context: &mut Context, args: Args) -> Answer {
    args.only(&["path", "discard_unsaved"])?;
    let path = absolute(args.name("path")?)?;
    may_replace(context, args)?;
    let (map, entities) = map_file::load(&path)
        .map_err(|error| format!("Could not open {}\n\n{error}", path.display()))?;
    let side = map.side_m();
    file_menu::replace(context.state, map, Some(path));
    context.state.entities = entities;
    Ok(Outcome::json(&json!({ "side_m": metres(side) })))
}

pub fn save_map(context: &mut Context, args: Args) -> Answer {
    args.only(&["path", "overwrite"])?;
    let current = context.state.path.clone();
    let path = match args.text("path")? {
        Some(path) => map_text::path_for(&absolute(path)?),
        None => current
            .clone()
            .filter(|path| map_text::path_for(path) == *path)
            .ok_or("The map has no .map.toml file yet: give a path.")?,
    };
    let other = current.as_deref() != Some(Path::new(&path));
    if other && path.exists() && args.flag("overwrite")? != Some(true) {
        return Err(format!(
            "{} is there already. Ask the user, then set overwrite.",
            path.display()
        ));
    }
    file_menu::save(context.state, path.clone())?;
    Ok(Outcome::json(
        &json!({ "saved": path.display().to_string() }),
    ))
}

fn atmosphere_values(mut atmosphere: Atmosphere) -> Map<String, Value> {
    let mut values = Map::new();
    atmosphere.visit(&mut |key, field| {
        values.insert(key.to_owned(), described(field));
    });
    values
}

pub fn get_atmosphere(context: &mut Context, args: Args) -> Answer {
    args.only(&[])?;
    let atmosphere = context.state.map.atmosphere;
    let presets: Vec<&str> = PRESETS.iter().map(|preset| preset.name).collect();
    let preset = PRESETS
        .iter()
        .find(|preset| preset.layers == atmosphere.clouds.layers);
    Ok(Outcome::json(&json!({
        "values": atmosphere_values(atmosphere),
        "cloud_presets": presets,
        "cloud_preset": preset.map(|preset| preset.name),
        "cloud_shapes": Shape::NAMES,
    })))
}

pub fn set_atmosphere(context: &mut Context, args: Args) -> Answer {
    args.only(&["cloud_preset", "values"])?;
    let before = context.state.map.atmosphere;
    let mut atmosphere = before;
    if let Some(name) = args.text("cloud_preset")? {
        let preset = PRESETS
            .iter()
            .find(|preset| preset.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("There is no cloud preset named {name}."))?;
        atmosphere.clouds.layers = preset.layers;
        atmosphere.clouds_enabled = true;
    }
    if let Some(values) = args.object("values")? {
        let mut setter = Setter::new(values);
        atmosphere.visit(&mut |key, field| setter.field(key, field));
        setter.finish()?;
    }
    let (old, new) = (atmosphere_values(before), atmosphere_values(atmosphere));
    let changed: Map<String, Value> = new
        .into_iter()
        .filter_map(|(key, new)| {
            let old = old.get(&key)?;
            (old["value"] != new["value"]).then(|| {
                let change = json!({ "was": old["value"], "now": new["value"] });
                (key, change)
            })
        })
        .collect();
    if atmosphere != before {
        context.state.map.atmosphere = atmosphere;
        context.state.unsaved = true;
    }
    Ok(Outcome::json(&json!({ "changed": changed })))
}
