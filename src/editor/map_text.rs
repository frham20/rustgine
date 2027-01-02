//! `.map.toml`: a map as text, its heights in the `.heights` file beside it
//! (`heights`), and the paint of its ground, if it has any, in a `.paint` file
//! (`paint_file`). What the text holds is what `.rgterrain` holds, and the ground.
//!
//! ```toml
//! version = 1
//!
//! [terrain]
//! cells = 2560
//! step_m = 1.953125
//! water_level = 0.0
//!
//! [rivers]                  # none on a map without generated water
//! size = 1.0
//! source_km2 = 0.1
//! splines = true            # absent in a map saved before rivers were splines
//!
//! [vista]
//! kind = "water"            # mountains, hills, flat or water
//!
//! [atmosphere]              # the keys of `Atmosphere::visit`
//!
//! [planted]
//! trees = [
//!     [12.5, -40.0, 18.2],  # x, z, height, then the tree of the biome if not picked
//! ]
//! erased = [
//!     [0.0, 0.0, 25.0],     # x, z, radius
//! ]
//!
//! [ground]                  # none on a map whose ground was not changed
//! paint = true              # read the `.paint` file
//!
//! [[ground.biomes]]         # the biomes that layers and planted trees refer to
//! slot = 0                  # the keys of a `.biome.toml`, `name` and this
//!
//! [[ground.layers]]         # the whole stack, from the bottom up
//! slot = 3                  # what the paint knows the layer by
//! name = "Rock"
//! type = "rocks"            # what the game meets there
//! look = "checker"          # or "color", else `material`
//! repeat_m = 2.0
//! tint = [0.3, 0.29, 0.28]
//! biome = 0                 # the slot of the biome that grows there, if any
//! automatic = true          # placed by the rules, and not only by the brush
//! amount = 1.0
//! slope = [38.0, 90.0, 6.0] # from, to and fade, of each rule that bounds the layer
//!
//! [ground.layers.tiling]    # and `near_detail` and `far_detail`, where the layer
//! method = "hex"            # does not have them as a new one does
//!
//! [[river_points]]
//! id = 1
//! x = 10.0
//! z = 20.0                  # and `height`, `width`, `depth` where they are its own
//!
//! [[river_courses]]
//! id = 3
//! name = "River"
//! width_m = 12.0
//! points = [1, 2]
//!
//! [[road_points]]
//! id = 1
//! x = 10.0
//! z = 20.0                  # and `height` for one that is not on the ground
//!
//! [[roads]]
//! id = 3
//! name = "Road"
//! points = [1, 2]
//!
//! [[entities]]              # parents before children
//! id = "4be1c07a99d2305f"
//! name = "Lamp"
//! position = [0.0, 2.0, 0.0]
//!
//! [entities.light]
//! kind = "point"
//! ```

use super::{heights, map_file, paint_file};
use crate::{
    atmosphere::Atmosphere,
    biomes::{self, biome::clean_name, biome::Biome},
    ecs::{
        component::{Camera, Effect, ForceField, Light, LightKind, Logic, Model, Value},
        id::{EffectId, EntityId, MaterialId, ModelId},
        transform::Transform,
        world::World,
    },
    models::file::write,
    rivers::network::{RiverNetwork, Style as RiverStyle},
    roads::network::{
        Height, Path as Route, PathId, Point, PointId, RoadNetwork, Style, Surface, HEIGHT_M,
    },
    splines::network::FACTOR,
    terrain::{
        generator::hydrology::RiverParams,
        ground::{
            Band, Detail, Ground, Layer, Look, TerrainType, Tiling, CHECKER_LOOK, DETAILS, LAYERS,
            MAX_BIOMES, PLAIN_LOOK, REMOVED_LOOKS, REPEAT_M, RULES, TILING_METHODS,
        },
        map::TerrainMap,
        paint::Paint,
        trees::{ErasedDisc, PlacedTree, TreeLayer, ANY_SPECIES},
        vista::{VistaKind, VistaParams},
        water::convert,
    },
    text_file::{self, to_number, Reader},
    vfx::{FieldKind, Tuning},
};
use glam::{Quat, Vec2, Vec3};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table};

pub const SUFFIX: &str = ".map.toml";
const HEIGHTS_EXTENSION: &str = "heights";
const PAINT_EXTENSION: &str = "paint";
const VERSION: u32 = 1;

/// The text of the map that `path` names: `path` itself if it is one, or the file of
/// the same name beside it.
pub fn path_for(path: &Path) -> PathBuf {
    if crate::content::name_of(path, SUFFIX).is_some() {
        return path.to_owned();
    }
    let mut name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    for ending in [".rgterrain", ".toml", ".map"] {
        let kept = name.len().saturating_sub(ending.len());
        if name
            .get(kept..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case(ending))
        {
            name.truncate(kept);
        }
    }
    path.with_file_name(format!("{name}{SUFFIX}"))
}

/// The file of the heights of the map whose text is at `path`.
pub fn heights_path(path: &Path) -> PathBuf {
    beside(path, HEIGHTS_EXTENSION)
}

/// The file of the paint of its ground.
fn paint_path(path: &Path) -> PathBuf {
    beside(path, PAINT_EXTENSION)
}

fn beside(path: &Path, extension: &str) -> PathBuf {
    let name = crate::content::name_of(path, SUFFIX).unwrap_or("map");
    path.with_file_name(format!("{name}.{extension}"))
}

/// The word of a choice in a file, from what the interface calls it.
fn word(label: &str) -> String {
    label.to_ascii_lowercase()
}

