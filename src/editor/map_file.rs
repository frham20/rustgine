//! The versioned binary `.rgterrain` format. Version 1, all values little-endian:
//!
//! - magic `RGTERRAN`, then `u32` version, `u32` cells, `f32` spacing, `f32`
//!   water level and `u32` optional layers (bit 0 flow, bit 1 sediment);
//! - with bit 2, the river size and stream source in km² as two `f32`, which
//!   go with flow. Files without it use the default settings;
//! - `(cells + 1)²` heights as `f32`, then each optional layer of the same size;
//! - with bit 3, the trees placed by hand: a `u32` count of trees, a `u32` count
//!   of erased discs, then each tree as world X, world Z and height and each disc
//!   as world X, world Z and radius, all `f32`. Files without it have none;
//! - bit 4 says that the map has no automatic forest;
//! - with bit 5, the vista, after the river settings: its kind and seed as two
//!   `u32`, then its height, scale, roughness, blend, foot, depth and shore width
//!   as seven `f32`. Files without it have the default vista;
//! - with bit 6, the tree of the forest, after the vista: the parameters of a
//!   conifer in the order of `ConiferParams::visit`, each a 4-byte word (`f32`,
//!   or `u32` for a count). Files without it have the Pine. Adding a parameter
//!   changes the length of this section: bump the version then;
//! - a `u64` checksum (FNV-1a over the 32-bit words) of everything before it.

use crate::terrain::{
    generator::hydrology::RiverParams,
    map::{grid_for, TerrainMap, CELL_BLOCK, MAX_SIDE_M, MAX_STEP_M, MIN_SIDE_M, MIN_STEP_M},
    trees::{
        ErasedDisc, PlacedTree, TreeLayer, MAX_ERASED, MAX_HEIGHT_M, MAX_PLACED, MIN_HEIGHT_M,
    },
    vista::{VistaKind, VistaParams},
};
use crate::trees::params::{ConiferParams, Field};
use glam::Vec2;
use std::{
    fs::{self, File},
    io::{Error, ErrorKind, Read, Result, Write},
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
/// The parameters of `ConiferParams`, a word each. A test keeps it true.
const SPECIES_FIELDS: usize = 20;
const SPECIES_BYTES: usize = 4 * SPECIES_FIELDS;
const TREES_HEADER_BYTES: usize = 8;
const TREE_BYTES: usize = 12;
const CHUNK_BYTES: usize = 1 << 16;

/// Writes `map` next to `path` first and then renames it over `path`, so a failed
/// save leaves the previous file as it was.
pub fn save(map: &TerrainMap, path: &Path) -> Result<()> {
    // Never write a file that `load` would refuse.
    let samples = check_grid(map.cells, map.step_m, map.water_level)?;
    for layer in layers(map) {
        if layer.len() != samples {
            return Err(invalid("a map layer has the wrong number of samples"));
        }
        check_finite(layer)?;
    }
    check_trees(&map.trees)?;
    let mut name = path
        .file_name()
        .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "the path names no file"))?
        .to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let temporary = path.with_file_name(name);
    let result = write(map, &temporary).and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// The arrays of a map, in file order.
fn layers(map: &TerrainMap) -> impl Iterator<Item = &Vec<f32>> {
    [Some(&map.heights), map.flow.as_ref(), map.sediment.as_ref()]
        .into_iter()
        .flatten()
}

