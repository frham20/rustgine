//! The effects that the entities play, as the renderer takes them, and what the editor
//! remembers of each between frames: none of it is kept in the scene.

use super::effect_library::EffectLibrary;
use crate::{
    ecs::{component::Effect, id::EntityId, world::World},
    particles::{EffectFrame, EffectInstance},
};
use std::collections::HashMap;

#[derive(Clone, Copy, Default)]
struct Control {
    restarts: u32,
    paused: bool,
}

#[derive(Default)]
pub struct EffectPlayback {
    controls: HashMap<EntityId, Control>,
    /// Counts the starts and the ends of Play, which start every effect over.
    plays: u32,
    shown: Vec<EffectInstance>,
    seconds: f32,
}

impl EffectPlayback {
    /// Starts the effect of the entity over.
    pub fn restart(&mut self, id: EntityId) {
        let control = self.controls.entry(id).or_default();
        control.restarts = control.restarts.wrapping_add(1);
    }

    pub fn paused(&self, id: EntityId) -> bool {
        self.controls.get(&id).is_some_and(|control| control.paused)
    }

    pub fn set_paused(&mut self, id: EntityId, paused: bool) {
        self.controls.entry(id).or_default().paused = paused;
    }

    /// Called when Play starts and when it ends.
    pub fn play_changed(&mut self) {
        self.plays = self.plays.wrapping_add(1);
    }

    /// Collects the effects that the entities of `world` show in a frame of `seconds`,
    /// but for those of the entities `without`. The game, while it plays, shows those
    /// that play on start.
    pub fn gather(
        &mut self,
        world: &World,
        library: &EffectLibrary,
        without: &[EntityId],
        playing: bool,
        seconds: f32,
    ) {
        self.seconds = seconds;
        self.shown.clear();
        let effects = world
            .components::<Effect>()
            .filter(|(id, effect)| !without.contains(id) && (effect.play_on_start || !playing))
            .filter_map(|(id, effect)| {
                let entry = library.get(effect.effect?)?;
                let control = self.controls.get(&id).copied().unwrap_or_default();
                Some(EffectInstance {
                    key: id.bits(),
                    effect: entry.effect.clone(),
                    transform: world.world_matrix(id)?,
                    seed: effect.seed,
                    // Each is a count that only grows, so their sum changes with either.
                    restarts: self.plays.wrapping_add(control.restarts),
                    paused: control.paused && !playing,
                })
            });
        self.shown.extend(effects);
    }

    pub fn frame(&self) -> EffectFrame<'_> {
        EffectFrame {
            instances: &self.shown,
            seconds: self.seconds,
        }
    }
}
