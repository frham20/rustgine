//! The tools of the terrain: its relief, what lies beyond it, its ground and the trees
//! placed by hand.

use super::{
    args::{number, rounded, Args, Setter},
    picture,
    scene::vista_name,
    Answer, Context, Outcome, Pending,
};
use crate::{
    editor::{
        file_name::same_name,
        tools::{
            brush::{self, Brush, BrushTool},
            paint_tool, tree_tool,
        },
        ui::generator_panel,
        EditorState,
    },
    mcp::{Content, Reply},
    terrain::{
        generator::Preset,
        ground::{
            Ground, Layer, Look, Patches, BUILT_IN, LAYERS, PATCH_SIZE_RANGE, PLAIN_LOOK,
            REPEAT_RANGE, RULES,
        },
        map::{TerrainMap, MAX_SIDE_M, MAX_STEP_M, MIN_SIDE_M, MIN_STEP_M},
        trees::{Area, PlacedTree, ANY_SPECIES, MAX_PLACED},
        vista::{VistaKind, VistaParams},
    },
    trees::params::Field,
};
use glam::Vec2;
use serde_json::{json, Map, Value};

/// The most points of one call, and the largest disc.
const MAX_POINTS: usize = 2_000;
const MAX_RADIUS_M: f32 = 4_000.0;

fn disc_points(args: Args, map: &TerrainMap) -> Result<Vec<Vec2>, String> {
    let points = args.points("points")?;
    if points.is_empty() || points.len() > MAX_POINTS {
        return Err(format!("Give 1 to {MAX_POINTS} points."));
    }
    let half = map.side_m() * 0.5;
    if let Some(point) = points.iter().find(|p| p.abs().max_element() > half) {
        return Err(format!(
            "[{}, {}] is outside the map, which goes from {} to {half} in x and z.",
            point.x, point.y, -half
        ));
    }
    Ok(points)
}

/// Sets the vista by the names of its values.
fn set_vista(vista: &mut VistaParams, args: Args) -> Result<(), String> {
    args.only(&[
        "type",
        "seed",
        "height",
        "scale",
        "roughness",
        "blend",
        "foot_m",
        "depth_m",
        "shore_m",
    ])?;
    if let Some(name) = args.text("type")? {
        vista.kind = VistaKind::ALL
            .iter()
            .find(|(_, known)| known.eq_ignore_ascii_case(name))
            .map(|&(kind, _)| kind)
            .ok_or("`type` is mountains, hills, flat or water.")?;
    }
    vista.seed = args.count("seed")?.unwrap_or(vista.seed);
    for (key, value) in [
        ("height", &mut vista.height),
        ("scale", &mut vista.scale),
        ("roughness", &mut vista.roughness),
        ("blend", &mut vista.blend),
        ("foot_m", &mut vista.foot_m),
        ("depth_m", &mut vista.depth_m),
        ("shore_m", &mut vista.shore_m),
    ] {
        *value = args.number(key)?.unwrap_or(*value);
    }
    *vista = vista.clamped();
    Ok(())
}

