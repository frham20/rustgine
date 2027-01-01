//! The files of a map. It is saved as the text of `.map.toml` (`map_text`). The
//! binary `.rgterrain` of earlier builds is read, as the end of the name says.
//! Version 1 of it, all values little-endian:
//!
//! - magic `RGTERRAN`, then `u32` version, `u32` cells, `f32` spacing, `f32`
//!   water level and `u32` optional sections;
//! - with bit 2, the river size and stream source in km² as two `f32`: the map has rivers
//!   and lakes above its water level;
//! - `(cells + 1)²` heights as `f32`, without the roads;
//! - with bit 0, the runoff, and with bit 1, the sediment, two layers of the same size that
//!   nothing uses: they are read past and never written. A map with bit 0 and not bit 2 has
//!   rivers of the default settings;
//! - with bit 3, the trees placed by hand: a `u32` count of trees, a `u32` count
//!   of erased discs, then each tree as world X, world Z and height and each disc
//!   as world X, world Z and radius, all `f32`. Files without it have none;
//! - bit 4 said that the map had no automatic forest: read, never written;
//! - with bit 5, the vista, after the river settings: its kind and seed as two
//!   `u32`, then its height, scale, roughness, blend, foot, depth and shore width
//!   as seven `f32`. Files without it have the mountains that maps had before the sea became the
//!   default. New files always have it;
//! - with bit 6, the tree of the forest, after the vista: the parameters of a
//!   tree of the tree editor, `binary::CONIFER_PARAMS` words. This is how maps
//!   kept their tree before biomes. Maps no longer grow those trees: it is read
//!   past, and the trees placed by hand of it are left out;
//! - with bit 7, the biome of the map, after the trees placed by hand and their
//!   species, and up to the checksum: see `biomes::binary`. Files without it have no
//!   biome, or the biome of one tree that bit 6 gives. It is read as the biome of the
//!   layer of the default ground;
//! - with bit 8, the tree of the biome that each placed tree is, after the trees
//!   placed by hand: one byte each, the index of the tree, or 255 for one that the
//!   biome picks; padded with zeros to whole words. Files without it have every
//!   placed tree picked by the biome;
//! - with bit 9, the atmosphere of the map, after the biome: the numbers of
//!   `Atmosphere::visit`, one 4-byte word each (`atmosphere::binary`). Files
//!   without it have the default atmosphere;
//! - with bit 10, the entities of the scene, after the atmosphere: a `u32` count,
//!   then each entity (identity, parent, name, transform, components) and the
//!   length of the section as a last `u32`, which tells where it begins, since the
//!   biome before it takes the rest of the file (`ecs::binary`). Files without it
//!   have no entities;
//! - with bit 11, distances of the trees of the tree editor, at the end of the
//!   biome's section (`biomes::binary`), so that it needs bit 7: read past;
//! - bit 12 says that the atmosphere begins with the elevation and the azimuth of
//!   the Sun, so that it needs bit 9. Files without it have one word there, the
//!   time of day in minutes, which gives the place of the Sun. New files that have
//!   an atmosphere always have it;
//! - with bit 13, the roads, after the atmosphere and before the entities: see
//!   `roads::binary`. Like that of the entities the section ends with its own length. The
//!   heights are then those of the relief without the roads, which are laid over it again
//!   when the file is read. Files without it have no roads;
//! - with bit 14, the models of the trees of the biome, in its section
//!   (`biomes::binary`), so that it needs bit 7;
//! - a `u64` checksum (FNV-1a over the 32-bit words) of everything before it.

use super::map_text;
use crate::atmosphere::{self, Atmosphere};
use crate::biomes::{binary, biome::Biome};
use crate::ecs::{binary as entity_binary, world::World};
use crate::profiler::heap::{self, Tag};
use crate::roads::{binary as road_binary, layer::RoadLayer, network::RoadNetwork};
use crate::terrain::water::convert;
use crate::terrain::{
    generator::hydrology::RiverParams,
    ground::Ground,
    map::{grid_for, TerrainMap, CELL_BLOCK, MAX_SIDE_M, MAX_STEP_M, MIN_SIDE_M, MIN_STEP_M},
    trees::{
        ErasedDisc, PlacedTree, TreeLayer, ANY_SPECIES, MAX_ERASED, MAX_HEIGHT_M, MAX_PLACED,
        MIN_HEIGHT_M,
    },
    vista::{VistaKind, VistaParams},
};
use glam::Vec2;
use rayon::prelude::*;
use std::{
    fs::File,
    io::{Error, ErrorKind, Read, Result, Seek, SeekFrom},
    ops::RangeInclusive,
    path::Path,
};

pub const EXTENSION: &str = "rgterrain";

const MAGIC: [u8; 8] = *b"RGTERRAN";
const VERSION: u32 = 1;
const HEADER_BYTES: usize = 28;
const CHECKSUM_BYTES: usize = 8;
const FLOW: u32 = 1;
const SEDIMENT: u32 = 2;
const RIVERS: u32 = 4;
const RIVERS_BYTES: usize = 8;
const TREES: u32 = 8;
const NO_FOREST: u32 = 16;
const VISTA: u32 = 32;
const VISTA_BYTES: usize = 36;
const SPECIES: u32 = 64;
const BIOME: u32 = 128;
const KINDS: u32 = 256;
const ATMOSPHERE: u32 = 512;
const ENTITIES: u32 = 1024;
const LODS: u32 = 2048;
const SUN: u32 = 4096;
const ROADS: u32 = 8192;
const MODELS: u32 = 16384;
const SPECIES_BYTES: usize = 4 * binary::CONIFER_PARAMS;
const TREES_HEADER_BYTES: usize = 8;
const TREE_BYTES: usize = 12;
const CHUNK_BYTES: usize = 1 << 16;

