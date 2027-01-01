//! The effects that the entities play, as the renderer takes them, and what the editor
//! remembers of each between frames: none of it is kept in the scene.

use super::effect_library::EffectLibrary;
use crate::{
    ecs::{
        component::{Effect, ForceField},
        id::{EffectId, EntityId},
        world::World,
    },
    logic::{Blast, Played},
    renderer::{EffectFrame, EffectInstance},
    scene::SceneLight,
    textures::TextureFiles,
    vfx,
};
use glam::{Mat4, Vec3};
use std::{collections::HashMap, sync::Arc};

#[derive(Clone, Copy, Default)]
struct Control {
    restarts: u32,
    paused: bool,
}

/// What an entity played last, and for how long, for its light to go out when it ends.
struct Age {
    effect: EffectId,
    revision: u32,
    restarts: u32,
    seconds: f32,
    /// As `ends_after` of the effect.
    ends: Option<f32>,
}

/// An effect that a logic set off, while it plays.
struct Blasted {
    blast: Blast,
    key: u64,
    seconds: f32,
}

/// One that never ends is stopped after this long, and then lets its particles die.
const ENDLESS_BLAST_S: f32 = 20.0;
/// How long the effect of a biome takes to come or to go, in seconds.
const AMBIANCE_FADE_S: f32 = 3.0;

/// What a frame moves the effects by and with.
pub struct EffectStep {
    /// Whether the game plays: it shows only the effects that play on start.
    pub playing: bool,
    pub seconds: f32,
    /// The ground wind of the map, in metres per second along x and z.
    pub wind: [f32; 2],
    /// Where the textures that emitters name are.
    pub textures: Arc<TextureFiles>,
}

#[derive(Default)]
pub struct EffectPlayback {
    controls: HashMap<EntityId, Control>,
    blasts: Vec<Blasted>,
    /// Numbers the blasts, to tell them apart.
    blasted: u64,
    fields: Vec<vfx::Field>,
    /// The effects of the biomes around the camera, each with how much of it plays,
    /// from 0 to 1 as it comes, and below 0 once it is gone, while its particles die.
    ambiance: Vec<(EffectId, f32)>,
    /// Counts the starts and the ends of Play, which start every effect over.
    plays: u32,
    shown: Vec<EffectInstance>,
    ages: HashMap<EntityId, Age>,
    seconds: f32,
    wind: [f32; 2],
    textures: Arc<TextureFiles>,
    /// The lights of the effects that `gather` found.
    lights: Vec<SceneLight>,
    /// Seconds that the flicker of the lights moves by.
    time_s: f32,
}

impl EffectPlayback {
    /// Starts the effect of the entity over.
    pub fn restart(&mut self, id: EntityId) {
        let control = self.controls.entry(id).or_default();
        control.restarts = control.restarts.wrapping_add(1);
    }

    /// Whether the effect of the entity has been over for `seconds`, if it ends at all.
    pub fn ended_for(&self, id: EntityId, seconds: f32) -> bool {
        self.ages
            .get(&id)
            .is_some_and(|age| age.ends.is_some_and(|end| age.seconds > end + seconds))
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
        self.blasts.clear();
    }