pub fn generate(context: &mut Context, args: Args) -> Answer {
    args.only(&[
        "preset",
        "seed",
        "side_m",
        "spacing_m",
        "relief_m",
        "water_level",
        "erosion",
        "rivers",
        "vista",
    ])?;
    let state = &mut *context.state;
    let mut params = state.generator.clone();
    if let Some(preset) = args.text("preset")? {
        params.preset = match preset {
            "high_mountains" => Preset::HighMountains,
            "hills" => Preset::Hills,
            "plateau" => Preset::Plateau,
            _ => return Err("`preset` is high_mountains, hills or plateau.".into()),
        };
        params.relief_m = params.preset.typical_relief_m();
    }
    params.seed = args.count("seed")?.unwrap_or(params.seed);
    params.side_m = args.within("side_m", [MIN_SIDE_M, MAX_SIDE_M], params.side_m)?;
    params.step_m = args.within("spacing_m", [MIN_STEP_M, MAX_STEP_M], params.step_m)?;
    params.relief_m = args.within("relief_m", [50.0, 2_000.0], params.relief_m)?;
    params.water_level = args.within("water_level", [0.0, 500.0], params.water_level)?;
    if let Some(erosion) = args.object("erosion")? {
        let e = &mut params.erosion;
        let mut setter = Setter::new(erosion);
        for (key, value, min, max) in [
            ("carving", &mut e.carving, 0.0, 3.0),
            ("deposition", &mut e.deposition, 0.0, 2.0),
            ("rain", &mut e.rain, 0.0, 2.0),
            ("talus_deg", &mut e.talus_deg, 25.0, 60.0),
            ("cliffs", &mut e.cliffs, 0.0, 1.0),
            ("rock_variation", &mut e.rock_variation, 0.0, 1.0),
            ("lake_depth_m", &mut e.lake_depth_m, 0.5, 20.0),
        ] {
            setter.field(key, Field::Number(value, min, max));
        }
        setter.field("talus_passes", Field::Count(&mut e.talus_passes, 0, 100));
        setter.finish()?;
    }
    if let Some(rivers) = args.object("rivers")? {
        let r = &mut params.rivers;
        let mut setter = Setter::new(rivers);
        setter.field("size", Field::Number(&mut r.size, 0.0, 3.0));
        setter.field("source_km2", Field::Number(&mut r.source_km2, 0.02, 2.0));
        setter.finish()?;
    }
    if let Some(vista) = args.object("vista")? {
        set_vista(&mut params.vista, vista)?;
        // The panel gives its vista to the map at once.
        state.map.vista = params.vista;
    }
    state.generator = params;
    let installed = generator_panel::installed(state);
    generator_panel::start(state);
    Ok(Outcome::Later(Pending::Generation { installed }))
}

/// The answer to `generate`, once the map has been generated.
pub fn generated(context: &mut Context, installed: u32) -> Option<Result<Reply, String>> {
    let state = &mut *context.state;
    // The panels do this too, but they are not built while the window is minimised.
    generator_panel::take_in(state);
    if state.generation_running() {
        return None;
    }
    Some(if generator_panel::installed(state) == installed {
        Err("The generation was cancelled or failed; the map is unchanged.".into())
    } else {
        Ok(Reply::json(&statistics(&state.map)))
    })
}

fn statistics(map: &TerrainMap) -> Value {
    let (mut min, mut max, mut sum) = (f32::MAX, f32::MIN, 0.0_f64);
    let mut under = 0usize;
    for &height in map.heights.iter() {
        min = min.min(height);
        max = max.max(height);
        sum += f64::from(height);
        under += usize::from(height < map.water_level);
    }
    let count = map.heights.len().max(1);
    json!({
        "side_m": rounded(map.side_m()),
        "spacing_m": rounded(map.step_m),
        "water_level": rounded(map.water_level),
        "lowest_m": rounded(min),
        "highest_m": rounded(max),
        "mean_m": rounded((sum / count as f64) as f32),
        "share_under_water": rounded(under as f32 / count as f32),
    })
}

pub fn get(context: &mut Context, args: Args) -> Answer {
    args.only(&["points", "map"])?;
    let map = &context.state.map;
    let mut answer = statistics(map);
    if args.get("points").is_some() {
        let points: Vec<Value> = disc_points(args, map)?
            .into_iter()
            .map(|p| {
                let reach = map.step_m.max(2.0);
                let slope = Vec2::new(
                    map.height_at(p + Vec2::X * reach) - map.height_at(p - Vec2::X * reach),
                    map.height_at(p + Vec2::Y * reach) - map.height_at(p - Vec2::Y * reach),
                ) / (2.0 * reach);
                json!({
                    "at": [p.x, p.y],
                    "height_m": rounded(map.height_at(p)),
                    "slope_deg": rounded(slope.length().atan().to_degrees().round()),
                })
            })
            .collect();
        answer["points"] = json!(points);
    }
    let mut reply = Reply::json(&answer);
    if args.flag("map")? != Some(false) {
        reply.content.push(Content::Png(picture::map_view(map)?));
    }
    Ok(Outcome::Done(reply))
}

