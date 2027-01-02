//! The effects that a logic plays on the terrain, which may differ by its type.

use super::{Context, Played, Visitor};
use crate::{
    ecs::id::EffectId,
    terrain::ground::{TerrainType, TERRAIN_TYPES},
};
use glam::Mat4;

/// The names of the parameters of the effects of the types, in the order of
/// `TERRAIN_TYPES`. Map files keep them.
const OWN_NAMES: [&str; TERRAIN_TYPES.len()] = [
    "On dirt",
    "On grass",
    "On rocks",
    "On snow",
    "On ice",
    "On asphalt",
    "On water",
];
/// An effect that a spot left is shown this long, for its particles to live out.
const LINGER_S: f32 = 10.0;

#[derive(Default)]
pub struct TerrainEffects {
    /// What plays on a type that has none of its own.
    pub any: Option<EffectId>,
    /// By `TERRAIN_TYPES`.
    own: [Option<EffectId>; TERRAIN_TYPES.len()],
}

impl TerrainEffects {
    /// Names the parameter of each type.
    pub fn own_params(&mut self, visitor: &mut dyn Visitor, help: &'static str) {
        for (effect, name) in self.own.iter_mut().zip(OWN_NAMES) {
            visitor.effect(name, help, effect);
        }
    }

    /// Whether nothing plays on any type.
    pub fn is_none(&self) -> bool {
        self.any.is_none() && self.own.iter().all(Option::is_none)
    }

    /// What plays on `terrain`. `any` only stands in for water if `on_water`.
    pub fn of(&self, terrain: TerrainType, on_water: bool) -> Option<EffectId> {
        let stands_in = on_water || terrain != TerrainType::Water;
        self.own[terrain as usize].or(self.any.filter(|_| stands_in))
    }
}

/// The effects that have played of late at the spots of a logic. One that a spot no
/// longer plays goes on being shown there with no births, or its particles would vanish.
#[derive(Default)]
pub struct Trails(Vec<Trail>);

struct Trail {
    spot: u64,
    effect: EffectId,
    /// The seconds since the spot played it.
    idle_s: f32,
}

impl Trails {
    /// Shows at `place`, which is that of the spot number `spot` in this frame, `playing`
    /// with `rate` times its births, if there is one, and what played there before with
    /// none.
    pub fn show(
        &mut self,
        context: &mut Context,
        spot: u64,
        place: Mat4,
        playing: Option<EffectId>,
        rate: f32,
    ) {
        if let Some(effect) = playing {
            let mut known = self.0.iter_mut();
            match known.find(|trail| trail.spot == spot && trail.effect == effect) {
                Some(trail) => trail.idle_s = 0.0,
                None => self.0.push(Trail {
                    spot,
                    effect,
                    idle_s: 0.0,
                }),
            }
        }
        self.0.retain_mut(|trail| {
            if trail.spot != spot {
                return true;
            }
            let now = playing == Some(trail.effect);
            if !now {
                trail.idle_s += context.seconds;
            }
            if trail.idle_s > LINGER_S {
                return false;
            }
            context.shown.effects.push(Played {
                key: Played::key(context.entity, spot ^ (trail.effect.bits() << 8)),
                effect: trail.effect,
                transform: place,
                rate: if now { rate } else { 0.0 },
            });
            true
        });
    }
}