/// Reads a map and its entities from a file of either format.
pub fn load(path: &Path) -> Result<(TerrainMap, World)> {
    let _tag = heap::tagged(Tag::Terrain);
    match crate::content::name_of(path, map_text::SUFFIX) {
        Some(_) => map_text::load(path),
        None => load_binary(path),
    }
}

/// Refuses a map that could not be read back once written.
pub(super) fn check(map: &TerrainMap, entities: &World) -> Result<()> {
    let samples = check_grid(map.cells, map.step_m, map.water_level)?;
    if map.natural().len() != samples {
        return Err(invalid("the map has the wrong number of samples"));
    }
    check_finite(map.natural())?;
    check_trees(&map.trees)?;
    for biome in map.ground.biomes.iter().flatten() {
        check_biome(biome)?;
    }
    if let Some(rivers) = &map.rivers {
        check_finite(&[rivers.size, rivers.source_km2])?;
    }
    encode_entities(entities)?;
    encode_roads(map.roads.network()).map(drop)
}

/// Writes `map` and its entities next to `path` first and then renames it over
/// `path`, so a failed save leaves the previous file as it was.
#[cfg(test)]
use std::{fs, io::Write};

#[cfg(test)]
fn save_binary(map: &TerrainMap, entities: &World, path: &Path) -> Result<()> {
    // Never write a file that `load` would refuse.
    let samples = check_grid(map.cells, map.step_m, map.water_level)?;
    if map.natural().len() != samples {
        return Err(invalid("the map has the wrong number of samples"));
    }
    check_finite(map.natural())?;
    check_trees(&map.trees)?;
    check_biome(&binary_biome(map))?;
    let entity_bytes = encode_entities(entities)?;
    let road_bytes = encode_roads(map.roads.network())?;
    let mut name = path
        .file_name()
        .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "the path names no file"))?
        .to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let temporary = path.with_file_name(name);
    let result = write(map, &road_bytes, &entity_bytes, &temporary)
        .and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// The one biome that the binary format holds: that of the first slot.
#[cfg(test)]
fn binary_biome(map: &TerrainMap) -> Biome {
    map.ground.biomes[0].clone().unwrap_or_default()
}

#[cfg(test)]
fn write(map: &TerrainMap, road_bytes: &[u8], entity_bytes: &[u8], path: &Path) -> Result<()> {
    let biome = binary_biome(map);
    let flags = if map.rivers.is_some() { RIVERS } else { 0 }
        | if map.trees.is_empty() { 0 } else { TREES }
        // Always written: a file without a vista is one of the maps that were made
        // before the sea was the default, and has mountains.
        | VISTA
        | if map.ground.biomes[0] == Ground::default().biomes[0] {
            0
        } else {
            BIOME
        }
        | if biome.trees.is_empty() { 0 } else { MODELS }
        | if map.atmosphere == Atmosphere::default() {
            0
        } else {
            ATMOSPHERE | SUN
        }
        | if road_bytes.is_empty() { 0 } else { ROADS }
        | if entity_bytes.is_empty() { 0 } else { ENTITIES }
        | if map
            .trees
            .placed
            .iter()
            .any(|tree| tree.species != ANY_SPECIES)
        {
            KINDS
        } else {
            0
        };
    let mut header = Vec::with_capacity(HEADER_BYTES);
    header.extend(MAGIC);
    header.extend(VERSION.to_le_bytes());
    header.extend(map.cells.to_le_bytes());
    header.extend(map.step_m.to_le_bytes());
    header.extend(map.water_level.to_le_bytes());
    header.extend(flags.to_le_bytes());
    if let Some(rivers) = &map.rivers {
        header.extend(rivers.size.to_le_bytes());
        header.extend(rivers.source_km2.to_le_bytes());
    }
    if flags & VISTA != 0 {
        let v = &map.vista;
        header.extend(v.kind.to_bits().to_le_bytes());
        header.extend(v.seed.to_le_bytes());
        for value in [
            v.height,
            v.scale,
            v.roughness,
            v.blend,
            v.foot_m,
            v.depth_m,
            v.shore_m,
        ] {
            header.extend(value.to_le_bytes());
        }
    }

    let mut file = File::create(path)?;
    let mut checksum = Checksum::new();
    checksum.add(&header);
    file.write_all(&header)?;
    let mut chunk = Vec::with_capacity(CHUNK_BYTES);
    for values in map.natural().chunks(CHUNK_BYTES / 4) {
        chunk.clear();
        chunk.extend(values.iter().flat_map(|value| value.to_le_bytes()));
        checksum.add(&chunk);
        file.write_all(&chunk)?;
    }
    if flags & TREES != 0 {
        let trees = &map.trees;
        let mut bytes = Vec::with_capacity(
            TREES_HEADER_BYTES + TREE_BYTES * (trees.placed.len() + trees.erased.len()),
        );
        bytes.extend((trees.placed.len() as u32).to_le_bytes());
        bytes.extend((trees.erased.len() as u32).to_le_bytes());
        for tree in &trees.placed {
            bytes.extend(
                [tree.position.x, tree.position.y, tree.height]
                    .map(f32::to_le_bytes)
                    .concat(),
            );
        }
        for disc in &trees.erased {
            bytes.extend(
                [disc.center.x, disc.center.y, disc.radius]
                    .map(f32::to_le_bytes)
                    .concat(),
            );
        }
        checksum.add(&bytes);
        file.write_all(&bytes)?;
    }
    if flags & KINDS != 0 {
        let mut bytes: Vec<u8> = map.trees.placed.iter().map(|tree| tree.species).collect();
        bytes.resize(kinds_bytes(bytes.len()), 0);
        checksum.add(&bytes);
        file.write_all(&bytes)?;
    }
    if flags & BIOME != 0 {
        let bytes = binary::encode(&biome);
        checksum.add(&bytes);
        file.write_all(&bytes)?;
    }
    if flags & ATMOSPHERE != 0 {
        let bytes = atmosphere::binary::encode(&map.atmosphere);
        checksum.add(&bytes);
        file.write_all(&bytes)?;
    }
    if flags & ROADS != 0 {
        checksum.add(road_bytes);
        file.write_all(road_bytes)?;
    }
    if flags & ENTITIES != 0 {
        checksum.add(entity_bytes);
        file.write_all(entity_bytes)?;
    }
    file.write_all(&checksum.0.to_le_bytes())?;
    // The data has to be on disk before the rename replaces the previous file.
    file.sync_all()
}

