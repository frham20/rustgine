//! The versioned binary `.rgterrain` format. Version 1, all values little-endian:
//!
//! - magic `RGTERRAN`, then `u32` version, `u32` cells, `f32` spacing, `f32`
//!   water level and `u32` optional layers (bit 0 flow, bit 1 sediment);
//! - with bit 2, the river size and stream source in km² as two `f32`, which
//!   go with flow. Files without it use the default settings;
//! - `(cells + 1)²` heights as `f32`, then each optional layer of the same size;
//! - a `u64` checksum (FNV-1a over the 32-bit words) of everything before it.

use super::{
    generator::hydrology::RiverParams,
    map::{grid_for, TerrainMap, CELL_BLOCK, MAX_SIDE_M, MAX_STEP_M, MIN_SIDE_M, MIN_STEP_M},
};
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
        | if map.sediment.is_some() { SEDIMENT } else { 0 };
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
    if flags & !(FLOW | SEDIMENT | RIVERS) != 0 {
        return Err(invalid("the file has unknown layers"));
    }
    let arrays = 1 + u64::from((flags & (FLOW | SEDIMENT)).count_ones());
    let settings = if flags & RIVERS != 0 { RIVERS_BYTES } else { 0 };
    let expected = (HEADER_BYTES + settings + CHECKSUM_BYTES) as u64 + arrays * samples as u64 * 4;
    if length != expected {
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
    let mut layer = || read_layer(&mut file, &mut checksum, samples);
    let heights = layer()?;
    let flow = (flags & FLOW != 0).then(&mut layer).transpose()?;
    let sediment = (flags & SEDIMENT != 0).then(&mut layer).transpose()?;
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
        flow,
        rivers,
        sediment,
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