    /// Collects the effects that the entities of `world` show in a frame, but for those
    /// of the entities `without`, and their lights.
    pub fn gather(
        &mut self,
        world: &World,
        library: &EffectLibrary,
        without: &[EntityId],
        step: EffectStep,
    ) {
        self.seconds = step.seconds;
        self.wind = step.wind;
        self.textures = step.textures;
        // It starts over every hour, long before a float loses the flicker.
        self.time_s = (self.time_s + step.seconds) % 3_600.0;
        self.shown.clear();
        self.lights.clear();
        self.fields.clear();
        self.fields.extend(
            world
                .components::<ForceField>()
                .filter_map(|(id, field)| Some(field_of(&field, world.world_matrix(id)?))),
        );
        let playing = step.playing;
        // Those of entities that no longer play are forgotten.
        let mut past = std::mem::take(&mut self.ages);
        let effects = world
            .components::<Effect>()
            .filter(|(id, effect)| !without.contains(id) && (effect.play_on_start || !playing));
        for (id, effect) in effects {
            let Some(entry) = effect.effect.and_then(|effect| library.get(effect)) else {
                continue;
            };
            let Some(transform) = world.world_matrix(id) else {
                continue;
            };
            let before = past.remove(&id);
            // Its file changed, or the entity plays another one: it starts over.
            let changed = |age: &Age| age.effect != entry.id || age.revision != entry.revision;
            if before.as_ref().is_some_and(changed) {
                self.restart(id);
            }
            let control = self.controls.get(&id).copied().unwrap_or_default();
            // Each is a count that only grows, so their sum changes with either.
            let restarts = self.plays.wrapping_add(control.restarts);
            let paused = control.paused && !playing;
            let tuning = effect.tuning.of(entry.effect.exposed);
            let mut age = before
                .filter(|age| age.restarts == restarts)
                .unwrap_or_else(|| Age {
                    effect: entry.id,
                    revision: entry.revision,
                    restarts,
                    seconds: -step.seconds,
                    ends: None,
                });
            (age.effect, age.revision) = (entry.id, entry.revision);
            age.ends = ends_after(&entry.effect);
            if !paused {
                age.seconds += step.seconds;
            }
            let played = age.seconds.max(0.0) + entry.effect.warmup_s;
            let ended = age.ends;
            self.ages.insert(id, age);
            if let Some(mut light) = entry.effect.light {
                light.intensity *= tuning.intensity * faded(light.fade_s, played);
                for (color, tint) in light.color.iter_mut().zip(tuning.color) {
                    *color *= tint;
                }
                let over = ended.is_some_and(|end| played >= end);
                if !over && light.intensity > 0.0 {
                    let time = if paused { 0.0 } else { self.time_s };
                    let seed = effect.seed.wrapping_add(id.bits() as u32);
                    self.lights.push(light_of(light, transform, time, seed));
                }
            }
            self.shown.push(EffectInstance {
                key: id.bits(),
                effect: entry.effect.clone(),
                transform,
                seed: effect.seed,
                restarts,
                paused,
                warm: true,
                tuning,
            });
        }
    }

    /// Adds to what `gather` collected the effects that the logics of the game show and
    /// set off, and what they move particles with.
    pub fn gather_logics(
        &mut self,
        library: &EffectLibrary,
        played: &[Played],
        set_off: Vec<Blast>,
        fields: &[vfx::Field],
    ) {
        self.fields.extend_from_slice(fields);
        for &Played {
            key,
            effect,
            transform,
            rate,
        } in played
        {
            self.show(library, key, effect, transform, rate, None);
        }
        for blast in set_off {
            self.blasted = self.blasted.wrapping_add(1);
            self.blasts.push(Blasted {
                blast,
                key: Played::key(None, self.blasted),
                seconds: -self.seconds,
            });
        }
        let mut blasts = std::mem::take(&mut self.blasts);
        blasts.retain_mut(|blasted| {
            let Some(entry) = library.get(blasted.blast.effect) else {
                return false;
            };
            blasted.seconds += self.seconds;
            // Twice, for what is born when another particle dies.
            let longest = (entry.effect.emitters.iter())
                .map(|emitter| emitter.lifetime_s[1])
                .fold(0.0, f32::max)
                * 2.0;
            let ends = ends_after(&entry.effect);
            let (end, rate) = match ends {
                Some(end) => (end, 1.0),
                None => {
                    let going = f32::from(u8::from(blasted.seconds < ENDLESS_BLAST_S));
                    (ENDLESS_BLAST_S + longest, going)
                }
            };
            if blasted.seconds > end {
                return false;
            }
            let Blast { effect, transform } = blasted.blast;
            let since = Some(blasted.seconds.max(0.0));
            self.show(library, blasted.key, effect, transform, rate, since);
            true
        });
        self.blasts = blasts;
    }

    /// Adds to what `gather` collected `effect`, that of the biome under the camera at
    /// `eye`, around it. One comes as another goes.
    pub fn gather_ambiance(
        &mut self,
        library: &EffectLibrary,
        effect: Option<EffectId>,
        eye: Vec3,
    ) {
        if let Some(effect) = effect {
            if !self.ambiance.iter().any(|&(known, _)| known == effect) {
                self.ambiance.push((effect, 0.0));
            }
        }
        let step = self.seconds / AMBIANCE_FADE_S;
        let mut ambiance = std::mem::take(&mut self.ambiance);
        ambiance.retain_mut(|(known, part)| {
            let Some(entry) = library.get(*known) else {
                return false;
            };
            if effect == Some(*known) {
                *part = (part.max(0.0) + step).min(1.0);
            } else {
                *part -= step;
                let longest = (entry.effect.emitters.iter())
                    .map(|emitter| emitter.lifetime_s[1])
                    .fold(0.0, f32::max);
                if *part * AMBIANCE_FADE_S < -longest {
                    return false;
                }
            }
            let key = Played::key(None, known.bits());
            let around = Mat4::from_translation(eye);
            self.show(library, key, *known, around, part.max(0.0), None);
            true
        });
        self.ambiance = ambiance;
    }