/// Reads a `.rgterrain` file. The header and the file length are checked before
/// anything large is allocated.
fn load_binary(path: &Path) -> Result<(TerrainMap, World)> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    let mut header = [0; HEADER_BYTES];
    file.read_exact(&mut header).map_err(|error| {
        if error.kind() == ErrorKind::UnexpectedEof {
            invalid("not a terrain file: it is too short")
        } else {
            error
        }
    })?;
    if header[..8] != MAGIC {
        return Err(invalid("not a Rustgine terrain file"));
    }
    let word = |at: usize| [header[at], header[at + 1], header[at + 2], header[at + 3]];
    let version = u32::from_le_bytes(word(8));
    if version != VERSION {
        return Err(invalid(format!("unsupported format version {version}")));
    }
    let cells = u32::from_le_bytes(word(12));
    let step_m = f32::from_le_bytes(word(16));
    let water_level = f32::from_le_bytes(word(20));
    let flags = u32::from_le_bytes(word(24));
    let samples = check_grid(cells, step_m, water_level)?;
    if flags
        & !(FLOW
            | SEDIMENT
            | RIVERS
            | TREES
            | NO_FOREST
            | VISTA
            | SPECIES
            | BIOME
            | KINDS
            | ATMOSPHERE
            | ENTITIES
            | LODS
            | SUN
            | ROADS
            | MODELS)
        != 0
    {
        return Err(invalid("the file has unknown layers"));
    }
    let entity_bytes = if flags & ENTITIES != 0 {
        let bounds = entity_binary::MIN_BYTES..=entity_binary::MAX_BYTES;
        section_length(&mut file, length, 0, bounds)
            .ok_or_else(|| invalid("the entities of the file are damaged"))?
    } else {
        0
    };
    let road_bytes = if flags & ROADS != 0 {
        let bounds = road_binary::MIN_BYTES..=road_binary::MAX_BYTES;
        section_length(&mut file, length, entity_bytes, bounds)
            .ok_or_else(|| invalid("the roads of the file are damaged"))?
    } else {
        0
    };
    let atmosphere_bytes = match (flags & ATMOSPHERE != 0, flags & SUN != 0) {
        (true, true) => atmosphere::binary::BYTES,
        (true, false) => atmosphere::binary::TIMED_BYTES,
        (false, false) => 0,
        (false, true) => {
            return Err(invalid(
                "the file places the Sun of an atmosphere that it does not have",
            ))
        }
    };
    let arrays = 1 + u64::from((flags & (FLOW | SEDIMENT)).count_ones());
    let settings = if flags & RIVERS != 0 { RIVERS_BYTES } else { 0 }
        + if flags & VISTA != 0 { VISTA_BYTES } else { 0 }
        + if flags & SPECIES != 0 {
            SPECIES_BYTES
        } else {
            0
        }
        // At the end of the file, before the checksum, but of a fixed length.
        + atmosphere_bytes
        + road_bytes
        + entity_bytes;
    let expected = (HEADER_BYTES + settings + CHECKSUM_BYTES) as u64 + arrays * samples as u64 * 4;
    // The trees and the biome follow the arrays. The counts of the trees and the
    // end of the file say how long each of them is.
    let with_trees = flags & TREES != 0;
    let with_biome = flags & BIOME != 0;
    // The species of the trees belong to the trees.
    if flags & KINDS != 0 && !with_trees {
        return Err(invalid(
            "the file gives species to trees that it does not have",
        ));
    }
    if flags & (LODS | MODELS) != 0 && !with_biome {
        return Err(invalid(
            "the file describes trees of a biome that it does not have",
        ));
    }
    let shortest = expected
        + if with_trees {
            TREES_HEADER_BYTES as u64
        } else {
            0
        }
        + if with_biome {
            binary::MIN_BYTES as u64
        } else {
            0
        };
    if length < shortest || (!with_trees && !with_biome && length != expected) {
        return Err(invalid(format!(
            "the file is truncated or damaged: {length} bytes instead of {expected}"
        )));
    }

    let mut checksum = Checksum::new();
    checksum.add(&header);
    let mut rivers = (flags & FLOW != 0).then(RiverParams::default);
    if flags & RIVERS != 0 {
        let mut bytes = [0; RIVERS_BYTES];
        file.read_exact(&mut bytes)?;
        checksum.add(&bytes);
        let [a, b, c, d, e, f, g, h] = bytes;
        let size = f32::from_le_bytes([a, b, c, d]);
        let source_km2 = f32::from_le_bytes([e, f, g, h]);
        check_finite(&[size, source_km2])?;
        rivers = Some(RiverParams { size, source_km2 });
    }
    let mut vista = VistaParams::mountains();
    if flags & VISTA != 0 {
        let mut bytes = [0; VISTA_BYTES];
        file.read_exact(&mut bytes)?;
        checksum.add(&bytes);
        let words = bytes.as_chunks::<4>().0;
        let float = |i: usize| f32::from_le_bytes(words[i]);
        let kind = VistaKind::from_bits(u32::from_le_bytes(words[0]))
            .ok_or_else(|| invalid("the vista of the file is not a known kind"))?;
        let values = [2, 3, 4, 5, 6, 7, 8].map(float);
        check_finite(&values)?;
        vista = VistaParams {
            kind,
            seed: u32::from_le_bytes(words[1]),
            height: values[0],
            scale: values[1],
            roughness: values[2],
            blend: values[3],
            foot_m: values[4],
            depth_m: values[5],
            shore_m: values[6],
        }
        .clamped();
    }
    let mut biome = Biome::default();
    // The entries of the biome that are left out, a bit for each.
    let mut left_out = 0;
    if flags & SPECIES != 0 {
        let mut bytes = [0; SPECIES_BYTES];
        file.read_exact(&mut bytes)?;
        checksum.add(&bytes);
        left_out = 1;
    }
    let heights = read_layer(&mut file, &mut checksum, samples)?;
    for _ in 1..arrays {
        read_layer(&mut file, &mut checksum, samples)?;
    }
    let (mut trees, trees_bytes) = if with_trees {
        read_trees(
            &mut file,
            &mut checksum,
            length - expected,
            flags & KINDS != 0,
        )?
    } else {
        (TreeLayer::default(), 0)
    };
    let biome_bytes = length - expected - trees_bytes;
    if with_biome {
        let (lods, models) = (flags & LODS != 0, flags & MODELS != 0);
        (biome, left_out) = read_biome(&mut file, &mut checksum, biome_bytes, lods, models)?;
    } else if biome_bytes != 0 {
        return Err(invalid("the file is truncated or damaged"));
    }
    let mut atmosphere = Atmosphere::default();
    if flags & ATMOSPHERE != 0 {
        let mut bytes = vec![0; atmosphere_bytes];
        file.read_exact(&mut bytes)?;
        checksum.add(&bytes);
        atmosphere = if flags & SUN != 0 {
            atmosphere::binary::decode(&bytes)
        } else {
            atmosphere::binary::decode_timed(&bytes)
        }
        .map_err(invalid)?;
    }
    let mut roads = RoadNetwork::default();
    if flags & ROADS != 0 {
        let mut bytes = vec![0; road_bytes];
        file.read_exact(&mut bytes)?;
        checksum.add(&bytes);
        roads = road_binary::decode(&bytes).map_err(invalid)?;
    }
    let mut entities = World::default();
    if flags & ENTITIES != 0 {
        let mut bytes = vec![0; entity_bytes];
        file.read_exact(&mut bytes)?;
        checksum.add(&bytes);
        entities = entity_binary::decode(&bytes).map_err(invalid)?;
    }
    let mut stored = [0; CHECKSUM_BYTES];
    file.read_exact(&mut stored)?;
    if u64::from_le_bytes(stored) != checksum.0 {
        return Err(invalid("the file is damaged: its checksum does not match"));
    }
    // The format predates the ground: its biome goes to the layer of the default one.
    let mut ground = Ground::default();
    if flags & (SPECIES | BIOME) != 0 {
        ground.wear_on_base(biome);
    }
    trees.leave_out(&[left_out]);
    let mut map = TerrainMap {
        cells,
        step_m,
        heights: std::sync::Arc::new(heights),
        water_level,
        forest: true,
        rivers,
        courses: Default::default(),
        trees,
        vista,
        atmosphere,
        roads: RoadLayer::default(),
        ground,
        paint: Default::default(),
    };
    check_finite(&map.heights)?;
    // These files are from before rivers were splines.
    if let Some(settings) = map.rivers {
        let rivers = convert::rivers_of(&map, &settings);
        map.set_rivers(rivers);
    }
    map.set_roads(roads);
    Ok((map, entities))
}

