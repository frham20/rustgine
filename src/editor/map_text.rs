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
//! forest = true
//!
//! [rivers]                  # none on a map without rivers
//! size = 1.0
//! source_km2 = 0.1
//!
//! [vista]
//! kind = "water"            # mountains, hills, flat or water
//!
//! [biome]                   # the keys of a `.biome.toml`, and `name`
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
//! [[ground.layers]]         # the whole stack, from the bottom up
//! slot = 3                  # what the paint knows the layer by
//! name = "Rock"
//! look = "rock"             # a key of `ground::BUILT_IN` or "color", else `material`
//! repeat_m = 3.6
//! tint = [1.0, 1.0, 1.0]
//! grass = false
//! trees = false
//! automatic = true          # placed by the rules, and not only by the brush
//! amount = 1.0
//! slope = [38.0, 90.0, 6.0] # from, to and fade, of each rule that bounds the layer
//! patches = [38.0, 0.2]     # their size and strength, if it has any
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
        component::{Camera, Light, LightKind, Logic, Model, Value},
        id::{EntityId, MaterialId, ModelId},
        transform::Transform,
        world::World,
    },
    models::file::write,
    roads::network::{Height, Point, PointId, Road, RoadId, RoadNetwork, Style, Surface, HEIGHT_M},
    terrain::{
        generator::hydrology::RiverParams,
        ground::{
            Band, Ground, Layer, Look, Patches, ALTITUDE, BUILT_IN, EARTH_SLOT, FOREST_FLOOR_SLOT,
            LAYERS, MOISTURE, PLAIN_LOOK, ROCK_SLOT, RULES, SCREE_SLOT, SHORE_SLOT, SLOPE,
            SNOW_SLOT,
        },
        map::TerrainMap,
        paint::Paint,
        trees::{ErasedDisc, PlacedTree, TreeLayer, ANY_SPECIES},
        vista::{VistaKind, VistaParams},
    },
    text_file::{self, to_number, Reader},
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
    table["forest"] = text_file::flag(map.forest);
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

fn biome_table(biome: &Biome) -> Table {
    let mut document = biomes::file::document(biome);
    document.remove("version");
    document["name"] = text_file::text(&biome.name);
    document.into_table()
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

fn layer_table(layer: &Layer) -> Table {
    let mut table = Table::new();
    table["slot"] = text_file::integer(u32::from(layer.slot));
    table["name"] = text_file::text(&layer.name);
    match layer.look {
        Look::Material(id) => table["material"] = text_file::identity(id.bits()),
        Look::BuiltIn(look) => table["look"] = text_file::text(BUILT_IN[look].key),
        Look::Color => table["look"] = text_file::text(PLAIN_LOOK),
    }
    table["repeat_m"] = text_file::number(layer.repeat_m);
    table["tint"] = text_file::numbers(&layer.tint);
    table["grass"] = text_file::flag(layer.grass);
    table["trees"] = text_file::flag(layer.trees);
    table["automatic"] = text_file::flag(layer.automatic);
    table["amount"] = text_file::number(layer.amount);
    for (band, rule) in layer.rules.iter().zip(&RULES) {
        if let Some(Band { from, to, fade }) = *band {
            table[rule.key] = text_file::numbers(&[from, to, fade]);
        }
    }
    if layer.patches.strength > 0.0 {
        let Patches { size_m, strength } = layer.patches;
        table["patches"] = text_file::numbers(&[size_m, strength]);
    }
    table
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
        let layers: ArrayOfTables = ground.layers.iter().map(layer_table).collect();
        table["layers"] = Item::ArrayOfTables(layers);
    }
    Some(table)
}

/// The look that a file names, if it names one.
fn read_look(table: &mut Reader) -> Result<Option<Look>, String> {
    if let Some(id) = table.identity("material")?.and_then(MaterialId::from_bits) {
        return Ok(Some(Look::Material(id)));
    }
    let Some(key) = table.text("look")? else {
        return Ok(None);
    };
    let built_in = BUILT_IN.iter().position(|look| look.key == key);
    match built_in {
        Some(look) => Ok(Some(Look::BuiltIn(look))),
        None if key == PLAIN_LOOK => Ok(Some(Look::Color)),
        None => Err(table.wrong("look", "the key of a look, or \"color\"")),
    }
}