    /// Shows an effect of a logic: `since` is how long ago it was set off, if it was.
    fn show(
        &mut self,
        library: &EffectLibrary,
        key: u64,
        effect: EffectId,
        transform: Mat4,
        rate: f32,
        since: Option<f32>,
    ) {
        let Some(entry) = library.get(effect) else {
            return;
        };
        let seed = (key >> 32) as u32;
        if let Some(mut light) = entry.effect.light {
            light.intensity *= rate.min(1.0) * since.map_or(1.0, |s| faded(light.fade_s, s));
            if light.intensity > 0.0 {
                self.lights
                    .push(light_of(light, transform, self.time_s, seed));
            }
        }
        self.shown.push(EffectInstance {
            key,
            effect: entry.effect.clone(),
            transform,
            seed,
            restarts: self.plays,
            paused: false,
            warm: false,
            tuning: vfx::Tuning {
                rate,
                ..Default::default()
            },
        });
    }

    /// The lights that the effects of the last `gather` cast.
    pub fn lights(&self) -> &[SceneLight] {
        &self.lights
    }

    pub fn frame(&self) -> EffectFrame<'_> {
        EffectFrame {
            instances: &self.shown,
            seconds: self.seconds,
            wind: self.wind,
            fields: &self.fields,
            textures: Some(&self.textures),
        }
    }
}

/// A force field of an entity as the particles take it.
fn field_of(field: &ForceField, transform: Mat4) -> vfx::Field {
    let (scale, rotation, at) = transform.to_scale_rotation_translation();
    let axis = match field.kind {
        vfx::FieldKind::Wind => Vec3::NEG_Z,
        vfx::FieldKind::Vortex | vfx::FieldKind::Pull => Vec3::Y,
    };
    vfx::Field {
        kind: field.kind,
        at,
        axis: rotation * axis,
        radius_m: field.radius_m * scale.abs().max_element(),
        strength: field.strength,
    }
}

/// When the last particle of an effect is gone, in seconds from its start, or `None` for
/// one that never ends.
fn ends_after(effect: &vfx::Effect) -> Option<f32> {
    (0..effect.emitters.len()).try_fold(0.0_f32, |end, at| {
        let emitter = &effect.emitters[at];
        // One born from the deaths of another goes on as long as that one, then its life.
        let (source, after) = match effect.parent_of(at) {
            Some(parent) => (&effect.emitters[parent], emitter.lifetime_s[1]),
            None => (emitter, 0.0),
        };
        let finite = source.duration_s > 0.0 && !source.loops;
        finite.then(|| end.max(source.duration_s + source.lifetime_s[1] + after))
    })
}

/// What is left of a light that dies out over `fade_s` seconds, `played` seconds in.
fn faded(fade_s: f32, played: f32) -> f32 {
    if fade_s <= 0.0 {
        return 1.0;
    }
    (1.0 - played / fade_s).max(0.0)
}

/// The light of an effect as the renderer takes it, `time_s` seconds into its flicker.
fn light_of(light: vfx::EffectLight, transform: Mat4, time_s: f32, seed: u32) -> SceneLight {
    // Three waves that do not line up, so that the flicker is not seen to repeat.
    let phase = (seed % 1_000) as f32;
    let wave = |rate: f32| (time_s * rate + phase).sin();
    let flicker = 0.5 * wave(11.3) + 0.3 * wave(23.7) + 0.2 * wave(5.1);
    let scale = transform.x_axis.truncate().length();
    SceneLight {
        position: transform.transform_point3(Vec3::from(light.offset)),
        color: light.color,
        intensity: light.intensity * (1.0 + light.flicker * flicker),
        range_m: light.range_m * scale,
        spot: None,
    }
}

#[cfg(test)]
mod tests {
    use super::ends_after;
    use crate::vfx::{Effect, Emitter};

    #[test]
    fn an_effect_ends_once_each_emitter_has() {
        let mut effect = Effect::campfire();
        assert_eq!(ends_after(&effect), None);
        let short = Emitter {
            duration_s: 1.0,
            loops: false,
            lifetime_s: [0.5, 2.0],
            ..Emitter::default()
        };
        effect.emitters = vec![short.clone(), short];
        effect.emitters[1].duration_s = 4.0;
        assert_eq!(ends_after(&effect), Some(6.0));
    }
}
