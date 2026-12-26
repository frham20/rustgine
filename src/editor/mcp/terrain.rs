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
            Ground, Layer, PaintLayer, AUTOMATIC, AUTOMATIC_LAYERS, PAINT_LAYERS, REPEAT_RANGE,
            RULES,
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

/// The key by which a layer is told from the others.
fn layer_key(ground: &Ground, index: usize) -> &str {
    match AUTOMATIC.get(index) {
        Some(automatic) => automatic.key,
        None => ground.name(index).unwrap_or_default(),
    }
}

fn find_layer(ground: &Ground, wanted: &str) -> Result<usize, String> {
    (0..AUTOMATIC_LAYERS + PAINT_LAYERS)
        .filter(|&index| ground.layer(index).is_some())
        .find(|&index| {
            same_name(layer_key(ground, index), wanted)
                || ground
                    .name(index)
                    .is_some_and(|name| same_name(name, wanted))
        })
        .ok_or_else(|| format!("There is no layer of the ground named {wanted}."))
}

fn layer_value(state: &EditorState, index: usize) -> Option<Value> {
    let ground = &state.map.ground;
    let layer = ground.layer(index)?;
    let material = layer.material.map(|id| {
        let name = state.materials.name(id);
        name.unwrap_or("(a material that is missing)")
    });
    Some(json!({
        "layer": layer_key(ground, index),
        "name": ground.name(index),
        "painted": index >= AUTOMATIC_LAYERS,
        "material": material,
        "repeat_m": rounded(layer.repeat_m),
        "tint": layer.tint.map(rounded),
        "grass": layer.grass,
        "trees": layer.trees,
    }))
}

fn ground_value(state: &EditorState) -> Value {
    let layers: Vec<Value> = (0..AUTOMATIC_LAYERS + PAINT_LAYERS)
        .filter_map(|index| layer_value(state, index))
        .collect();
    let rules: Map<String, Value> = RULES
        .iter()
        .zip(state.map.ground.rules.0)
        .map(|(rule, value)| {
            let about = json!({
                "value": rounded(value),
                "range": rule.range.map(rounded),
                "layer": AUTOMATIC[rule.layer].key,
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

/// Changes what a layer looks like, as `args` say.
fn set_look(state: &EditorState, layer: &mut Layer, args: Args) -> Result<(), String> {
    if args.has("material") {
        layer.material = match args.text("material")? {
            None => None,
            Some(name) => Some(
                state
                    .materials
                    .entries()
                    .iter()
                    .find(|entry| same_name(&entry.name, name))
                    .map(|entry| entry.id)
                    .ok_or_else(|| format!("There is no material named {name}."))?,
            ),
        };
    }
    layer.repeat_m = args.within("repeat_m", REPEAT_RANGE, layer.repeat_m)?;
    layer.tint = args.color("tint")?.unwrap_or(layer.tint);
    layer.grass = args.flag("grass")?.unwrap_or(layer.grass);
    layer.trees = args.flag("trees")?.unwrap_or(layer.trees);
    Ok(())
}

pub fn set_ground(context: &mut Context, args: Args) -> Answer {
    args.only(&["layers", "add_layers", "remove_layers", "rules"])?;
    let state = &mut *context.state;
    // Everything is worked out first, so that a mistake leaves the ground as it was.
    let mut ground = state.map.ground.clone();
    let mut removed = Vec::new();
    for name in args.list("remove_layers")? {
        let name = name.as_str().ok_or("`remove_layers` is a list of names.")?;
        let index = find_layer(&ground, name)?;
        let slot = index
            .checked_sub(AUTOMATIC_LAYERS)
            .ok_or_else(|| format!("{name} places itself: it cannot be removed."))?;
        ground.painted[slot] = None;
        removed.push(slot);
    }
    for added in args.list("add_layers")? {
        let added = Args::new(added)?;
        added.only(&["name", "material", "repeat_m", "tint", "grass", "trees"])?;
        let name = added.name("name")?;
        if find_layer(&ground, name).is_ok() {
            return Err(format!("There is already a layer named {name}."));
        }
        let slot = ground
            .painted
            .iter()
            .position(Option::is_none)
            .ok_or_else(|| format!("The ground has its {PAINT_LAYERS} painted layers."))?;
        let mut layer = PaintLayer::new(name.to_owned());
        set_look(state, &mut layer.look, added)?;
        ground.painted[slot] = Some(layer);
    }
    for change in args.list("layers")? {
        let change = Args::new(change)?;
        change.only(&[
            "layer", "name", "material", "repeat_m", "tint", "grass", "trees",
        ])?;
        let index = find_layer(&ground, change.name("layer")?)?;
        let layer = ground.layer_mut(index).ok_or("The layer is missing.")?;
        set_look(state, layer, change)?;
        if let Some(name) = change.text("name")? {
            let slot = index
                .checked_sub(AUTOMATIC_LAYERS)
                .ok_or("Only a painted layer can be renamed.")?;
            if find_layer(&ground, name).is_ok_and(|other| other != index) {
                return Err(format!("There is already a layer named {name}."));
            }
            if let Some(painted) = &mut ground.painted[slot] {
                name.clone_into(&mut painted.name);
            }
        }
    }
    if let Some(rules) = args.object("rules")? {
        let mut setter = Setter::new(rules);
        for (rule, value) in RULES.iter().zip(&mut ground.rules.0) {
            let [min, max] = rule.range;
            setter.field(rule.key, Field::Number(value, min, max));
        }
        setter.finish()?;
    }
    for slot in removed {
        state.history.remove_paint_layer(&mut state.map, slot);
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
        let index = find_layer(&state.map.ground, args.name("layer")?)?;
        if index < AUTOMATIC_LAYERS {
            return Err("Only painted layers are painted: add one with set_ground.".into());
        }
        Some(index)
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

/// The tree of the biome of the map of that name, as a placed tree refers to it.
fn species(map: &TerrainMap, name: Option<&str>) -> Result<u8, String> {
    let Some(name) = name else {
        return Ok(ANY_SPECIES);
    };
    map.biome
        .trees
        .iter()
        .position(|tree| same_name(&tree.name, name))
        .map(|at| at as u8)
        .ok_or_else(|| format!("The biome of the map has no tree named {name}."))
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
    if action != "erase" && state.map.biome.trees.is_empty() {
        return Err("The biome of the map has no tree: add one with set_biome.".into());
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
