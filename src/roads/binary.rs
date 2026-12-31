//! The roads as the words of a `.rgterrain` file, all little-endian and a whole number of
//! 4-byte words:
//!
//! - a `u32` count of points and a `u32` count of roads;
//! - each point: its number as `u32`, world X and Z as `f32`, a `u32` that is 0 for a point
//!   on the ground and 1 for one at a height of its own, and that height as `f32` (0 on the
//!   ground);
//! - each road: its number as `u32`, the length of its name in bytes as `u32` then the UTF-8
//!   name padded with zeros to whole words, its width, its shoulder and its slope as `f32`,
//!   its surface as `u32` (0 asphalt, 1 gravel, 2 dirt), then a `u32` count of points and
//!   their numbers;
//! - the length in bytes of the whole section, itself included, as a `u32`, which says where
//!   the section begins, like that of the entities.

use super::network::{
    Height, Path, PathId, Point, PointId, RoadNetwork, Style, Surface, HEIGHT_M, MAX_NAME_BYTES,
    MAX_POINTS, MAX_ROADS,
};
use crate::terrain::map::MAX_SIDE_M;
use glam::Vec2;

const POINT_BYTES: usize = 20;
const ROAD_BYTES: usize = 28;
/// The two counts and the length.
pub const MIN_BYTES: usize = 12;
/// The most points that the roads go through together: a point can be on several.
const MAX_USES: usize = 4 * MAX_POINTS;
pub const MAX_BYTES: usize =
    MIN_BYTES + MAX_POINTS * POINT_BYTES + MAX_ROADS * (ROAD_BYTES + MAX_NAME_BYTES) + 4 * MAX_USES;

pub fn encode(network: &RoadNetwork) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut word = |word: [u8; 4]| bytes.extend(word);
    word((network.points().len() as u32).to_le_bytes());
    word((network.paths().len() as u32).to_le_bytes());
    for (id, point) in network.points() {
        let (fixed, y) = match point.height {
            Height::Auto => (0u32, 0.0f32),
            Height::Fixed(y) => (1, y),
        };
        word(id.0.to_le_bytes());
        word(point.position.x.to_le_bytes());
        word(point.position.y.to_le_bytes());
        word(fixed.to_le_bytes());
        word(y.to_le_bytes());
    }
    for road in network.paths() {
        bytes.extend(road.id.0.to_le_bytes());
        bytes.extend((road.name.len() as u32).to_le_bytes());
        bytes.extend(road.name.as_bytes());
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        let style = &road.style;
        for value in [style.width_m, style.shoulder_m, style.slope] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend((style.surface as u32).to_le_bytes());
        bytes.extend((road.points.len() as u32).to_le_bytes());
        bytes.extend(road.points.iter().flat_map(|id| id.0.to_le_bytes()));
    }
    let length = (bytes.len() + 4) as u32;
    bytes.extend(length.to_le_bytes());
    bytes
}

struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let (taken, rest) = (self.bytes.split_at_checked(count)).ok_or("they are cut short")?;
        self.bytes = rest;
        Ok(taken)
    }

    fn word(&mut self) -> Result<u32, String> {
        let word = self.take(4)?;
        Ok(u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
    }

    fn float(&mut self, (min, max): (f32, f32)) -> Result<f32, String> {
        let value = f32::from_bits(self.word()?);
        // Not a number is in no range.
        (min..=max)
            .contains(&value)
            .then_some(value)
            .ok_or_else(|| "a number is out of range".into())
    }

    fn count(&mut self, most: usize) -> Result<usize, String> {
        let count = self.word()? as usize;
        (count <= most)
            .then_some(count)
            .ok_or_else(|| "there are too many".into())
    }
}

/// Reads the words that `encode` made. Numbers out of their range, points that are not
/// there and roads that the editor could not make are refused.
pub fn decode(bytes: &[u8]) -> Result<RoadNetwork, String> {
    read(bytes).map_err(|what| format!("the roads of the file are not valid: {what}"))
}

fn read(bytes: &[u8]) -> Result<RoadNetwork, String> {
    let mut reader = Reader { bytes };
    let (points, roads) = (reader.count(MAX_POINTS)?, reader.count(MAX_ROADS)?);
    let far = (-2.0 * MAX_SIDE_M, 2.0 * MAX_SIDE_M);
    let points = (0..points)
        .map(|_| {
            let id = PointId(reader.word()?);
            let position = Vec2::new(reader.float(far)?, reader.float(far)?);
            let fixed = reader.word()?;
            let y = reader.float(HEIGHT_M)?;
            let height = match fixed {
                0 => Height::Auto,
                1 => Height::Fixed(y),
                _ => return Err("a point has no known height".into()),
            };
            Ok((id, Point::new(position, height)))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut uses = 0;
    let roads = (0..roads)
        .map(|_| {
            let id = PathId(reader.word()?);
            let length = reader.count(MAX_NAME_BYTES)?;
            let name = &reader.take(length.next_multiple_of(4))?[..length];
            let name = std::str::from_utf8(name).map_err(|_| "a name is not text")?;
            let style = Style {
                width_m: reader.float((0.0, f32::MAX))?,
                shoulder_m: reader.float((0.0, f32::MAX))?,
                slope: reader.float((0.0, f32::MAX))?,
                surface: Surface::ALL
                    .get(reader.word()? as usize)
                    .ok_or("a road has no known surface")?
                    .0,
            };
            let count = reader.count(MAX_USES - uses)?;
            uses += count;
            let points = (0..count)
                .map(|_| reader.word().map(PointId))
                .collect::<Result<_, _>>()?;
            Ok(Path {
                id,
                name: name.to_owned(),
                style: style.clamped(),
                points,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let length = reader.word()?;
    if length as usize != bytes.len() || !reader.bytes.is_empty() {
        return Err("the section has the wrong length".into());
    }
    RoadNetwork::from_parts(points, roads)
}