pub fn set(context: &mut Context, args: Args) -> Answer {
    args.only(&["water_level", "forest", "vista"])?;
    let state = &mut *context.state;
    let water = args.number("water_level")?.map(|w| w.clamp(0.0, 5_000.0));
    let forest = args.flag("forest")?;
    let mut vista = state.map.vista;
    if let Some(given) = args.object("vista")? {
        set_vista(&mut vista, given)?;
    }
    if vista != state.map.vista {
        state.map.vista = vista;
        state.generator.vista = vista;
        state.unsaved = true;
    }
    let water = water.unwrap_or(state.map.water_level);
    let forest = forest.unwrap_or(state.map.forest);
    if water != state.map.water_level || forest != state.map.forest {
        let mut map = state.map.clone();
        map.water_level = water;
        map.forest = forest;
        state.history.replace(&mut state.map, map);
        state.mark_replaced();
    }
    Ok(Outcome::json(&json!({
        "water_level": rounded(state.map.water_level),
        "forest": state.map.forest,
        "vista": vista_name(state.map.vista.kind),
    })))
}

pub fn sculpt(context: &mut Context, args: Args) -> Answer {
    args.only(&[
        "tool",
        "points",
        "radius_m",
        "amount_m",
        "strength",
        "falloff",
        "target_height_m",
    ])?;
    let state = &mut *context.state;
    let tool = match args.name("tool")? {
        "raise" => BrushTool::Raise,
        "lower" => BrushTool::Lower,
        "smooth" => BrushTool::Smooth,
        "flatten" => BrushTool::Flatten,
        "noise" => BrushTool::Noise,
        _ => return Err("`tool` is raise, lower, smooth, flatten or noise.".into()),
    };
    let points = disc_points(args, &state.map)?;
    // One application of a second: the brush moves the ground by its strength, or goes
    // toward its goal as far as it says.
    let strength = match tool {
        BrushTool::Raise | BrushTool::Lower | BrushTool::Noise => {
            args.within("amount_m", [0.0, 1_000.0], 10.0)?
        }
        BrushTool::Smooth | BrushTool::Flatten => {
            -(-args.within("strength", [0.0, 0.99], 0.8)?).ln_1p()
        }
    };
    let brush = Brush {
        enabled: true,
        tool,
        radius_m: args.within("radius_m", [1.0, MAX_RADIUS_M], 100.0)?,
        strength,
        falloff: args.within("falloff", [0.0, 1.0], 0.5)?,
        target_height: match args.number("target_height_m")? {
            Some(height) => height,
            None => state.map.height_at(points[0]),
        },
        seed: state.brush.seed,
    };
    let mut changed_any = false;
    for point in points {
        let area = brush::footprint(&state.map, &brush, point);
        state.history.touch(&state.map, area);
        let changed = state
            .map
            .edit_natural(|map| brush::apply(map, &brush, point, 1.0));
        changed_any |= !changed.is_empty();
        state.mark_region(changed);
    }
    state.history.commit(&state.map);
    Ok(Outcome::json(&json!({
        "changed": changed_any,
        "terrain": statistics(&state.map),
    })))
}

pub(super) fn find_layer(ground: &Ground, wanted: &str) -> Result<u8, String> {
    (ground.layers.iter())
        .find(|layer| same_name(&layer.name, wanted))
        .map(|layer| layer.slot)
        .ok_or_else(|| format!("There is no layer of the ground named {wanted}."))
}

fn layer_value(state: &EditorState, layer: &Layer) -> Value {
    let (look, material) = match layer.look {
        Look::BuiltIn(look) => (Some(BUILT_IN[look].key), None),
        Look::Color => (Some(PLAIN_LOOK), None),
        Look::Material(id) => {
            let name = state.materials.name(id);
            (None, Some(name.unwrap_or("(a material that is missing)")))
        }
    };
    let mut value = json!({
        "name": layer.name,
        "look": look,
        "material": material,
        "repeat_m": rounded(layer.repeat_m),
        "tint": layer.tint.map(rounded),
        "biome": layer.biome,
        "automatic": layer.automatic,
        "amount": rounded(layer.amount),
        "patches": {
            "size_m": rounded(layer.patches.size_m),
            "strength": rounded(layer.patches.strength),
        },
    });
    for (band, rule) in layer.rules.iter().zip(&RULES) {
        value[rule.key] = match band {
            None => Value::Null,
            Some(band) => json!({
                "from": rounded(band.from),
                "to": rounded(band.to),
                "fade": rounded(band.fade),
            }),
        };
    }
    value
}

