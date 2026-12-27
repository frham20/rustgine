//! The state of the biome editor: the biome being edited, the library of saved
//! biomes, and the test patch that the preview shows it on.

use super::asset_folder::AssetFolder;
use crate::{
    biomes::{biome::Biome, preview},
    camera::{Camera, Lens},
    terrain::{
        floor::Floor,
        ground::{Ground, MEADOW_SLOT},
        map::TerrainMap,
        trees::TreeLayer,
    },
};
use glam::Vec3;
use std::path::PathBuf;

pub struct BiomeEditor {
    /// What the panels edit. The preview follows it.
    pub edited: Biome,
    /// The tree of `edited` whose numbers the panel shows.
    pub selected: usize,
    /// The layer of the ground of the map that the panel offers to give `edited` to.
    pub layer: u8,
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
            layer: MEADOW_SLOT,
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
        let biome = patch.ground.biomes.first();
        if biome.is_some_and(|biome| biome.sows_like(&self.edited)) {
            return None;
        }
        patch.ground = preview::ground(&self.edited);
        patch.trees = preview::forest(&self.edited);
        Some(&patch.trees)
    }

    /// The ground of the patch with the biome as it is now.
    pub fn ground(&mut self) -> Option<&Ground> {
        let patch = self.patch.as_mut()?;
        if patch.ground.biomes.first() != Some(&self.edited) {
            patch.ground = preview::ground(&self.edited);
        }
        Some(&patch.ground)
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
