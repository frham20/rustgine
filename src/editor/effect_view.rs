//! The preview of the effect that the Asset Library shows: an entity of its own that
//! plays it in the middle of the test patch, and the camera that turns around it.

use super::{
    effect_library::EffectLibrary,
    effect_playback::{EffectPlayback, EffectStep},
};
use crate::{
    atmosphere::Atmosphere,
    biomes::{biome::Biome, preview},
    camera::{Camera, Lens},
    ecs::{component::Effect, id::EffectId, id::EntityId, transform::Transform, world::World},
    terrain::{floor::Floor, ground::Ground, map::TerrainMap},
    textures::TextureFiles,
    vfx::{self, MAX_EMITTERS},
};
use glam::Vec3;
use std::sync::Arc;

/// How long an effect that ends is left ended before it plays again, in seconds.
const REPLAY_AFTER_S: f32 = 1.0;

pub struct EffectView {
    pub camera: Camera,
    /// What the camera turns around.
    pivot: Vec3,
    /// The patch that the renderer shows while the library shows an effect.
    patch: Option<TerrainMap>,
    /// One entity, which plays the effect that is shown.
    world: World,
    entity: Option<EntityId>,
    shown: Option<EffectId>,
    playback: EffectPlayback,
    paused: bool,
    /// The key of the gradient of each emitter that the panel shows the colour of.
    pub picked: [usize; MAX_EMITTERS],
}

impl Default for EffectView {
    fn default() -> Self {
        let mut world = World::default();
        let middle = Transform::at(Vec3::Y * preview::middle_m());
        let entity = world.spawn("Preview", middle, None).ok();
        Self {
            camera: camera_for(None).0,
            pivot: camera_for(None).1,
            patch: None,
            world,
            entity,
            shown: None,
            playback: EffectPlayback::default(),
            paused: false,
            picked: [0; MAX_EMITTERS],
        }
    }
}

/// How high an effect goes, about, which says how far the camera stands from it.
fn height_of(effect: &vfx::Effect) -> f32 {
    let emitters = effect.emitters.iter().map(|emitter| {
        // Where most of its particles get to, which is less than how far one can.
        let travelled = emitter.speed[1] * emitter.lifetime_s[1] * 0.4;
        let shape = emitter.shape.radius;
        emitter.offset[1] + shape + travelled.min(12.0) + emitter.size_m[1]
    });
    emitters.fold(1.0, f32::max)
}

/// A camera that sees the whole of the effect, and what it turns around.
fn camera_for(effect: Option<&vfx::Effect>) -> (Camera, Vec3) {
    let height = effect.map_or(2.0, height_of);
    let distance = (1.9 * height).clamp(4.0, 40.0);
    let pivot = Vec3::Y * (preview::middle_m() + 0.35 * height);
    let eye = pivot + Vec3::new(0.0, 0.25 * distance, distance);
    let mut camera = Camera {
        eye,
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        seated: false,
        speed_kmh: 25.0,
        lens: Lens::EDITOR,
    };
    camera.look_along(pivot - eye);
    (camera, pivot)
}

impl EffectView {
    /// The patch to show the effect on, made when the preview opens. It is bare: grass
    /// would hide the effects that stay low, as dust.
    pub fn enter(&mut self) -> &TerrainMap {
        let mut bare = Biome::default();
        bare.grass.density_percent = 0;
        self.patch.insert(preview::patch(&bare))
    }

    /// The ground of the patch, which its world takes after it is made.
    pub fn patch_ground(&self) -> Option<&Ground> {
        self.patch.as_ref().map(|patch| &patch.ground)
    }

    /// The preview is no longer on screen.
    pub fn leave(&mut self) {
        self.patch = None;
        self.shown = None;
    }

    /// The camera, what it turns around and the ground under it, while the patch is there.
    pub fn orbit(&mut self) -> Option<(&mut Camera, &mut Vec3, Floor<'_>)> {
        let floor = Floor::new(self.patch.as_ref()?);
        Some((&mut self.camera, &mut self.pivot, floor))
    }

    /// Keeps the camera above the ground of the patch.
    pub fn keep_camera_above_ground(&mut self) {
        if let Some(patch) = &self.patch {
            self.camera.keep_above(&Floor::new(patch));
        }
    }

    pub fn reset_camera(&mut self, library: &EffectLibrary) {
        let effect = self.shown.and_then(|id| library.get(id));
        (self.camera, self.pivot) = camera_for(effect.map(|entry| &*entry.effect));
    }

    pub fn restart(&mut self) {
        if let Some(entity) = self.entity {
            self.playback.restart(entity);
        }
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if let Some(entity) = self.entity {
            self.playback.set_paused(entity, paused);
        }
    }

    /// Plays the chosen effect of `library` for a frame.
    pub fn gather(
        &mut self,
        library: &EffectLibrary,
        seconds: f32,
        textures: Arc<TextureFiles>,
    ) -> &EffectPlayback {
        let chosen = library.selected();
        if chosen != self.shown {
            self.shown = chosen;
            self.reset_camera(library);
            self.set_paused(false);
            if let Some(entity) = self.entity {
                let component = Effect {
                    effect: chosen,
                    ..Effect::default()
                };
                self.world.insert(entity, component);
            }
        }
        // One that ends is shown again, after a moment without it.
        if let Some(entity) = self.entity {
            if self.playback.ended_for(entity, REPLAY_AFTER_S) {
                self.playback.restart(entity);
            }
        }
        let step = EffectStep {
            playing: false,
            seconds,
            wind: Atmosphere::default().ground_wind(),
            textures,
        };
        self.playback.gather(&self.world, library, &[], step);
        &self.playback
    }

    pub fn playback(&self) -> &EffectPlayback {
        &self.playback
    }
}