fn write(map: &TerrainMap, path: &Path) -> Result<()> {
    let flags = if map.flow.is_some() { FLOW | RIVERS } else { 0 }
        | if map.sediment.is_some() { SEDIMENT } else { 0 }
        | if map.trees.is_empty() { 0 } else { TREES }
        | if map.forest { 0 } else { NO_FOREST }
        | if map.vista == VistaParams::default() {
            0
        } else {
            VISTA
        }
        | if map.species == ConiferParams::default() {
            0
        } else {
            SPECIES
        };
    let mut header = Vec::with_capacity(HEADER_BYTES);
    header.extend(MAGIC);
    header.extend(VERSION.to_le_bytes());
    header.extend(map.cells.to_le_bytes());
    header.extend(map.step_m.to_le_bytes());
    header.extend(map.water_level.to_le_bytes());
    header.extend(flags.to_le_bytes());
    if flags & RIVERS != 0 {
        header.extend(map.rivers.size.to_le_bytes());
        header.extend(map.rivers.source_km2.to_le_bytes());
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
    if flags & SPECIES != 0 {
        let mut species = map.species;
        species.visit(&mut |_, field| match field {
            Field::Number(value, ..) => header.extend(value.to_le_bytes()),
            Field::Count(value, ..) => header.extend(value.to_le_bytes()),
        });
    }

    let mut file = File::create(path)?;
    let mut checksum = Checksum::new();
    checksum.add(&header);
    file.write_all(&header)?;
    let mut chunk = Vec::with_capacity(CHUNK_BYTES);
    for layer in layers(map) {
        for values in layer.chunks(CHUNK_BYTES / 4) {
            chunk.clear();
            chunk.extend(values.iter().flat_map(|value| value.to_le_bytes()));
            checksum.add(&chunk);
            file.write_all(&chunk)?;
        }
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
    file.write_all(&checksum.0.to_le_bytes())?;
    // The data has to be on disk before the rename replaces the previous file.
    file.sync_all()
}

/// Reads a map. The header and the file length are checked before anything large
/// is allocated.
pub fn load(path: &Path) -> Result<TerrainMap> {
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
    if flags & !(FLOW | SEDIMENT | RIVERS | TREES | NO_FOREST | VISTA | SPECIES) != 0 {
        return Err(invalid("the file has unknown layers"));
    }
    let arrays = 1 + u64::from((flags & (FLOW | SEDIMENT)).count_ones());
    let settings = if flags & RIVERS != 0 { RIVERS_BYTES } else { 0 }
        + if flags & VISTA != 0 { VISTA_BYTES } else { 0 }
        + if flags & SPECIES != 0 {
            SPECIES_BYTES
        } else {
            0
        };
    let expected = (HEADER_BYTES + settings + CHECKSUM_BYTES) as u64 + arrays * samples as u64 * 4;
    // The trees follow the arrays; their counts say how long the file has to be.
    let with_trees = flags & TREES != 0;
    let shortest = expected
        + if with_trees {
            TREES_HEADER_BYTES as u64
        } else {
            0
        };
    if length < shortest || (!with_trees && length != expected) {
        return Err(invalid(format!(
            "the file is truncated or damaged: {length} bytes instead of {expected}"
        )));
    }

    let mut checksum = Checksum::new();
    checksum.add(&header);
    let mut rivers = RiverParams::default();
    if flags & RIVERS != 0 {
        let mut bytes = [0; RIVERS_BYTES];
        file.read_exact(&mut bytes)?;
        checksum.add(&bytes);
        let [a, b, c, d, e, f, g, h] = bytes;
        rivers.size = f32::from_le_bytes([a, b, c, d]);
        rivers.source_km2 = f32::from_le_bytes([e, f, g, h]);
        check_finite(&[rivers.size, rivers.source_km2])?;
    }
    let mut vista = VistaParams::default();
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
    let mut species = ConiferParams::default();
    if flags & SPECIES != 0 {
        let mut bytes = [0; SPECIES_BYTES];
        file.read_exact(&mut bytes)?;
        checksum.add(&bytes);
        let mut words = bytes.as_chunks::<4>().0.iter().copied();
        let mut finite = true;
        species.visit(&mut |_, field| {
            let word = words.next().unwrap_or_default();
            match field {
                Field::Number(value, ..) => {
                    *value = f32::from_le_bytes(word);
                    finite &= value.is_finite();
                }
                Field::Count(value, ..) => *value = u32::from_le_bytes(word),
            }
        });
        if !finite {
            return Err(invalid("the tree of the file is not valid"));
        }
        species = species.clamped();
    }
    let mut layer = || read_layer(&mut file, &mut checksum, samples);
    let heights = layer()?;
    let flow = (flags & FLOW != 0).then(&mut layer).transpose()?;
    let sediment = (flags & SEDIMENT != 0).then(&mut layer).transpose()?;
    let trees = if with_trees {
        read_trees(&mut file, &mut checksum, length - expected)?
    } else {
        TreeLayer::default()
    };
    let mut stored = [0; CHECKSUM_BYTES];
    file.read_exact(&mut stored)?;
    if u64::from_le_bytes(stored) != checksum.0 {
        return Err(invalid("the file is damaged: its checksum does not match"));
    }
    let map = TerrainMap {
        cells,
        step_m,
        heights,
        water_level,
        forest: flags & NO_FOREST == 0,
        flow,
        rivers,
        sediment,
        trees,
        vista,
        species,
    };
    for values in layers(&map) {
        check_finite(values)?;
    }
    Ok(map)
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

/// Reads the trees section, which is `section` bytes long. Its counts are checked
/// against that length before anything is allocated.
fn read_trees(file: &mut File, checksum: &mut Checksum, section: u64) -> Result<TreeLayer> {
    let mut counts = [0; TREES_HEADER_BYTES];
    file.read_exact(&mut counts)?;
    checksum.add(&counts);
    let [a, b, c, d, e, f, g, h] = counts;
    let placed = u32::from_le_bytes([a, b, c, d]) as usize;
    let erased = u32::from_le_bytes([e, f, g, h]) as usize;
    let length = (TREES_HEADER_BYTES + TREE_BYTES * (placed + erased)) as u64;
    if placed > MAX_PLACED || erased > MAX_ERASED || length != section {
        return Err(invalid("the trees of the file are damaged"));
    }
    let mut bytes = vec![0; TREE_BYTES * (placed + erased)];
    file.read_exact(&mut bytes)?;
    checksum.add(&bytes);
    let mut values = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&word| f32::from_le_bytes(word));
    let mut next = || values.next().unwrap_or_default();
    let layer = TreeLayer {
        placed: (0..placed)
            .map(|_| PlacedTree {
                position: Vec2::new(next(), next()),
                height: next(),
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
    Ok(layer)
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
fn check_grid(cells: u32, step_m: f32, water_level: f32) -> Result<usize> {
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
    if values.iter().all(|value| value.is_finite()) {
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

    /// The section of the tree has a fixed length in the file.
    #[test]
    fn species_fields_match_the_file() {
        let mut count = 0;
        ConiferParams::default().visit(&mut |_, _| count += 1);
        assert_eq!(count, SPECIES_FIELDS);
    }
}
