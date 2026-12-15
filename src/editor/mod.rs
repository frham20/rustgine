//! The terrain editor, which is the default mode.

mod app;
mod file_menu;
mod generator_panel;
mod ui;

pub use app::run;

use crate::terrain::{brush::Brush, generator::GeneratorParams, history::History, map::TerrainMap};
use std::path::PathBuf;

/// Everything the editor owns. Panels and menus read and change it.
// The tools and panels that use the other fields are not written yet.
#[allow(dead_code)]
pub struct EditorState {
    pub map: TerrainMap,
    pub history: History,
    /// The active tool and its settings.
    pub brush: Brush,
    /// The settings of the generation panel.
    pub generator: GeneratorParams,
    /// The file that the map was loaded from or saved to.
    pub path: Option<PathBuf>,
}

impl EditorState {
    pub fn new() -> Self {
        Self {
            map: TerrainMap::alpine_lake(),
            history: History::default(),
            brush: Brush::default(),
            generator: GeneratorParams::default(),
            path: None,
        }
    }
}
