//! The terrain editor, which is the default mode.

mod app;
mod file_menu;
mod generator_panel;
mod sculpt;
mod ui;

pub use app::run;

use crate::terrain::{
    brush::Brush,
    generator::GeneratorParams,
    history::History,
    map::{DirtyRect, TerrainMap},
};
use glam::{Mat4, Vec3};
use std::path::PathBuf;

/// What the renderer has to refresh after the current frame.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum MapChange {
    #[default]
    None,
    /// Samples of the map on screen were edited.
    Region(DirtyRect),
    /// Another map, or too much of it changed to refresh by area.
    Replaced,
}

/// The 3D view as it was last drawn. The view panel writes it every frame and
/// the tools read it.
// Written by the view panel, which does not exist yet.
#[allow(dead_code)]
#[derive(Clone, Copy)]
pub struct ViewState {
    /// World to clip space of the camera that drew the view.
    pub view_projection: Mat4,
    /// The image, in interface coordinates.
    pub position: [f32; 2],
    pub size: [f32; 2],
    /// Origin and direction of the world ray under the mouse, while the mouse is
    /// over the view and the camera is not flying.
    pub ray: Option<(Vec3, Vec3)>,
    /// The left button went down over the view and is still held.
    pub pressed: bool,
}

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
    /// `None` until the view panel exists or while it is hidden.
    pub view: Option<ViewState>,
    /// Taken by the frame loop after each frame.
    pub change: MapChange,
    /// The state of the File menu.
    files: file_menu::FileMenu,
}

// The tools that call the mark methods are not written yet.
#[allow(dead_code)]
impl EditorState {
    pub fn new() -> Self {
        Self {
            map: TerrainMap::alpine_lake(),
            history: History::default(),
            brush: Brush::default(),
            generator: GeneratorParams::default(),
            path: None,
            view: None,
            change: MapChange::None,
            files: Default::default(),
        }
    }

    /// Asks for `rect` to be refreshed on screen.
    pub fn mark_region(&mut self, rect: DirtyRect) {
        self.change = match self.change {
            _ if rect.is_empty() => self.change,
            MapChange::None => MapChange::Region(rect),
            MapChange::Region(other) => MapChange::Region(other.union(rect)),
            MapChange::Replaced => MapChange::Replaced,
        };
    }

    /// Asks for the whole map to be shown again, for example after New or Open.
    pub fn mark_replaced(&mut self) {
        self.change = MapChange::Replaced;
    }
}
