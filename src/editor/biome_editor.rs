//! The state of the biome editor: the biome being edited, the library of saved
//! biomes, and the test patch that the preview shows it on.

use super::asset_folder::AssetFolder;
use crate::{
    biomes::{biome::Biome, preview},
    camera::{Camera, Lens},
    terrain::{floor::Floor, ground::Ground, map::TerrainMap, trees::TreeLayer},
};
use glam::Vec3;
use std::path::PathBuf;

pub struct BiomeEditor {
    /// What the panels edit. The preview follows it.
    pub edited: Biome,
    /// The tree of `edited` whose numbers the panel shows.
    pub selected: usize,
    /// The one of the undergrowth.
    pub selected_bush: usize,
    pub library: AssetFolder<Biome>,
    /// The camera of the preview, apart from the one that looks over the map.
    pub camera: Camera,
    /// What the camera turns around.
    pivot: Vec3,
    /// The patch that the renderer shows while the library shows a biome.
    patch: Option<TerrainMap>,
}

impl BiomeEditor {
    /// `content` is the content folder, where its library is.
    pub fn new(content: Option<PathBuf>) -> Self {
        Self {
            edited: Biome::default(),
            selected: 0,
            selected_bush: 0,
            library: AssetFolder::new(content),
            camera: Self::start_camera(),
            pivot: Self::start_pivot(),
            patch: None,
        }
    }

    /// Standing just inside the edge of the forest, looking into it.
    fn start_camera() -> Camera {
        Camera {
            eye: Vec3::new(
                preview::START.x,
                preview::middle_m() + 8.0,
                preview::START.y,
            ),
            yaw: 0.0,
            pitch: 0.06,
            roll: 0.0,
            seated: false,
            speed_kmh: 25.0,
            lens: Lens::EDITOR,
        }
    }

    pub fn reset_camera(&mut self) {
        self.camera = Self::start_camera();
        self.pivot = Self::start_pivot();
    }

    /// The middle of the patch.
    fn start_pivot() -> Vec3 {
        Vec3::Y * preview::middle_m()
    }

    /// The camera, what it turns around and the ground under it, while the patch is there.
    pub fn orbit(&mut self) -> Option<(&mut Camera, &mut Vec3, Floor<'_>)> {
        let floor = Floor::new(self.patch.as_ref()?);
        Some((&mut self.camera, &mut self.pivot, floor))
    }

    /// The ground of the patch as the biome has it now.
    pub fn patch_ground(&self) -> Option<Ground> {
        let mut ground = self.patch.as_ref()?.ground.clone();
        ground.biomes[0] = Some(self.edited.clone());
        Some(ground)
    }

    /// The patch to show the biome on, made when the preview opens.
    pub fn enter(&mut self) -> &TerrainMap {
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
        // The biome of the patch is that of its one layer.
        let shown = patch.ground.biomes[0].as_mut()?;
        if shown.sows_like(&self.edited) {
            return None;
        }
        shown.clone_from(&self.edited);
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
        let bushes = self.edited.undergrowth.len().saturating_sub(1);
        self.selected_bush = self.selected_bush.min(bushes);
    }
}