/// What a layer looks like and what grows on it, over what `layer` has.
fn read_appearance(table: &mut Reader, layer: &mut Layer) -> Result<(), String> {
    if let Some(look) = read_look(table)? {
        layer.look = look;
    }
    table.number("repeat_m", &mut layer.repeat_m)?;
    table.numbers("tint", &mut layer.tint)?;
    table.flag("grass", &mut layer.grass)?;
    table.flag("trees", &mut layer.trees)?;
    Ok(())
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
    read_appearance(&mut table, &mut layer)?;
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
    let mut patches = [layer.patches.size_m, layer.patches.strength];
    table.numbers("patches", &mut patches)?;
    let [size_m, strength] = patches;
    layer.patches = Patches { size_m, strength };
    table.finish()?;
    Ok(layer.clamped())
}

/// The ground as maps kept it before the stack: the layers that placed themselves, the
/// numbers that placed them and the painted layers. Each number moves the rule that
/// took its place by as much as it differs from what it was, and the rest is as a new
/// map has it.
fn read_fixed_layers(table: &mut Reader) -> Result<Ground, String> {
    let mut ground = Ground::default();
    if let Some(mut rules) = table.table("rules")? {
        // The key, the number that it was, then the rule of the layer that it moves.
        let moves = [
            ("earth_slope_deg", 30.0, EARTH_SLOT, SLOPE, false),
            ("cliff_slope_deg", 35.0, ROCK_SLOT, SLOPE, false),
            ("shore_width_m", 4.5, SHORE_SLOT, ALTITUDE, true),
            ("scree_altitude_m", 220.0, SCREE_SLOT, ALTITUDE, false),
            ("scree_slope_deg", 47.0, SCREE_SLOT, SLOPE, true),
            ("snow_altitude_m", 430.0, SNOW_SLOT, ALTITUDE, false),
            ("snow_slope_deg", 46.0, SNOW_SLOT, SLOPE, true),
            ("forest_moisture", 0.62, FOREST_FLOOR_SLOT, MOISTURE, false),
        ];
        for (key, was, slot, rule, upper) in moves {
            let mut value = was;
            rules.number(key, &mut value)?;
            let band = (ground.layer_mut(slot)).and_then(|layer| layer.rules[rule].as_mut());
            if let Some(band) = band {
                if upper {
                    band.to += value - was;
                } else {
                    band.from += value - was;
                }
            }
        }
        let mut amount = 1.0;
        rules.number("forest_amount", &mut amount)?;
        if let Some(layer) = ground.layer_mut(FOREST_FLOOR_SLOT) {
            layer.amount = amount;
        }
        // Nothing of the stack is what this was.
        rules.number("meadow_amount", &mut amount)?;
        rules.finish()?;
    }
    for (slot, look) in (0..).zip(&BUILT_IN) {
        if let Some(mut own) = table.table(look.key)? {
            if let Some(layer) = ground.layer_mut(slot) {
                read_appearance(&mut own, layer)?;
            }
            own.finish()?;
        }
    }
    for mut own in table.tables("painted")? {
        // The paint of these layers is at 6 and up.
        let mut place = 10;
        own.count("slot", &mut place)?;
        if place >= 10 {
            return Err(own.wrong("slot", "one from 0 to 9"));
        }
        let slot = 6 + place as u8;
        let name = own.text("name")?.unwrap_or("Paint").to_owned();
        let mut layer = Layer::new(slot, name);
        read_appearance(&mut own, &mut layer)?;
        own.finish()?;
        ground.layers.retain(|other| other.slot != slot);
        ground.layers.push(layer);
    }
    for layer in &mut ground.layers {
        *layer = layer.clone().clamped();
    }
    Ok(ground)
}

/// The ground of a map, and whether it has paint.
fn read_ground(file: &mut Reader) -> Result<(Ground, bool), String> {
    let mut paint = false;
    let Some(mut table) = file.table("ground")? else {
        return Ok((Ground::default(), paint));
    };
    table.flag("paint", &mut paint)?;
    let layers = table.tables("layers")?;
    let ground = if layers.is_empty() {
        read_fixed_layers(&mut table)?
    } else {
        let mut ground = Ground { layers: Vec::new() };
        for layer in layers {
            let layer = read_layer(layer, &ground)?;
            ground.layers.push(layer);
        }
        ground
    };
    table.finish()?;
    Ok((ground, paint))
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
        .roads()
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
    table
}