/// The fields of the vista by the names that the file gives them.
fn vista_numbers(vista: &mut VistaParams) -> [(&'static str, &mut f32); 7] {
    [
        ("height", &mut vista.height),
        ("scale", &mut vista.scale),
        ("roughness", &mut vista.roughness),
        ("blend", &mut vista.blend),
        ("foot_m", &mut vista.foot_m),
        ("depth_m", &mut vista.depth_m),
        ("shore_m", &mut vista.shore_m),
    ]
}

fn terrain_table(map: &TerrainMap) -> Table {
    let mut table = Table::new();
    table["cells"] = text_file::integer(map.cells);
    table["step_m"] = text_file::number(map.step_m);
    table["water_level"] = text_file::number(map.water_level);
    table
}

fn vista_table(vista: &VistaParams) -> Table {
    let mut vista = *vista;
    let mut table = Table::new();
    let kind = VistaKind::ALL.iter().find(|(kind, _)| *kind == vista.kind);
    table["kind"] = text_file::text(&word(kind.map_or("water", |(_, label)| label)));
    table["seed"] = text_file::integer(vista.seed);
    for (key, value) in vista_numbers(&mut vista) {
        table[key] = text_file::number(*value);
    }
    table
}

fn atmosphere_table(atmosphere: &Atmosphere) -> Table {
    let mut copy = *atmosphere;
    let mut table = Table::new();
    copy.visit(&mut |key, field| table[key] = text_file::field(&field));
    table
}

fn planted_table(trees: &TreeLayer) -> Table {
    let mut table = Table::new();
    table["trees"] = text_file::rows(trees.placed.iter().map(|tree| {
        let mut row = vec![tree.position.x, tree.position.y, tree.height];
        if tree.species != ANY_SPECIES {
            row.push(f32::from(tree.species));
        }
        row
    }));
    table["erased"] = text_file::rows(
        trees
            .erased
            .iter()
            .map(|disc| vec![disc.center.x, disc.center.y, disc.radius]),
    );
    table
}

fn biome_table(slot: usize, biome: &Biome) -> Table {
    let mut document = biomes::file::document(biome);
    document.remove("version");
    document["slot"] = text_file::integer(slot as u32);
    document["name"] = text_file::text(&biome.name);
    document.into_table()
}

fn layer_table(layer: &Layer) -> Table {
    let mut table = Table::new();
    table["slot"] = text_file::integer(u32::from(layer.slot));
    table["name"] = text_file::text(&layer.name);
    table["type"] = text_file::text(layer.terrain.key());
    match layer.look {
        Look::Material(id) => table["material"] = text_file::identity(id.bits()),
        Look::Checker => table["look"] = text_file::text(CHECKER_LOOK),
        Look::Color => table["look"] = text_file::text(PLAIN_LOOK),
    }
    table["repeat_m"] = text_file::number(layer.repeat_m);
    table["tint"] = text_file::numbers(&layer.tint);
    if let Some(biome) = layer.biome {
        table["biome"] = text_file::integer(u32::from(biome));
    }
    table["automatic"] = text_file::flag(layer.automatic);
    table["amount"] = text_file::number(layer.amount);
    for (band, rule) in layer.rules.iter().zip(&RULES) {
        if let Some(Band { from, to, fade }) = *band {
            table[rule.key] = text_file::numbers(&[from, to, fade]);
        }
    }
    // What a new layer has is not written.
    if layer.tiling != Tiling::default() {
        table["tiling"] = Item::Table(tiling_table(&layer.tiling));
    }
    for (detail, kind) in layer.details.iter().zip(&DETAILS) {
        if *detail != kind.new {
            table[kind.key] = Item::Table(detail_table(detail));
        }
    }
    table
}

fn tiling_table(tiling: &Tiling) -> Table {
    let mut table = Table::new();
    for (method, key, _) in TILING_METHODS {
        if method == tiling.method {
            table["method"] = text_file::text(key);
        }
    }
    table["patch"] = text_file::number(tiling.patch);
    table["rotation"] = text_file::number(tiling.rotation_deg);
    table["offset"] = text_file::number(tiling.offset);
    table["sharpness"] = text_file::number(tiling.sharpness);
    table
}

fn read_tiling(mut table: Reader, tiling: &mut Tiling) -> Result<(), String> {
    if let Some(named) = table.text("method")? {
        let found = TILING_METHODS.iter().find(|(_, key, _)| *key == named);
        let Some(&(method, ..)) = found else {
            return Err(table.wrong("method", "\"shifted\" or \"hex\""));
        };
        tiling.method = method;
    }
    table.number("patch", &mut tiling.patch)?;
    table.number("rotation", &mut tiling.rotation_deg)?;
    table.number("offset", &mut tiling.offset)?;
    table.number("sharpness", &mut tiling.sharpness)?;
    table.finish()
}

fn detail_table(detail: &Detail) -> Table {
    let mut table = Table::new();
    table["enabled"] = text_file::flag(detail.enabled);
    if let Some(id) = detail.material {
        table["material"] = text_file::identity(id.bits());
    }
    table["repeat_m"] = text_file::number(detail.repeat_m);
    table["rotation"] = text_file::number(detail.rotation_deg);
    table["relief"] = text_file::number(detail.relief);
    table["color"] = text_file::number(detail.color);
    table["roughness"] = text_file::number(detail.roughness);
    let Band { from, to, fade } = detail.distance;
    table["distance"] = text_file::numbers(&[from, to, fade]);
    table["hex"] = text_file::flag(detail.hex);
    table
}

fn read_detail(mut table: Reader, detail: &mut Detail) -> Result<(), String> {
    table.flag("enabled", &mut detail.enabled)?;
    if let Some(id) = table.identity("material")?.and_then(MaterialId::from_bits) {
        detail.material = Some(id);
    }
    table.number("repeat_m", &mut detail.repeat_m)?;
    table.number("rotation", &mut detail.rotation_deg)?;
    table.number("relief", &mut detail.relief)?;
    table.number("color", &mut detail.color)?;
    table.number("roughness", &mut detail.roughness)?;
    let Band { from, to, fade } = detail.distance;
    let mut distance = [from, to, fade];
    table.numbers("distance", &mut distance)?;
    let [from, to, fade] = distance;
    detail.distance = Band { from, to, fade };
    table.flag("hex", &mut detail.hex)?;
    table.finish()
}

/// The ground of a map and whether it has paint, unless it is as a new map has it.
fn ground_table(map: &TerrainMap) -> Option<Table> {
    let ground = &map.ground;
    let painted = map.paint.covers_ground();
    let changed = *ground != Ground::default();
    if !changed && !painted {
        return None;
    }
    let mut table = Table::new();
    if painted {
        table["paint"] = text_file::flag(true);
    }
    if changed {
        let biomes: ArrayOfTables = (ground.biomes.iter().enumerate())
            .filter_map(|(slot, biome)| Some(biome_table(slot, biome.as_ref()?)))
            .collect();
        table["biomes"] = Item::ArrayOfTables(biomes);
        let layers: ArrayOfTables = ground.layers.iter().map(layer_table).collect();
        table["layers"] = Item::ArrayOfTables(layers);
    }
    Some(table)
}

/// The look that a file names, if it names one, and whether it is one of an earlier
/// version, which the checker stands for.
fn read_look(table: &mut Reader) -> Result<Option<(Look, bool)>, String> {
    if let Some(id) = table.identity("material")?.and_then(MaterialId::from_bits) {
        return Ok(Some((Look::Material(id), false)));
    }
    let Some(key) = table.text("look")? else {
        return Ok(None);
    };
    match key {
        CHECKER_LOOK => Ok(Some((Look::Checker, false))),
        PLAIN_LOOK => Ok(Some((Look::Color, false))),
        _ if REMOVED_LOOKS.contains(&key) => Ok(Some((Look::Checker, true))),
        _ => Err(table.wrong("look", "\"checker\" or \"color\"")),
    }
}

/// One biome of the ground, at a slot that no other has. Returns the slot and a bit for
/// each of its entries that was left out.
fn read_biome(mut table: Reader, ground: &mut Ground) -> Result<(usize, u8), String> {
    let mut slot = MAX_BIOMES as u32;
    table.count("slot", &mut slot)?;
    let free = (ground.biomes.get_mut(slot as usize)).filter(|kept| kept.is_none());
    let Some(free) = free else {
        return Err(table.wrong("slot", "a free one from 0 to 7"));
    };
    let name = table.text("name")?.map(clean_name);
    let (mut biome, left_out) = biomes::file::decode(table)?;
    biome.name = name.unwrap_or(biome.name);
    *free = Some(biome);
    Ok((slot as usize, left_out))
}

/// One layer of the stack, at a slot that `ground` does not have yet.
fn read_layer(mut table: Reader, ground: &Ground) -> Result<Layer, String> {
    let mut slot = LAYERS as u32;
    table.count("slot", &mut slot)?;
    if slot >= LAYERS as u32 || ground.layer(slot as u8).is_some() {
        return Err(table.wrong("slot", "a free one from 0 to 15"));
    }
    let name = table.text("name")?.unwrap_or("Layer").to_owned();
    let mut layer = Layer::new(slot as u8, name);
    // What a layer of a file does not say bounds nothing.
    layer.automatic = true;
    if let Some(key) = table.text("type")? {
        layer.terrain = TerrainType::from_key(key).ok_or_else(|| {
            let known =
                "\"dirt\", \"grass\", \"rocks\", \"snow\", \"ice\", \"asphalt\" or \"water\"";
            table.wrong("type", known)
        })?;
    }
    let mut removed = false;
    if let Some((look, of_earlier_version)) = read_look(&mut table)? {
        layer.look = look;
        removed = of_earlier_version;
    }
    table.number("repeat_m", &mut layer.repeat_m)?;
    table.numbers("tint", &mut layer.tint)?;
    if removed {
        // The repeat was that of a picture, and pictures take white, which would
        // leave the checker without a colour of its own.
        layer.repeat_m = REPEAT_M;
        if layer.tint == [1.0; 3] {
            layer.tint = layer.default_tint();
        }
    }
    let mut biome = MAX_BIOMES as u32;
    table.count("biome", &mut biome)?;
    if biome != MAX_BIOMES as u32 {
        if !matches!(ground.biomes.get(biome as usize), Some(Some(_))) {
            return Err(table.wrong("biome", "the slot of a biome"));
        }
        layer.biome = Some(biome as u8);
    }
    table.flag("automatic", &mut layer.automatic)?;
    table.number("amount", &mut layer.amount)?;
    for (band, rule) in layer.rules.iter_mut().zip(&RULES) {
        let mut numbers = [f32::NAN; 3];
        table.numbers(rule.key, &mut numbers)?;
        if !numbers[0].is_nan() {
            let [from, to, fade] = numbers;
            *band = Some(Band { from, to, fade });
        }
    }
    if let Some(tiling) = table.table("tiling")? {
        read_tiling(tiling, &mut layer.tiling)?;
    }
    for (detail, kind) in layer.details.iter_mut().zip(&DETAILS) {
        if let Some(table) = table.table(kind.key)? {
            read_detail(table, detail)?;
        }
    }
    // Maps of earlier versions have rules and patches that there are no longer.
    table.numbers("moisture", &mut [0.0; 3])?;
    table.numbers("relief", &mut [0.0; 3])?;
    table.numbers("patches", &mut [0.0; 2])?;
    table.finish()?;
    Ok(layer.clamped())
}

/// The ground of a map, whether it has paint, and the entries of its biomes that were
/// left out, a bit for each by the slot of the biome.
fn read_ground(file: &mut Reader) -> Result<(Ground, bool, [u8; MAX_BIOMES]), String> {
    let mut paint = false;
    let mut left_out = [0; MAX_BIOMES];
    let mut ground = Ground::default();
    let Some(mut table) = file.table("ground")? else {
        return Ok((ground, paint, left_out));
    };
    table.flag("paint", &mut paint)?;
    let biomes = table.tables("biomes")?;
    let layers = table.tables("layers")?;
    if !biomes.is_empty() || !layers.is_empty() {
        ground.biomes = Default::default();
        for biome in biomes {
            let (slot, gone) = read_biome(biome, &mut ground)?;
            left_out[slot] = gone;
        }
    }
    if !layers.is_empty() {
        ground.layers.clear();
        for layer in layers {
            let layer = read_layer(layer, &ground)?;
            ground.layers.push(layer);
        }
    }
    table.finish()?;
    Ok((ground, paint, left_out))
}

fn river_tables(rivers: &RiverNetwork) -> (ArrayOfTables, ArrayOfTables) {
    let points = rivers
        .points()
        .iter()
        .map(|(id, point)| {
            let mut table = Table::new();
            table["id"] = text_file::integer(id.0);
            table["x"] = text_file::number(point.position.x);
            table["z"] = text_file::number(point.position.y);
            if let Height::Fixed(height) = point.height {
                table["height"] = text_file::number(height);
            }
            if point.width != 1.0 {
                table["width"] = text_file::number(point.width);
            }
            if point.depth != 1.0 {
                table["depth"] = text_file::number(point.depth);
            }
            table
        })
        .collect();
    let paths = rivers
        .paths()
        .iter()
        .map(|river| {
            let mut table = Table::new();
            table["id"] = text_file::integer(river.id.0);
            table["name"] = text_file::text(&river.name);
            table["width_m"] = text_file::number(river.style.width_m);
            table["depth_m"] = text_file::number(river.style.depth_m);
            table["bank_m"] = text_file::number(river.style.bank_m);
            table["shore_m"] = text_file::number(river.style.shore_m);
            table["slope"] = text_file::number(river.style.slope);
            let points: Vec<u32> = river.points.iter().map(|id| id.0).collect();
            table["points"] = text_file::counts(&points);
            table
        })
        .collect();
    (points, paths)
}

fn road_tables(roads: &RoadNetwork) -> (ArrayOfTables, ArrayOfTables) {
    let points = roads
        .points()
        .iter()
        .map(|(id, point)| {
            let mut table = Table::new();
            table["id"] = text_file::integer(id.0);
            table["x"] = text_file::number(point.position.x);
            table["z"] = text_file::number(point.position.y);
            if let Height::Fixed(height) = point.height {
                table["height"] = text_file::number(height);
            }
            table
        })
        .collect();
    let roads = roads
        .paths()
        .iter()
        .map(|road| {
            let mut table = Table::new();
            table["id"] = text_file::integer(road.id.0);
            table["name"] = text_file::text(&road.name);
            table["width_m"] = text_file::number(road.style.width_m);
            table["shoulder_m"] = text_file::number(road.style.shoulder_m);
            table["slope"] = text_file::number(road.style.slope);
            let surface = Surface::ALL
                .iter()
                .find(|(surface, _)| *surface == road.style.surface);
            table["surface"] =
                text_file::text(&word(surface.map_or("asphalt", |(_, label)| label)));
            let points: Vec<u32> = road.points.iter().map(|id| id.0).collect();
            table["points"] = text_file::counts(&points);
            table
        })
        .collect();
    (points, roads)
}

fn logic_table(logic: &Logic) -> Table {
    let mut table = Table::new();
    table["name"] = text_file::text(&logic.name);
    let mut params = Table::new();
    for (name, value) in &logic.params {
        params[name] = match value {
            Value::Flag(flag) => text_file::flag(*flag),
            Value::Number(number) => text_file::number(*number),
            Value::Vector(vector) => text_file::numbers(vector),
            Value::Effect(Some(effect)) => text_file::identity(effect.bits()),
            Value::Effect(None) => text_file::text(""),
        };
    }
    table["params"] = Item::Table(params);
    table
}

fn entity_table(world: &World, id: EntityId) -> Table {
    let mut table = Table::new();
    table["id"] = text_file::identity(id.bits());
    if let Some(parent) = world.parent(id) {
        table["parent"] = text_file::identity(parent.bits());
    }
    table["name"] = text_file::text(world.name(id).unwrap_or_default());
    let transform = world.transform(id).unwrap_or_default();
    table["position"] = text_file::numbers(&transform.position.to_array());
    table["rotation"] = text_file::numbers(&transform.rotation.to_array());
    table["scale"] = text_file::numbers(&transform.scale.to_array());
    if world.is_folder(id) {
        table["folder"] = text_file::flag(true);
    }
    if let Some(camera) = world.get::<Camera>(id) {
        let mut component = Table::new();
        component["fov_deg"] = text_file::number(camera.fov_deg);
        component["near_m"] = text_file::number(camera.near_m);
        component["play_from_here"] = text_file::flag(camera.play_from_here);
        table["camera"] = Item::Table(component);
    }
    if let Some(light) = world.get::<Light>(id) {
        let mut component = Table::new();
        component["kind"] = text_file::text(match light.kind {
            LightKind::Point => "point",
            LightKind::Spot => "spot",
        });
        component["color"] = text_file::numbers(&light.color);
        component["intensity"] = text_file::number(light.intensity);
        component["range_m"] = text_file::number(light.range_m);
        component["spot_angle_deg"] = text_file::number(light.spot_angle_deg);
        table["light"] = Item::Table(component);
    }
    if let Some(model) = world.get::<Model>(id) {
        let mut component = Table::new();
        if let Some(model) = model.model {
            component["model"] = text_file::identity(model.bits());
        }
        component["cast_shadows"] = text_file::flag(model.cast_shadows);
        table["model"] = Item::Table(component);
    }
    if let Some(logic) = world.get::<Logic>(id) {
        table["logic"] = Item::Table(logic_table(&logic));
    }
    if let Some(effect) = world.get::<Effect>(id) {
        let mut component = Table::new();
        if let Some(effect) = effect.effect {
            component["effect"] = text_file::identity(effect.bits());
        }
        component["play_on_start"] = text_file::flag(effect.play_on_start);
        component["seed"] = text_file::integer(effect.seed);
        // Only what is not as the effect has it.
        let tuning = effect.tuning;
        let plain = Tuning::default();
        for (key, value, plain) in [
            ("intensity", tuning.intensity, plain.intensity),
            ("size", tuning.size, plain.size),
            ("rate", tuning.rate, plain.rate),
        ] {
            if value != plain {
                component[key] = text_file::number(value);
            }
        }
        if tuning.color != plain.color {
            component["color"] = text_file::numbers(&tuning.color);
        }
        table["effect"] = Item::Table(component);
    }
    if let Some(field) = world.get::<ForceField>(id) {
        let mut component = Table::new();
        component["kind"] = text_file::text(match field.kind {
            FieldKind::Wind => "wind",
            FieldKind::Vortex => "vortex",
            FieldKind::Pull => "pull",
        });
        component["radius_m"] = text_file::number(field.radius_m);
        component["strength"] = text_file::number(field.strength);
        table["force_field"] = Item::Table(component);
    }
    table
}

fn document(map: &TerrainMap, entities: &World) -> DocumentMut {
    let mut out = text_file::new(VERSION);
    out["terrain"] = Item::Table(terrain_table(map));
    if let Some(rivers) = &map.rivers {
        let mut table = Table::new();
        table["size"] = text_file::number(rivers.size);
        table["source_km2"] = text_file::number(rivers.source_km2);
        // The rivers of the map are those of `[[river_courses]]`.
        table["splines"] = text_file::flag(true);
        out["rivers"] = Item::Table(table);
    }
    out["vista"] = Item::Table(vista_table(&map.vista));
    if map.atmosphere != Atmosphere::default() {
        out["atmosphere"] = Item::Table(atmosphere_table(&map.atmosphere));
    }
    if !map.trees.is_empty() {
        out["planted"] = Item::Table(planted_table(&map.trees));
    }
    if let Some(table) = ground_table(map) {
        out["ground"] = Item::Table(table);
    }
    let (points, paths) = river_tables(map.courses.network());
    out["river_points"] = Item::ArrayOfTables(points);
    out["river_courses"] = Item::ArrayOfTables(paths);
    let (points, roads) = road_tables(map.roads.network());
    out["road_points"] = Item::ArrayOfTables(points);
    out["roads"] = Item::ArrayOfTables(roads);
    let entities: ArrayOfTables = entities
        .ids()
        .into_iter()
        .map(|id| entity_table(entities, id))
        .collect();
    out["entities"] = Item::ArrayOfTables(entities);
    out
}

/// A number that has to be there.
fn required(table: &mut Reader, key: &str) -> Result<f32, String> {
    let mut value = f32::NAN;
    table.number(key, &mut value)?;
    match value.is_nan() {
        true => Err(table.wrong(key, "there")),
        false => Ok(value),
    }
}

fn read_vista(file: &mut Reader) -> Result<VistaParams, String> {
    let mut vista = VistaParams::default();
    let Some(mut table) = file.table("vista")? else {
        return Ok(vista);
    };
    if let Some(name) = table.text("kind")? {
        vista.kind = VistaKind::ALL
            .iter()
            .find(|(_, label)| word(label) == name)
            .ok_or_else(|| table.wrong("kind", "mountains, hills, flat or water"))?
            .0;
    }
    table.count("seed", &mut vista.seed)?;
    for (key, value) in vista_numbers(&mut vista) {
        table.number(key, value)?;
    }
    table.finish()?;
    Ok(vista.clamped())
}

fn read_atmosphere(file: &mut Reader) -> Result<Atmosphere, String> {
    let mut atmosphere = Atmosphere::default();
    let Some(mut table) = file.table("atmosphere")? else {
        return Ok(atmosphere);
    };
    let mut failed = Ok(());
    atmosphere.visit(&mut |key, field| {
        failed = std::mem::replace(&mut failed, Ok(())).and_then(|()| table.field(key, field));
    });
    failed?;
    table.finish()?;
    Ok(atmosphere.clamped())
}

fn read_planted(file: &mut Reader) -> Result<TreeLayer, String> {
    let mut trees = TreeLayer::default();
    let Some(mut table) = file.table("planted")? else {
        return Ok(trees);
    };
    for row in table.rows("trees", 3..=4)? {
        let species = row.get(3).map_or(ANY_SPECIES, |&species| species as u8);
        trees.placed.push(PlacedTree {
            position: Vec2::new(row[0], row[1]),
            height: row[2],
            species,
        });
    }
    for row in table.rows("erased", 3..=3)? {
        trees.erased.push(ErasedDisc {
            center: Vec2::new(row[0], row[1]),
            radius: row[2],
        });
    }
    table.finish()?;
    Ok(trees)
}

fn read_roads(file: &mut Reader) -> Result<RoadNetwork, String> {
    let mut points = Vec::new();
    for mut table in file.tables("road_points")? {
        let mut id = 0;
        table.count("id", &mut id)?;
        let position = Vec2::new(required(&mut table, "x")?, required(&mut table, "z")?);
        let mut height = f32::NAN;
        table.number("height", &mut height)?;
        let height = match height.is_nan() {
            true => Height::Auto,
            false => Height::Fixed(height.clamp(HEIGHT_M.0, HEIGHT_M.1)),
        };
        table.finish()?;
        points.push((PointId(id), Point::new(position, height)));
    }
    let mut roads = Vec::new();
    for mut table in file.tables("roads")? {
        let mut id = 0;
        table.count("id", &mut id)?;
        let name = table.text("name")?.unwrap_or("Road").to_owned();
        let mut style = Style::default();
        table.number("width_m", &mut style.width_m)?;
        table.number("shoulder_m", &mut style.shoulder_m)?;
        table.number("slope", &mut style.slope)?;
        if let Some(name) = table.text("surface")? {
            style.surface = Surface::ALL
                .iter()
                .find(|(_, label)| word(label) == name)
                .ok_or_else(|| table.wrong("surface", "asphalt, gravel or dirt"))?
                .0;
        }
        let through = table.counts("points")?.into_iter().map(PointId).collect();
        table.finish()?;
        roads.push(Route {
            id: PathId(id),
            name,
            style: style.clamped(),
            points: through,
        });
    }
    RoadNetwork::from_parts(points, roads)
        .map_err(|error| format!("The roads are not valid: {error}."))
}

fn read_rivers(file: &mut Reader) -> Result<RiverNetwork, String> {
    let mut points = Vec::new();
    for mut table in file.tables("river_points")? {
        let mut id = 0;
        table.count("id", &mut id)?;
        let position = Vec2::new(required(&mut table, "x")?, required(&mut table, "z")?);
        let mut height = f32::NAN;
        table.number("height", &mut height)?;
        let height = match height.is_nan() {
            true => Height::Auto,
            false => Height::Fixed(height.clamp(HEIGHT_M.0, HEIGHT_M.1)),
        };
        let mut point = Point::new(position, height);
        table.number("width", &mut point.width)?;
        table.number("depth", &mut point.depth)?;
        point.width = point.width.clamp(FACTOR.0, FACTOR.1);
        point.depth = point.depth.clamp(FACTOR.0, FACTOR.1);
        table.finish()?;
        points.push((PointId(id), point));
    }
    let mut paths = Vec::new();
    for mut table in file.tables("river_courses")? {
        let mut id = 0;
        table.count("id", &mut id)?;
        let name = table.text("name")?.unwrap_or("River").to_owned();
        let mut style = RiverStyle::default();
        table.number("width_m", &mut style.width_m)?;
        table.number("depth_m", &mut style.depth_m)?;
        table.number("bank_m", &mut style.bank_m)?;
        table.number("shore_m", &mut style.shore_m)?;
        table.number("slope", &mut style.slope)?;
        let through = table.counts("points")?.into_iter().map(PointId).collect();
        table.finish()?;
        paths.push(Route {
            id: PathId(id),
            name,
            style: style.clamped(),
            points: through,
        });
    }
    RiverNetwork::from_parts(points, paths)
        .map_err(|error| format!("The rivers are not valid: {error}."))
}

fn read_logic(mut table: Reader) -> Result<Logic, String> {
    let mut logic = Logic {
        name: table.text("name")?.unwrap_or_default().to_owned(),
        params: Vec::new(),
    };
    if let Some(mut params) = table.table("params")? {
        for (name, item) in params.entries() {
            let number = |item: &Item| item.as_value().and_then(to_number);
            let vector = || {
                let numbers: Option<Vec<f32>> = item.as_array()?.iter().map(to_number).collect();
                <[f32; 3]>::try_from(numbers?).ok().map(Value::Vector)
            };
            // An effect by its identity, or "" for none.
            let effect = || match item.as_str()? {
                "" => Some(Value::Effect(None)),
                digits => {
                    let bits = u64::from_str_radix(digits, 16).ok()?;
                    EffectId::from_bits(bits).map(|effect| Value::Effect(Some(effect)))
                }
            };
            let value = item
                .as_bool()
                .map(Value::Flag)
                .or_else(|| number(item).map(Value::Number))
                .or_else(vector)
                .or_else(effect)
                .ok_or_else(|| {
                    params.wrong(
                        name,
                        "true, false, a number, a list of 3 numbers or the identity of an effect",
                    )
                })?;
            logic.params.push((name.to_owned(), value));
        }
    }
    table.finish()?;
    Ok(logic)
}

/// Puts the entity of `table` in `world`, whose parent has to be there already.
fn read_entity(world: &mut World, mut table: Reader) -> Result<(), String> {
    let id = table
        .identity("id")?
        .and_then(EntityId::from_bits)
        .ok_or_else(|| table.wrong("id", "there"))?;
    let parent = table.identity("parent")?.and_then(EntityId::from_bits);
    let name = table
        .text("name")?
        .ok_or_else(|| table.wrong("name", "there"))?;
    let (mut position, mut rotation) = ([0.0; 3], Quat::IDENTITY.to_array());
    let mut scale = [1.0; 3];
    table.numbers("position", &mut position)?;
    table.numbers("rotation", &mut rotation)?;
    table.numbers("scale", &mut scale)?;
    let transform = Transform {
        position: Vec3::from(position),
        rotation: Quat::from_array(rotation),
        scale: Vec3::from(scale),
    };
    if (transform.rotation.length_squared() - 1.0).abs() > 1.0e-3 {
        return Err(table.wrong("rotation", "a unit quaternion"));
    }
    let failed = |error| format!("The entity {name}: {error}");
    world.restore(id, name, transform, parent).map_err(failed)?;
    let mut folder = false;
    table.flag("folder", &mut folder)?;
    if folder {
        world.make_folder(id).map_err(failed)?;
    }
    if let Some(mut component) = table.table("camera")? {
        let mut camera = Camera::default();
        component.number("fov_deg", &mut camera.fov_deg)?;
        component.number("near_m", &mut camera.near_m)?;
        component.flag("play_from_here", &mut camera.play_from_here)?;
        component.finish()?;
        world.insert(id, camera);
    }
    if let Some(mut component) = table.table("light")? {
        let kind = match component.text("kind")? {
            None | Some("point") => LightKind::Point,
            Some("spot") => LightKind::Spot,
            Some(_) => return Err(component.wrong("kind", "point or spot")),
        };
        let mut light = Light {
            kind,
            ..Light::default()
        };
        component.numbers("color", &mut light.color)?;
        component.number("intensity", &mut light.intensity)?;
        component.number("range_m", &mut light.range_m)?;
        component.number("spot_angle_deg", &mut light.spot_angle_deg)?;
        component.finish()?;
        world.insert(id, light);
    }
    if let Some(mut component) = table.table("model")? {
        let mut model = Model {
            model: component.identity("model")?.and_then(ModelId::from_bits),
            ..Model::default()
        };
        component.flag("cast_shadows", &mut model.cast_shadows)?;
        component.finish()?;
        world.insert(id, model);
    }
    if let Some(component) = table.table("logic")? {
        world.insert(id, read_logic(component)?);
    }
    if let Some(mut component) = table.table("effect")? {
        let mut effect = Effect {
            effect: component.identity("effect")?.and_then(EffectId::from_bits),
            ..Effect::default()
        };
        component.flag("play_on_start", &mut effect.play_on_start)?;
        component.count("seed", &mut effect.seed)?;
        component.number("intensity", &mut effect.tuning.intensity)?;
        component.numbers("color", &mut effect.tuning.color)?;
        component.number("size", &mut effect.tuning.size)?;
        component.number("rate", &mut effect.tuning.rate)?;
        component.finish()?;
        world.insert(id, effect);
    }
    if let Some(mut component) = table.table("force_field")? {
        let kind = match component.text("kind")? {
            None | Some("wind") => FieldKind::Wind,
            Some("vortex") => FieldKind::Vortex,
            Some("pull") => FieldKind::Pull,
            Some(_) => return Err(component.wrong("kind", "wind, vortex or pull")),
        };
        let mut field = ForceField {
            kind,
            ..ForceField::default()
        };
        component.number("radius_m", &mut field.radius_m)?;
        component.number("strength", &mut field.strength)?;
        component.finish()?;
        world.insert(id, field);
    }
    table.finish()
}

/// What the text of a map holds, without the heights, which are those of the relief
/// without the roads, and without the paint.
struct Decoded {
    map: TerrainMap,
    rivers: RiverNetwork,
    /// Whether the rivers of the map are splines already.
    splines: bool,
    roads: RoadNetwork,
    entities: World,
    painted: bool,
}

fn decode(document: &DocumentMut) -> Result<Decoded, String> {
    let mut file = Reader::new(document);
    let mut terrain = file.table("terrain")?.ok_or("It has no `[terrain]`.")?;
    let mut cells = 0;
    terrain.count("cells", &mut cells)?;
    let step_m = required(&mut terrain, "step_m")?;
    let mut water_level = 0.0;
    terrain.number("water_level", &mut water_level)?;
    // Older maps could switch the automatic forest off.
    terrain.flag("forest", &mut true)?;
    terrain.finish()?;
    let mut rivers = None;
    // A map from before rivers were splines has its own traced once it is read.
    let mut splines = false;
    if let Some(mut table) = file.table("rivers")? {
        table.flag("splines", &mut splines)?;
        let mut params = RiverParams::default();
        table.number("size", &mut params.size)?;
        table.number("source_km2", &mut params.source_km2)?;
        table.finish()?;
        rivers = Some(params);
    }
    let vista = read_vista(&mut file)?;
    let atmosphere = read_atmosphere(&mut file)?;
    let mut trees = read_planted(&mut file)?;
    let courses = read_rivers(&mut file)?;
    let roads = read_roads(&mut file)?;
    let (ground, painted, left_out) = read_ground(&mut file)?;
    trees.leave_out(&left_out);
    let mut entities = World::default();
    for table in file.tables("entities")? {
        read_entity(&mut entities, table)?;
    }
    file.finish()?;
    let map = TerrainMap {
        cells,
        step_m,
        heights: Default::default(),
        water_level,
        forest: true,
        rivers,
        courses: Default::default(),
        trees,
        vista,
        atmosphere,
        roads: Default::default(),
        ground,
        paint: Paint::default(),
    };
    Ok(Decoded {
        map,
        rivers: courses,
        splines,
        roads,
        entities,
        painted,
    })
}

fn invalid(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Writes the map over its files if it has them. The comments of the text stay.
pub fn save(map: &TerrainMap, entities: &World, path: &Path) -> io::Result<()> {
    // Never write files that `load` would refuse.
    map_file::check(map, entities)?;
    text_file::save(path, &document(map, entities))?;
    write(
        &heights::encode(map.natural(), map.cells),
        &heights_path(path),
    )?;
    let paint = paint_path(path);
    if map.paint.covers_ground() {
        return write(&paint_file::encode(&map.paint), &paint);
    }
    // One that was saved over the same map before would not be read, but says
    // otherwise.
    match fs::remove_file(&paint) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

pub fn load(path: &Path) -> io::Result<(TerrainMap, World)> {
    let text = text_file::read(path, VERSION).map_err(invalid)?;
    let Decoded {
        mut map,
        rivers,
        splines,
        roads,
        entities,
        painted,
    } = decode(&text).map_err(invalid)?;
    // Before as much room as the map asks for is made.
    map_file::check_grid(map.cells, map.step_m, map.water_level)?;
    let read = |file: PathBuf| {
        fs::read(&file)
            .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", file.display())))
    };
    let heights = heights::decode(&read(heights_path(path))?, map.cells).map_err(invalid)?;
    map.heights = std::sync::Arc::new(heights);
    if painted {
        map.paint = paint_file::decode(&read(paint_path(path))?).map_err(invalid)?;
    }
    let rivers = match map.rivers {
        Some(settings) if !splines && rivers.is_empty() => convert::rivers_of(&map, &settings),
        _ => rivers,
    };
    map.set_rivers(rivers);
    map.set_roads(roads);
    map_file::check(&map, &entities)?;
    Ok((map, entities))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ecs::id::MaterialId,
        terrain::{
            ground::{TerrainType, TilingMethod, BASE_SLOT, FAR, SLOPE},
            map::DirtyRect,
        },
    };

    /// The stack and its paint come back as they were saved, and a map whose ground was
    /// not changed says nothing of it.
    #[test]
    fn the_ground_and_its_paint_are_saved_and_read_back() {
        let folder = std::env::temp_dir().join(format!("rustgine-ground-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("ground.map.toml");
        let mut map = TerrainMap::flat(64.0, 1.0);
        save(&map, &World::default(), &path).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("[ground"));

        let base = map.ground.layer_mut(BASE_SLOT).unwrap();
        base.look = Look::Material(MaterialId::random());
        base.repeat_m = 3.5;
        base.rules[SLOPE] = Some(Band {
            from: 25.0,
            to: 50.0,
            fade: 1.25,
        });
        let mut track = Layer::new(9, "Track".to_owned());
        track.tint = [0.5, 0.25, 0.125];
        track.terrain = TerrainType::Ice;
        track.biome = Some(5);
        track.tiling.method = TilingMethod::Hex;
        track.tiling.rotation_deg = 15.0;
        track.details[FAR].enabled = true;
        track.details[FAR].material = Some(MaterialId::random());
        track.details[FAR].distance.from = 80.0;
        let mut heath = Biome {
            name: "Heath".to_owned(),
            ..Biome::default()
        };
        heath.grass.height_percent = 50;
        map.ground.biomes[5] = Some(heath);
        map.ground.layers.push(track);
        map.paint = Paint::blank(map.side_m());
        let rect = DirtyRect {
            min: glam::UVec2::new(3, 5),
            max: glam::UVec2::new(5, 6),
        };
        map.paint.write(rect, &[[9, 255], [2, 128]]);
        save(&map, &World::default(), &path).unwrap();
        let (read, _) = load(&path).unwrap();
        assert!(read.ground == map.ground);
        assert!(read.paint == map.paint);
        fs::remove_dir_all(&folder).unwrap();
    }

    /// A map of an earlier version names looks that the program no longer draws.
    #[test]
    fn a_removed_look_becomes_the_checker() {
        let folder = std::env::temp_dir().join(format!("rustgine-looks-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("looks.map.toml");
        let mut map = TerrainMap::flat(64.0, 1.0);
        let base = map.ground.layer_mut(BASE_SLOT).unwrap();
        base.look = Look::Color;
        base.repeat_m = 3.6;
        base.tint = [1.0; 3];
        save(&map, &World::default(), &path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text.replace("look = \"color\"", "look = \"rock\"")).unwrap();
        let (read, _) = load(&path).unwrap();
        let base = read.ground.layer(BASE_SLOT).unwrap();
        assert_eq!((base.look, base.repeat_m), (Look::Checker, REPEAT_M));
        assert_eq!(base.tint, base.default_tint());
        fs::remove_dir_all(&folder).unwrap();
    }
}