/// The length of a section that ends with it and lies before the checksum and the `after`
/// bytes that precede this, if it is within `bounds` and fits in the file. Leaves the file
/// where it was after the header.
fn section_length(
    file: &mut File,
    length: u64,
    after: usize,
    bounds: RangeInclusive<usize>,
) -> Option<usize> {
    let room = (length as usize).checked_sub(HEADER_BYTES + CHECKSUM_BYTES + after)?;
    if room < *bounds.start() {
        return None;
    }
    let end = (HEADER_BYTES + room) as u64;
    file.seek(SeekFrom::Start(end - 4)).ok()?;
    let mut word = [0; 4];
    file.read_exact(&mut word).ok()?;
    file.seek(SeekFrom::Start(HEADER_BYTES as u64)).ok()?;
    let bytes = u32::from_le_bytes(word) as usize;
    (bounds.contains(&bytes) && bytes.is_multiple_of(4) && bytes <= room).then_some(bytes)
}

fn read_layer(file: &mut File, checksum: &mut Checksum, samples: usize) -> Result<Vec<f32>> {
    let mut values = Vec::with_capacity(samples);
    let mut chunk = vec![0; CHUNK_BYTES];
    while values.len() < samples {
        let bytes = &mut chunk[..CHUNK_BYTES.min((samples - values.len()) * 4)];
        file.read_exact(bytes)?;
        checksum.add(bytes);
        let words = bytes.as_chunks::<4>().0;
        values.extend(words.iter().map(|&word| f32::from_le_bytes(word)));
    }
    Ok(values)
}

