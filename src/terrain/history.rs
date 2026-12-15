//! Undo and redo. Chantier C fills in the bodies, keeping the old and new values
//! of the tiles that an edit touched.
// Nothing calls these yet.
#![allow(dead_code)]

use super::map::{DirtyRect, TerrainMap};

#[derive(Default)]
pub struct History {}

impl History {
    /// Saves the samples of `rect` before they change. Call it before every write
    /// of the current edit.
    pub fn touch(&mut self, _map: &TerrainMap, _rect: DirtyRect) {}

    /// Ends the current edit, which becomes one undo step.
    pub fn commit(&mut self, _map: &TerrainMap) {}

    /// Replaces the whole map as one undo step, for a generated or preset map.
    pub fn replace(&mut self, map: &mut TerrainMap, new: TerrainMap) -> DirtyRect {
        *map = new;
        DirtyRect::all(map)
    }

    /// Reverts the last step and returns the samples to refresh.
    pub fn undo(&mut self, _map: &mut TerrainMap) -> DirtyRect {
        DirtyRect::EMPTY
    }

    pub fn redo(&mut self, _map: &mut TerrainMap) -> DirtyRect {
        DirtyRect::EMPTY
    }
}