fn document(map: &TerrainMap, entities: &World) -> DocumentMut {
    let mut out = text_file::new(VERSION);
    out["terrain"] = Item::Table(terrain_table(map));
    if let Some(rivers) = &map.rivers {
        let mut table = Table::new();
        table["size"] = text_file::number(rivers.size);
        table["source_km2"] = text_file::number(rivers.source_km2);
        out["rivers"] = Item::Table(table);
    }
    out["vista"] = Item::Table(vista_table(&map.vista));
    if map.biome != Biome::default() {
        out["biome"] = Item::Table(biome_table(&map.biome));
    }
    if map.atmosphere != Atmosphere::default() {
        out["atmosphere"] = Item::Table(atmosphere_table(&map.atmosphere));
    }
    if !map.trees.is_empty() {
        out["planted"] = Item::Table(planted_table(&map.trees));
    }
    if let Some(table) = ground_table(map) {
        out["ground"] = Item::Table(table);
    }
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

fn read_biome(file: &mut Reader) -> Result<Biome, String> {
    let Some(mut table) = file.table("biome")? else {
        return Ok(Biome::default());
    };
    let name = table.text("name")?.map(clean_name);
    let mut biome = biomes::file::decode(table)?;
    biome.name = name.unwrap_or(biome.name);
    Ok(biome)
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
        points.push((PointId(id), Point { position, height }));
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
        roads.push(Road {
            id: RoadId(id),
            name,
            style: style.clamped(),
            points: through,
        });
    }
    RoadNetwork::from_parts(points, roads)
        .map_err(|error| format!("The roads are not valid: {error}."))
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
            let value = item
                .as_bool()
                .map(Value::Flag)
                .or_else(|| number(item).map(Value::Number))
                .or_else(vector)
                .ok_or_else(|| {
                    params.wrong(name, "true, false, a number or a list of 3 numbers")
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
    table.finish()
}

/// What the text of a map holds, without the heights, which are those of the relief
/// without the roads, and without the paint.
struct Decoded {
    map: TerrainMap,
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
    let (mut water_level, mut forest) = (0.0, true);
    terrain.number("water_level", &mut water_level)?;
    terrain.flag("forest", &mut forest)?;
    terrain.finish()?;
    let mut rivers = None;
    if let Some(mut table) = file.table("rivers")? {
        let mut params = RiverParams::default();
        table.number("size", &mut params.size)?;
        table.number("source_km2", &mut params.source_km2)?;
        table.finish()?;
        rivers = Some(params);
    }
    let vista = read_vista(&mut file)?;
    let biome = read_biome(&mut file)?;
    let atmosphere = read_atmosphere(&mut file)?;
    let trees = read_planted(&mut file)?;
    let roads = read_roads(&mut file)?;
    let (ground, painted) = read_ground(&mut file)?;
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
        forest,
        rivers,
        trees,
        vista,
        biome,
        atmosphere,
        roads: Default::default(),
        ground,
        paint: Paint::default(),
    };
    Ok(Decoded {
        map,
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
    map.set_roads(roads);
    map_file::check(&map, &entities)?;
    Ok((map, entities))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ecs::id::MaterialId, terrain::map::DirtyRect};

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

        let earth = map.ground.layer_mut(EARTH_SLOT).unwrap();
        earth.look = Look::Material(MaterialId::random());
        earth.repeat_m = 3.5;
        earth.rules[MOISTURE] = Some(Band {
            from: 0.25,
            to: 0.5,
            fade: 0.125,
        });
        let mut track = Layer::new(9, "Track".to_owned());
        track.tint = [0.5, 0.25, 0.125];
        track.grass = true;
        map.ground.layers.insert(2, track);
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

    /// A ground that a map saved before the stack keeps its layers, its rules and its
    /// paint layers.
    #[test]
    fn the_ground_of_an_older_map_is_read_into_the_stack() {
        let text = "version = 1\n\
                    [ground.rules]\ncliff_slope_deg = 40.0\n\
                    [ground.meadow]\ntint = [0.5, 0.5, 0.5]\n\
                    [[ground.painted]]\nslot = 2\nname = \"Sand\"\n";
        let document = text.parse().unwrap();
        let mut file = Reader::new(&document);
        file.count("version", &mut 0).unwrap();
        let (ground, painted) = read_ground(&mut file).unwrap();
        assert!(!painted);
        let new = Ground::default();
        let slope = |ground: &Ground| ground.layer(ROCK_SLOT).unwrap().rules[SLOPE].unwrap().from;
        assert_eq!(slope(&ground), slope(&new) + 5.0);
        assert_eq!(ground.layer(0).unwrap().tint, [0.5; 3]);
        assert_eq!(ground.layers.last().unwrap().name, "Sand");
        assert_eq!(ground.layers.last().unwrap().slot, 8);
    }
}