/// Reads the trees section, which takes at most `room` bytes: its counts are
/// checked against that before anything is allocated. With `kinds`, the species
/// of the placed trees follow. Returns the trees and the length of the section.
fn read_trees(
    file: &mut File,
    checksum: &mut Checksum,
    room: u64,
    kinds: bool,
) -> Result<(TreeLayer, u64)> {
    let mut counts = [0; TREES_HEADER_BYTES];
    file.read_exact(&mut counts)?;
    checksum.add(&counts);
    let [a, b, c, d, e, f, g, h] = counts;
    let placed = u32::from_le_bytes([a, b, c, d]) as usize;
    let erased = u32::from_le_bytes([e, f, g, h]) as usize;
    let kinds_length = if kinds { kinds_bytes(placed) } else { 0 };
    let length = (TREES_HEADER_BYTES + TREE_BYTES * (placed + erased) + kinds_length) as u64;
    if placed > MAX_PLACED || erased > MAX_ERASED || length > room {
        return Err(invalid("the trees of the file are damaged"));
    }
    let mut bytes = vec![0; TREE_BYTES * (placed + erased)];
    file.read_exact(&mut bytes)?;
    checksum.add(&bytes);
    let mut species = vec![ANY_SPECIES; placed];
    if kinds {
        let mut padded = vec![0; kinds_length];
        file.read_exact(&mut padded)?;
        checksum.add(&padded);
        species.copy_from_slice(&padded[..placed]);
    }
    let mut values = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&word| f32::from_le_bytes(word));
    let mut next = || values.next().unwrap_or_default();
    let layer = TreeLayer {
        placed: species
            .into_iter()
            .map(|species| PlacedTree {
                position: Vec2::new(next(), next()),
                height: next(),
                species,
            })
            .collect(),
        erased: (0..erased)
            .map(|_| ErasedDisc {
                center: Vec2::new(next(), next()),
                radius: next(),
            })
            .collect(),
    };
    check_trees(&layer)?;
    Ok((layer, length))
}

/// The length of the species of `count` placed trees: a byte each, to a word.
fn kinds_bytes(count: usize) -> usize {
    count.next_multiple_of(4)
}

/// Reads the biome section, which is `section` bytes long.
fn read_biome(
    file: &mut File,
    checksum: &mut Checksum,
    section: u64,
    lods: bool,
    models: bool,
) -> Result<(Biome, u8)> {
    if !(binary::MIN_BYTES as u64..=binary::MAX_BYTES as u64).contains(&section) {
        return Err(invalid("the biome of the file is damaged"));
    }
    let mut bytes = vec![0; section as usize];
    file.read_exact(&mut bytes)?;
    checksum.add(&bytes);
    binary::decode(&bytes, lods, models).map_err(invalid)
}

/// Checks that the biome is one that `load` reads back.
fn check_biome(biome: &Biome) -> Result<()> {
    let bytes = binary::encode(biome);
    if bytes.len() > binary::MAX_BYTES {
        return Err(invalid("the biome of the map is too long to save"));
    }
    binary::decode(&bytes, false, true)
        .map(drop)
        .map_err(invalid)
}

/// The entities as the file keeps them: empty for none, and checked to be ones
/// that `load` reads back.
fn encode_entities(entities: &World) -> Result<Vec<u8>> {
    if entities.is_empty() {
        return Ok(Vec::new());
    }
    let bytes = entity_binary::encode(entities);
    entity_binary::decode(&bytes).map(drop).map_err(invalid)?;
    Ok(bytes)
}

/// The roads as the file keeps them: empty for none, and checked to be ones that `load`
/// reads back.
fn encode_roads(roads: &RoadNetwork) -> Result<Vec<u8>> {
    if roads.is_empty() {
        return Ok(Vec::new());
    }
    let bytes = road_binary::encode(roads);
    road_binary::decode(&bytes).map(drop).map_err(invalid)?;
    Ok(bytes)
}

/// Checks that the trees are numbers that the renderer can place.
fn check_trees(trees: &TreeLayer) -> Result<()> {
    let placed = trees.placed.iter().all(|tree| {
        tree.position.is_finite()
            && tree.position.abs().max_element() < 2.0 * MAX_SIDE_M
            && (MIN_HEIGHT_M * 0.5..=MAX_HEIGHT_M * 1.5).contains(&tree.height)
    });
    let erased = trees.erased.iter().all(|disc| {
        disc.center.is_finite()
            && disc.center.abs().max_element() < 2.0 * MAX_SIDE_M
            && disc.radius.is_finite()
            && disc.radius > 0.0
            && disc.radius < 2.0 * MAX_SIDE_M
    });
    if trees.placed.len() > MAX_PLACED || trees.erased.len() > MAX_ERASED || !placed || !erased {
        return Err(invalid("the trees of the map are not valid"));
    }
    Ok(())
}