fn ground_value(state: &EditorState) -> Value {
    let layers: Vec<Value> = (state.map.ground.layers.iter())
        .map(|layer| layer_value(state, layer))
        .collect();
    let rules: Map<String, Value> = RULES
        .iter()
        .map(|rule| {
            let about = json!({
                "range": rule.range.map(rounded),
                "fade_range": rule.fade_range.map(rounded),
                "help": rule.help,
            });
            (rule.key.to_owned(), about)
        })
        .collect();
    json!({ "layers": layers, "rules": rules })
}

pub fn get_ground(context: &mut Context, args: Args) -> Answer {
    args.only(&[])?;
    Ok(Outcome::json(&ground_value(context.state)))
}

/// The keys of a layer that `set_ground` takes, the names of the layers aside.
const LAYER_KEYS: [&str; 12] = [
    "look",
    "material",
    "repeat_m",
    "tint",
    "biome",
    "automatic",
    "amount",
    "patches",
    "altitude",
    "slope",
    "moisture",
    "relief",
];

/// Changes a layer as `args` say.
fn set_layer(state: &EditorState, layer: &mut Layer, args: Args) -> Result<(), String> {
    let before = layer.look;
    if let Some(name) = args.text("look")? {
        layer.look = match BUILT_IN.iter().position(|look| look.key == name) {
            Some(look) => Look::BuiltIn(look),
            None if name == PLAIN_LOOK => Look::Color,
            None => return Err(format!("There is no look named {name}.")),
        };
    }
    if args.has("material") {
        match args.text("material")? {
            None => {
                if matches!(layer.look, Look::Material(_)) {
                    layer.look = Look::fallback(layer.slot);
                }
            }
            Some(name) => {
                let entries = state.materials.entries();
                let entry = entries.iter().find(|entry| same_name(&entry.name, name));
                let entry = entry.ok_or_else(|| format!("There is no material named {name}."))?;
                layer.look = Look::Material(entry.id);
            }
        }
    }
    // A layer that keeps its repeat takes that of its new look.
    if layer.repeat_m == before.repeat_m() {
        layer.repeat_m = layer.look.repeat_m();
    }
    layer.repeat_m = args.within("repeat_m", REPEAT_RANGE, layer.repeat_m)?;
    layer.tint = args.color("tint")?.unwrap_or(layer.tint);
    layer.automatic = args.flag("automatic")?.unwrap_or(layer.automatic);
    layer.amount = args.within("amount", [0.0, 1.0], layer.amount)?;
    if let Some(patches) = args.object("patches")? {
        patches.only(&["size_m", "strength"])?;
        let Patches { size_m, strength } = &mut layer.patches;
        *size_m = patches.within("size_m", PATCH_SIZE_RANGE, *size_m)?;
        *strength = patches.within("strength", [0.0, 1.0], *strength)?;
    }
    for (band, rule) in layer.rules.iter_mut().zip(&RULES) {
        if !args.has(rule.key) {
            continue;
        }
        let Some(given) = args.object(rule.key)? else {
            *band = None;
            continue;
        };
        given.only(&["from", "to", "fade"])?;
        let mut new = band.unwrap_or(rule.start);
        new.from = given.within("from", rule.range, new.from)?;
        new.to = given.within("to", rule.range, new.to)?;
        new.fade = given.within("fade", rule.fade_range, new.fade)?;
        *band = Some(new);
    }
    *layer = layer.clone().clamped();
    Ok(())
}

/// Gives the layer of a slot the biome that `args` name, if they do: one of the map, or
/// else one of the library, which the map takes a copy of.
fn set_grown(state: &EditorState, ground: &mut Ground, slot: u8, args: Args) -> Result<(), String> {
    if !args.has("biome") {
        return Ok(());
    }
    let wanted = args.text("biome")?;
    let of_map = wanted.and_then(|wanted| {
        let mut biomes = ground.biomes.iter();
        let found = biomes.find(|biome| same_name(&biome.name, wanted));
        found.map(|biome| biome.name.clone())
    });
    match wanted {
        Some(wanted) if of_map.is_none() => {
            let name = state.biomes.library.find(wanted);
            let name = name.ok_or_else(|| format!("There is no biome named {wanted}."))?;
            let biome = state.current_biome(name)?;
            ground.grow(slot, biome, &state.map.trees.placed)
        }
        _ => {
            if let Some(layer) = ground.layer_mut(slot) {
                layer.biome = of_map;
            }
            Ok(())
        }
    }
}

