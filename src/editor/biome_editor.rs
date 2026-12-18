//! The state of the biome editor: the biome being edited, the library of saved
//! biomes, and the test patch that the preview shows it on.

use super::biome_library::BiomeLibrary;
use crate::{
    biomes::{biome::Biome, preview},
    camera::{Camera, Lens},
    terrain::{floor::Floor, map::TerrainMap, trees::TreeLayer},
};
use glam::Vec3;

pub struct BiomeEditor {
    /// What the panels edit. The preview follows it.
    pub edited: Biome,
    /// The tree of `edited` whose numbers the panel shows.
    pub selected: usize,
    pub library: BiomeLibrary,
    /// The camera of the preview, apart from the one that looks over the map.
    pub camera: Camera,
    /// The patch that the renderer shows while the Biomes workspace is open.
    patch: Option<TerrainMap>,
    /// Whether the workspace has been opened, which starts from the biome of
    /// the map.
    started: bool,
}

impl BiomeEditor {
    pub fn new() -> Self {
        Self {
            edited: Biome::default(),
            selected: 0,
            library: BiomeLibrary::open(),
            camera: Self::start_camera(),
            patch: None,
            started: false,
        }
    }

    /// Standing just inside the edge of the forest, looking into it.
    fn start_camera() -> Camera {
        Camera {
            eye: Vec3::new(
                0.0,
                preview::middle_m() + 8.0,
                preview::FOREST_RADIUS_M - 90.0,
            ),
            yaw: 0.0,
            pitch: 0.06,
            speed_kmh: 25.0,
            lens: Lens::EDITOR,
        }
    }

    pub fn reset_camera(&mut self) {
        self.camera = Self::start_camera();
    }

    /// The patch to show the biome on, made when the workspace opens.
    /// The first time, the biome being edited is the one of `map`.
    pub fn enter(&mut self, map: &TerrainMap) -> &TerrainMap {
        if !std::mem::replace(&mut self.started, true) {
            self.edited = map.biome.clone();
        }
        self.patch.insert(preview::patch(&self.edited))
    }

    /// The preview is no longer on screen.
    pub fn leave(&mut self) {
        self.patch = None;
    }

    /// The trees of the patch as the biome has them now, when the biome changed
    /// where they stand.
    pub fn forest_change(&mut self) -> Option<&TreeLayer> {
        let patch = self.patch.as_mut()?;
        if patch.biome.sows_like(&self.edited) {
            return None;
        }
        patch.biome.clone_from(&self.edited);
        patch.trees = preview::forest(&self.edited);
        Some(&patch.trees)
    }

    /// Keeps the camera above the ground of the patch.
    pub fn keep_camera_above_ground(&mut self) {
        if let Some(patch) = &self.patch {
            self.camera.keep_above(&Floor::new(patch));
        }
    }

    /// Keeps `selected` on a tree of the biome.
    pub fn clamp_selection(&mut self) {
        self.selected = self.selected.min(self.edited.trees.len().saturating_sub(1));
    }
}