/// Checks that a grid is one the editor can have, and returns its sample count.
pub(super) fn check_grid(cells: u32, step_m: f32, water_level: f32) -> Result<usize> {
    let most = grid_for(MAX_SIDE_M, MIN_STEP_M).0;
    let side = cells as f32 * step_m;
    // `grid_for` keeps the side and moves the spacing, by up to half on the
    // smallest maps.
    let valid = cells != 0
        && cells.is_multiple_of(CELL_BLOCK)
        && cells <= most
        && (MIN_STEP_M * 0.75..=MAX_STEP_M * 1.5).contains(&step_m)
        && (MIN_SIDE_M - 1.0..=MAX_SIDE_M + 1.0).contains(&side)
        && water_level.is_finite();
    if !valid {
        return Err(invalid(format!(
            "invalid map: {cells} cells, {step_m} m spacing, water level {water_level}"
        )));
    }
    Ok((cells as usize + 1).pow(2))
}

fn check_finite(values: &[f32]) -> Result<()> {
    // The relief of a large map has tens of millions of them.
    if values
        .par_chunks(1 << 16)
        .all(|run| run.iter().all(|value| value.is_finite()))
    {
        Ok(())
    } else {
        Err(invalid("the map contains a value that is not a number"))
    }
}

struct Checksum(u64);

impl Checksum {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    /// `bytes` has a whole number of 32-bit words.
    fn add(&mut self, bytes: &[u8]) {
        for &word in bytes.as_chunks::<4>().0 {
            let word = u64::from(u32::from_le_bytes(word));
            self.0 = (self.0 ^ word).wrapping_mul(0x100_0000_01b3);
        }
    }
}