/// Moves the layer of a slot to the place in the stack that `args` give, if they do.
fn set_place(ground: &mut Ground, slot: u8, args: Args) -> Result<(), String> {
    let Some(place) = args.count("position")? else {
        return Ok(());
    };
    if let Some(at) = ground.layers.iter().position(|layer| layer.slot == slot) {
        let layer = ground.layers.remove(at);
        let place = (place as usize).min(ground.layers.len());
        ground.layers.insert(place, layer);
    }
    Ok(())
}

pub fn set_ground(context: &mut Context, args: Args) -> Answer {
    args.only(&["layers", "add_layers", "remove_layers"])?;
    let state = &mut *context.state;
    // Everything is worked out first, so that a mistake leaves the ground as it was.
    let mut ground = state.map.ground.clone();
    let mut removed = Vec::new();
    for name in args.list("remove_layers")? {
        let name = name.as_str().ok_or("`remove_layers` is a list of names.")?;
        let slot = find_layer(&ground, name)?;
        if ground.layers.len() == 1 {
            return Err("The ground keeps at least one layer.".into());
        }
        ground.layers.retain(|layer| layer.slot != slot);
        removed.push(slot);
    }
    for added in args.list("add_layers")? {
        let added = Args::new(added)?;
        added.only(&[&["name", "position"][..], &LAYER_KEYS].concat())?;
        let name = added.name("name")?;
        if find_layer(&ground, name).is_ok() {
            return Err(format!("There is already a layer named {name}."));
        }
        // The slot of a removed layer is not taken again in the same call, as its paint
        // is still there.
        let slot = (0..LAYERS as u8)
            .find(|slot| ground.layer(*slot).is_none() && !removed.contains(slot))
            .ok_or_else(|| format!("The ground has its {LAYERS} layers."))?;
        let mut layer = Layer::new(slot, name.to_owned());
        set_layer(state, &mut layer, added)?;
        ground.layers.push(layer);
        set_grown(state, &mut ground, slot, added)?;
        set_place(&mut ground, slot, added)?;
    }
    for change in args.list("layers")? {
        let change = Args::new(change)?;
        change.only(&[&["layer", "name", "position"][..], &LAYER_KEYS].concat())?;
        let slot = find_layer(&ground, change.name("layer")?)?;
        if let Some(name) = change.text("name")? {
            if find_layer(&ground, name).is_ok_and(|other| other != slot) {
                return Err(format!("There is already a layer named {name}."));
            }
            if let Some(layer) = ground.layer_mut(slot) {
                name.clone_into(&mut layer.name);
            }
        }
        let layer = ground.layer_mut(slot).ok_or("The layer is missing.")?;
        set_layer(state, layer, change)?;
        set_grown(state, &mut ground, slot, change)?;
        set_place(&mut ground, slot, change)?;
    }
    for slot in removed {
        state.history.remove_layer(&mut state.map, slot);
        if let Some(rect) = state.history.take_paint_change() {
            state.mark_paint(rect);
        }
        state.unsaved = true;
    }
    state.edit_ground(ground);
    state.history.commit_ground(&state.map);
    Ok(Outcome::json(&ground_value(state)))
}

pub fn paint(context: &mut Context, args: Args) -> Answer {
    args.only(&["layer", "points", "radius_m", "amount", "falloff", "erase"])?;
    let state = &mut *context.state;
    let layer = if args.flag("erase")? == Some(true) {
        None
    } else {
        Some(find_layer(&state.map.ground, args.name("layer")?)?)
    };
    let points = disc_points(args, &state.map)?;
    let radius = args.within("radius_m", [1.0, MAX_RADIUS_M], 10.0)?;
    let amount = args.within("amount", [0.0, 1.0], 1.0)?;
    let falloff = args.within("falloff", [0.0, 1.0], 0.3)?;
    for point in points {
        paint_tool::paint_at(state, layer, point, radius, falloff, amount);
    }
    state.history.commit(&state.map);
    Ok(Outcome::json(&json!({ "painted": true })))
}

