//! The versioned binary `.rgterrain` format. Chantier G fills in the bodies.
// Nothing calls these yet.
#![allow(dead_code)]

use super::map::TerrainMap;
use std::{
    io::{Error, ErrorKind, Result},
    path::Path,
};

pub const EXTENSION: &str = "rgterrain";

pub fn save(_map: &TerrainMap, _path: &Path) -> Result<()> {
    Err(Error::new(
        ErrorKind::Unsupported,
        "saving is not implemented yet",
    ))
}

pub fn load(_path: &Path) -> Result<TerrainMap> {
    Err(Error::new(
        ErrorKind::Unsupported,
        "loading is not implemented yet",
    ))
}