fn invalid(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::biomes::biome::BiomeTree;
    use crate::ecs::id::ModelId;
    use std::fs;

    /// The biome that the binary format holds, given to the map if it has none.
    fn meadow(map: &mut TerrainMap) -> &mut Biome {
        if map.ground.biomes[0].is_none() {
            map.ground.wear_on_base(Biome::default());
        }
        map.ground.biomes[0].as_mut().unwrap()
    }

    fn temporary(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("rustgine-{}-{name}.rgterrain", std::process::id()))
    }

    /// Saves a map and its entities as text, reads them back and checks all of it.
    /// Saving what was read changes neither file, and keeps a comment.
    fn text_keeps(map: &TerrainMap, world: &World, name: &str) {
        let path = map_text::path_for(&temporary(name));
        let heights =
            path.with_file_name(format!("rustgine-{}-{name}.heights", std::process::id()));
        map_text::save(map, world, &path).unwrap();
        let (back, entities) = load(&path).unwrap();
        assert_eq!((back.cells, back.step_m), (map.cells, map.step_m));
        assert_eq!(back.water_level, map.water_level);
        assert_eq!((back.forest, back.rivers), (map.forest, map.rivers));
        assert!(back.vista == map.vista && back.atmosphere == map.atmosphere);
        assert!(back.ground == map.ground);
        assert_eq!(back.trees, map.trees);
        assert!(back.courses.network() == map.courses.network());
        assert!(back.roads.network() == map.roads.network());
        let close = |(a, b): (&f32, &f32)| (a - b).abs() <= 1.0 / 1024.0;
        assert!(back.natural().iter().zip(map.natural()).all(close));
        assert!(entities == *world && entities.ids() == world.ids());

        let text = fs::read_to_string(&path).unwrap();
        let bytes = fs::read(&heights).unwrap();
        fs::write(&path, format!("# Mine.\n{text}")).unwrap();
        map_text::save(&back, &entities, &path).unwrap();
        let again = fs::read_to_string(&path).unwrap();
        assert_eq!(again, format!("# Mine.\n{text}"));
        assert!(fs::read(&heights).unwrap() == bytes);
        let _ = (fs::remove_file(&path), fs::remove_file(&heights));
    }

    /// A biome that is not the default comes back from a saved file, with the
    /// trees placed by hand that precede it.
    #[test]
    fn a_biome_survives_a_save() {
        let mut map = TerrainMap::flat(1024.0, 16.0);
        map.trees.placed.push(PlacedTree {
            position: Vec2::new(10.0, 20.0),
            height: 15.0,
            species: 1,
        });
        map.trees.placed.push(PlacedTree {
            position: Vec2::new(-30.0, 5.0),
            height: 12.0,
            species: ANY_SPECIES,
        });
        meadow(&mut map).name = "Test".into();
        let biome = meadow(&mut map);
        biome.grass.density_percent = 250;
        // The binary format holds shares: densities that add up to 1 are their own.
        let rock = ModelId::from_bits(7).unwrap();
        for (name, density) in [("Rock", 0.8), ("Bush", 0.2)] {
            biome.trees.push(BiomeTree {
                density,
                ..BiomeTree::new(name, rock)
            });
        }
        let path = temporary("biome");
        map.water_level = 12.5;
        map.rivers = Some(RiverParams::default());
        text_keeps(&map, &World::default(), "biome");
        save_binary(&map, &World::default(), &path).unwrap();
        let back = load(&path).unwrap().0;
        let _ = fs::remove_file(&path);
        assert!(back.ground == map.ground);
        assert_eq!(back.trees, map.trees);
    }

    /// The atmosphere comes back from a saved file, after the trees and the
    /// biome, and a map without one has the default.
    #[test]
    fn an_atmosphere_survives_a_save() {
        let mut map = TerrainMap::flat(1024.0, 16.0);
        map.trees.placed.push(PlacedTree {
            position: Vec2::new(10.0, 20.0),
            height: 15.0,
            species: ANY_SPECIES,
        });
        meadow(&mut map).name = "Test".into();
        map.atmosphere.look.sun_elevation = 12.5;
        map.atmosphere.look.haze = 2.5;
        map.atmosphere.god_rays_enabled = false;
        text_keeps(&map, &World::default(), "atmosphere");
        let path = temporary("atmosphere");
        save_binary(&map, &World::default(), &path).unwrap();
        let back = load(&path).unwrap().0;
        assert!(back.atmosphere == map.atmosphere);
        assert!(back.ground == map.ground);
        assert_eq!(back.trees, map.trees);
        map.atmosphere = Atmosphere::default();
        save_binary(&map, &World::default(), &path).unwrap();
        let plain = load(&path).unwrap().0;
        let _ = fs::remove_file(&path);
        assert!(plain.atmosphere == Atmosphere::default());
    }

    /// A map with no biome writes none, and reads back with none.
    #[test]
    fn a_map_without_a_biome_has_no_tree() {
        let map = TerrainMap::flat(1024.0, 16.0);
        let path = temporary("empty_biome");
        save_binary(&map, &World::default(), &path).unwrap();
        let back = load(&path).unwrap().0;
        let _ = fs::remove_file(&path);
        assert!(back.ground == map.ground);
        assert!(!back.ground.has_trees());
    }

    /// A file written before biomes, with the flag of the tree, still reads. Its tree and
    /// those of it placed by hand are left out.
    #[test]
    fn a_map_with_the_old_tree_reads_without_it() {
        let mut bytes = Vec::new();
        bytes.extend(MAGIC);
        let flags = SPECIES | TREES | KINDS;
        for word in [VERSION, 64, 16.0f32.to_bits(), 0.0f32.to_bits(), flags] {
            bytes.extend(word.to_le_bytes());
        }
        bytes.extend([0; SPECIES_BYTES]);
        bytes.extend(vec![0; 65 * 65 * 4]);
        // Two trees: one of that tree, one that the biome picks.
        for word in [2u32, 0] {
            bytes.extend(word.to_le_bytes());
        }
        for value in [1.0f32, 2.0, 15.0, 3.0, 4.0, 15.0] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([0, ANY_SPECIES, 0, 0]);
        let mut checksum = Checksum::new();
        checksum.add(&bytes);
        bytes.extend(checksum.0.to_le_bytes());
        let path = temporary("old_tree");
        fs::write(&path, bytes).unwrap();
        let map = load(&path);
        let _ = fs::remove_file(&path);
        let map = map.unwrap().0;
        assert!(!map.ground.has_trees());
        assert_eq!(map.trees.placed.len(), 1);
        assert_eq!(map.trees.placed[0].species, ANY_SPECIES);
    }

    /// A file written before the sea was the default has no vista and reads as
    /// mountains, and a map keeps the vista that it has, the sea included.
    #[test]
    fn an_old_file_keeps_its_mountains_and_a_new_one_its_sea() {
        let mut map = TerrainMap::flat(1024.0, 16.0);
        assert_eq!(map.vista.kind, VistaKind::Water);
        let path = temporary("vista");
        save_binary(&map, &World::default(), &path).unwrap();
        assert_eq!(load(&path).unwrap().0.vista, map.vista);
        map.vista = VistaParams::mountains();
        text_keeps(&map, &World::default(), "vista");
        save_binary(&map, &World::default(), &path).unwrap();
        assert_eq!(load(&path).unwrap().0.vista, map.vista);
        // The same file without the flag and the 36 bytes of the vista.
        let mut bytes = fs::read(&path).unwrap();
        bytes.drain(HEADER_BYTES..HEADER_BYTES + VISTA_BYTES);
        let flags = u32::from_le_bytes(bytes[24..28].try_into().unwrap()) & !VISTA;
        bytes[24..28].copy_from_slice(&flags.to_le_bytes());
        let length = bytes.len() - CHECKSUM_BYTES;
        let mut checksum = Checksum::new();
        checksum.add(&bytes[..length]);
        bytes.truncate(length);
        bytes.extend(checksum.0.to_le_bytes());
        fs::write(&path, bytes).unwrap();
        let old = load(&path);
        let _ = fs::remove_file(&path);
        assert_eq!(old.unwrap().0.vista, VistaParams::mountains());
    }

    /// The entities come back from a saved file, after the atmosphere, with the
    /// trees and the biome that precede them, and a map without any has none.
    #[test]
    fn entities_survive_a_save() {
        use crate::ecs::{
            component::{Camera, Effect, ForceField, Light, LightKind, Logic, Model, Value},
            id::{EffectId, ModelId},
            transform::Transform,
        };
        use crate::vfx::{FieldKind, Tuning};
        use glam::Vec3;
        let mut map = TerrainMap::flat(1024.0, 16.0);
        map.trees.placed.push(PlacedTree {
            position: Vec2::new(10.0, 20.0),
            height: 15.0,
            species: ANY_SPECIES,
        });
        meadow(&mut map).name = "Test".into();
        map.atmosphere.look.sun_elevation = 12.5;
        let mut world = World::default();
        // Made in the order of the file, since a world also compares its slots.
        let folder = world.spawn_folder(None).unwrap();
        let rig = world
            .spawn("Rig", Transform::at(Vec3::new(1.0, 2.0, 3.0)), Some(folder))
            .unwrap();
        let eye = world
            .spawn(
                "Eye \u{e9}",
                Transform::at(Vec3::new(0.0, 1.5, 0.0)),
                Some(rig),
            )
            .unwrap();
        world.insert(
            eye,
            Camera {
                fov_deg: 75.0,
                play_from_here: true,
                ..Camera::default()
            },
        );
        let lamp = world.spawn("Lamp", Transform::IDENTITY, None).unwrap();
        world.insert(
            lamp,
            Light {
                kind: LightKind::Spot,
                spot_angle_deg: 30.0,
                ..Light::default()
            },
        );
        world.insert(
            lamp,
            Model {
                model: Some(ModelId::random()),
                cast_shadows: false,
            },
        );
        world.insert(rig, Model::default());
        world.insert(
            rig,
            Logic {
                name: "Jeep".into(),
                params: vec![
                    ("Driven".into(), Value::Flag(false)),
                    ("Tire grip".into(), Value::Number(1.5)),
                    ("Turn speed".into(), Value::Vector([1.0, -2.0, 3.0])),
                    ("Dust".into(), Value::Effect(Some(EffectId::random()))),
                ],
            },
        );
        text_keeps(&map, &world, "entities");
        let path = temporary("entities");
        save_binary(&map, &world, &path).unwrap();
        let (back, entities) = load(&path).unwrap();
        assert!(entities == world);
        assert_eq!(entities.ids(), world.ids());
        assert!(back.ground == map.ground);
        assert_eq!(back.trees, map.trees);
        assert!(back.atmosphere == map.atmosphere);
        save_binary(&map, &World::default(), &path).unwrap();
        let (_, none) = load(&path).unwrap();
        let _ = fs::remove_file(&path);
        assert!(none.is_empty());
        // The binary format predates effects: only the text keeps them.
        world.insert(
            lamp,
            ForceField {
                kind: FieldKind::Vortex,
                radius_m: 12.0,
                strength: -3.0,
            },
        );
        world.insert(
            rig,
            Effect {
                effect: Some(EffectId::random()),
                play_on_start: false,
                seed: 7,
                tuning: Tuning {
                    color: [1.0, 0.5, 0.25],
                    rate: 2.5,
                    ..Tuning::default()
                },
            },
        );
        text_keeps(&map, &world, "effects");
    }

    /// The rivers come back with their points, over the same ground.
    #[test]
    fn rivers_survive_a_save() {
        use crate::rivers::network::{Height, RiverNetwork, Style};
        use crate::splines::network::Place;
        let mut map = TerrainMap::from_fn(1024.0, 16.0, 0.0, |p| 90.0 + 0.05 * p.x);
        meadow(&mut map).name = "Test".into();
        let mut rivers = RiverNetwork::default();
        let ground = |x, z| Place::Ground(Vec2::new(x, z));
        let main = [ground(-300.0, 0.0), ground(10.0, 40.0), ground(250.0, 0.0)];
        let style = Style {
            width_m: 24.0,
            depth_m: 3.5,
            shore_m: 5.0,
            ..Style::default()
        };
        let main = rivers.add("Grande rivi\u{e8}re", style, &main);
        let middle = rivers.path(main).unwrap().points[1];
        let point = rivers.point_mut(middle).unwrap();
        (point.height, point.width, point.depth) = (Height::Fixed(88.0), 1.5, 0.5);
        rivers.add(
            "Side",
            Style::default(),
            &[ground(0.0, 300.0), Place::Point(middle)],
        );
        map.set_rivers(rivers);
        text_keeps(&map, &World::default(), "rivers");
    }

    /// The roads come back with the biome, the atmosphere and the entities around them, over
    /// the same ground, and the relief under them is the one from before.
    #[test]
    fn roads_survive_a_save() {
        use crate::ecs::transform::Transform;
        use crate::roads::network::{Height, Place, Style, Surface};
        let mut map = TerrainMap::from_fn(1024.0, 16.0, 0.0, |p| 90.0 + 0.05 * p.x);
        meadow(&mut map).name = "Test".into();
        map.atmosphere.look.sun_elevation = 12.5;
        let natural = map.heights.clone();
        let mut roads = RoadNetwork::default();
        let ground = |x, z| Place::Ground(Vec2::new(x, z));
        let main = [ground(-300.0, 0.0), ground(10.0, 40.0), ground(250.0, 0.0)];
        let main = roads.add("Grand \u{e9}", Style::default(), &main);
        let middle = roads.path(main).unwrap().points[1];
        roads.point_mut(middle).unwrap().height = Height::Fixed(120.0);
        let style = Style {
            width_m: 4.5,
            surface: Surface::Dirt,
            ..Style::default()
        };
        roads.add("Side", style, &[Place::Point(middle), ground(0.0, 300.0)]);
        map.set_roads(roads);
        let mut world = World::default();
        world.spawn("Here", Transform::IDENTITY, None).unwrap();
        text_keeps(&map, &world, "roads");
        let path = temporary("roads");
        save_binary(&map, &world, &path).unwrap();
        let (back, entities) = load(&path).unwrap();
        let _ = fs::remove_file(&path);
        assert!(back.roads.network() == map.roads.network());
        assert!(back.heights == map.heights);
        assert!(back.natural() == &natural[..]);
        assert!(back.ground == map.ground);
        assert!(back.atmosphere == map.atmosphere);
        assert!(entities == world);
    }
}