/// The tree of a biome of the map of that name, as a placed tree refers to it.
fn species(map: &TerrainMap, name: Option<&str>) -> Result<u8, String> {
    let Some(name) = name else {
        return Ok(ANY_SPECIES);
    };
    map.ground
        .planted_choices()
        .find(|(_, _, tree)| same_name(&tree.name, name))
        .map(|(species, ..)| species)
        .ok_or_else(|| format!("No biome of the map has a tree named {name}."))
}

pub fn edit_trees(context: &mut Context, args: Args) -> Answer {
    args.only(&[
        "action",
        "points",
        "radius_m",
        "density",
        "spacing_m",
        "height_min_m",
        "height_max_m",
        "species",
        "trees",
    ])?;
    let state = &mut *context.state;
    let action = args.name("action")?;
    if action != "erase" && !state.map.ground.has_trees() {
        return Err("No biome of the map has a tree: add one with set_biome.".into());
    }
    let before = state.map.trees.placed.len();
    let radius_m = args.within("radius_m", [1.0, tree_tool::MAX_RADIUS_M], 40.0)?;
    let mut skipped = 0;
    match action {
        "plant" => {
            let points = disc_points(args, &state.map)?;
            let kept = state.trees.settings;
            let min_height_m = args.within("height_min_m", [1.0, 80.0], 12.0)?;
            state.trees.settings = tree_tool::Settings {
                mode: tree_tool::Mode::Plant,
                radius_m,
                density: args.within("density", [0.05, 20.0], 1.5)?,
                spacing_m: args.within("spacing_m", [0.5, 100.0], 4.0)?,
                min_height_m,
                max_height_m: args
                    .within("height_max_m", [1.0, 80.0], 24.0)?
                    .max(min_height_m),
                random_rotation: true,
                species: match species(&state.map, args.text("species")?) {
                    Ok(species) => species,
                    Err(error) => {
                        state.trees.settings = kept;
                        return Err(error);
                    }
                },
            };
            for point in points {
                // A frame of the brush adds only so many.
                loop {
                    let count = state.map.trees.placed.len();
                    tree_tool::plant_at(state, point);
                    if state.map.trees.placed.len() == count {
                        break;
                    }
                }
            }
            tree_tool::finish_stroke(state);
            state.trees.settings = kept;
        }
        "place" => {
            let mut trees = Vec::new();
            for tree in args.list("trees")? {
                let tree = Args::new(tree)?;
                tree.only(&["position", "height_m", "species"])?;
                let position = tree.get("position").and_then(Value::as_array);
                let position = match position.map(Vec::as_slice) {
                    Some([x, z]) => number(x).zip(number(z)),
                    _ => None,
                };
                let (x, z) = position.ok_or("Each tree needs a `position`, [x, z].")?;
                let height = tree.within("height_m", [1.0, 80.0], 18.0)?;
                let species = species(&state.map, tree.text("species")?)?;
                trees.push((Vec2::new(x, z), height, species));
            }
            let half = state.map.side_m() * 0.5;
            for (position, height, species) in trees {
                if position.abs().max_element() > half
                    || state.map.height_at(position) < state.map.water_level
                    || state.map.trees.placed.len() >= MAX_PLACED
                {
                    skipped += 1;
                    continue;
                }
                let area = Area::around(position, 1.0);
                state.history.touch_trees(&state.map, area);
                let seed = state.trees.random();
                let tree = PlacedTree::with_seed(position, height, seed, species);
                state.map.trees.placed.push(tree);
                state.mark_trees(area);
            }
        }
        "erase" => {
            for point in disc_points(args, &state.map)? {
                let area = Area::around(point, radius_m);
                state.history.touch_trees(&state.map, area);
                if state.map.trees.erase(point, radius_m, true) {
                    state.mark_trees(area);
                }
            }
        }
        _ => return Err("`action` is plant, place or erase.".into()),
    }
    state.history.commit(&state.map);
    let after = state.map.trees.placed.len();
    Ok(Outcome::json(&json!({
        "trees_placed_by_hand": after,
        "added": after.saturating_sub(before),
        "removed": before.saturating_sub(after),
        "skipped_outside_or_under_water": skipped,
    })))
}
