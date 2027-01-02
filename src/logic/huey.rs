//! The logic of the Huey: it flies the helicopter of `crate::helicopter` with the keys
//! and the mouse, keeps the camera on it, and
//! brings the entity and its model along.

use super::{
    obstacles,
    terrain_effects::{TerrainEffects, Trails},
    Blast, Context, GameLogic, Visitor,
};
use crate::{
    camera::Lens,
    ecs::{
        component::Model,
        id::{EffectId, ModelId},
        transform::Transform,
    },
    helicopter::{
        chase::{Chase, DISTANCE_M, PILOT_EYE},
        looks, rig, spec, Controls, Helicopter, Start, Under,
    },
    interface::{
        Input, MouseButton, VK_A, VK_C, VK_D, VK_DOWN, VK_LEFT, VK_RIGHT, VK_S, VK_UP, VK_V, VK_W,
    },
    scene::ModelInstance,
    terrain::{floor::Floor, footing::Footing, map::TerrainMap},
    vfx::{Field, FieldKind},
};
use glam::{Mat4, Quat, Vec2, Vec3};
use std::f32::consts::TAU;

/// A start at the camera is this far in front of it, so that it is seen.
const AHEAD_M: f32 = 20.0;
/// A start in the air above its entity.
const ENTITY_HEIGHT_M: f32 = 50.0;
/// What the arrow keys count for, in pixels of the mouse a second.
const ARROW_PIXELS: f32 = 500.0;
/// The field of view in the cockpit, and what zooming leaves of the field of view.
const COCKPIT_FOV_DEG: f32 = 72.0;
const ZOOM: f32 = 0.5;
/// The wash of the rotor raises what is on the ground up to this far under it, in metres.
const WASH_HEIGHT_M: f32 = 25.0;
/// How fast the air goes down under the rotor, and out along the ground, at full power.
const WASH_M_S: f32 = 14.0;
/// Where the effect of the downwash plays: at so many places of a ring of this radius,
/// with this factor on its births at each.
const WASH_SPOTS: u64 = 8;
const WASH_RING_M: f32 = 0.6 * spec::ROTOR_RADIUS_M;
const WASH_BIRTHS: f32 = 4.0;

/// The helicopter and the camera on it, once the game has started.
struct Flying {
    helicopter: Helicopter,
    chase: Chase,
    /// The scale of the entity in the world.
    scale: Vec3,
    /// The lens of the camera that the game started with, and how far it is zoomed, from
    /// 0 to 1.
    lens: Lens,
    zoom: f32,
    /// The model that the helicopter has its parts from, and its load.
    fitted: Option<(ModelId, u64)>,
    /// What the rotor raised of late.
    trails: Trails,
}

pub struct Huey {
    flown: bool,
    at_camera: bool,
    in_air: bool,
    sensitivity: f32,
    inverted: bool,
    turn_deg: f32,
    camera_m: f32,
    downwash: TerrainEffects,
    crash: Option<EffectId>,
    flying: Option<Flying>,
}

impl Default for Huey {
    fn default() -> Self {
        let controls = Controls::default();
        Self {
            flown: true,
            at_camera: true,
            in_air: false,
            sensitivity: controls.sensitivity,
            inverted: false,
            turn_deg: 180.0,
            camera_m: DISTANCE_M,
            downwash: TerrainEffects::default(),
            crash: None,
            flying: None,
        }
    }
}

/// What is under a place: the ground, or the water over it.
fn surface<'f, 'm>(floor: &'f Floor<'m>, map: &TerrainMap) -> impl Fn(Vec2) -> Under + use<'f, 'm> {
    let water = map.water_level;
    move |xz| {
        let ground = floor.drawn(xz);
        Under {
            height: ground.max(water),
            water: ground < water,
        }
    }
}

impl Huey {
    /// The keys and the mouse of this frame. `looking` keeps the mouse for the view.
    fn controls(&self, input: &Input, look: Vec2, looking: bool, seconds: f32) -> Controls {
        let key = |key| f32::from(u8::from(input.is_key_down(key)));
        let mut stick = if looking { Vec2::ZERO } else { look };
        if self.inverted {
            stick.y = -stick.y;
        }
        // The down arrow lowers the nose, as moving the mouse away does.
        let arrows = Vec2::new(key(VK_RIGHT) - key(VK_LEFT), key(VK_UP) - key(VK_DOWN));
        stick += arrows * (ARROW_PIXELS * seconds);
        Controls {
            power: key(VK_W) - key(VK_S),
            pedals: key(VK_D) - key(VK_A),
            mouse: stick,
            sensitivity: self.sensitivity,
        }
    }
}

impl GameLogic for Huey {
    fn params(&mut self, visitor: &mut dyn Visitor) {
        visitor.flag(
            "Flown",
            "The keys, the mouse and the camera of Play go to this helicopter. Only the \
             first such one of the scene has them.",
            &mut self.flown,
        );
        visitor.flag(
            "Start at the camera",
            "It starts in front of the camera, headed where the camera looks. Otherwise \
             at its entity, headed as its model faces.",
            &mut self.at_camera,
        );
        visitor.flag(
            "Start in the air",
            "It starts hovering, at the height of the camera or 50 m above its entity. \
             Otherwise on its skids, the rotor turning.",
            &mut self.in_air,
        );
        visitor.number(
            "Mouse sensitivity",
            "How far a movement of the mouse tilts the helicopter.",
            [0.2, 4.0],
            "%.2f",
            &mut self.sensitivity,
        );
        visitor.flag(
            "Inverted mouse",
            "Pulling the mouse back lowers the nose, instead of raising it.",
            &mut self.inverted,
        );
        visitor.number(
            "Model turn",
            "Turns the model so that its nose is in front: 180 for one whose nose is \
             toward +Z in its file, 0 toward -Z.",
            [0.0, 360.0],
            "%.0f deg",
            &mut self.turn_deg,
        );
        visitor.number(
            "Camera distance",
            "From the camera behind to the helicopter.",
            [10.0, 80.0],
            "%.0f m",
            &mut self.camera_m,
        );
        visitor.effect(
            "Downwash",
            "Plays on the ground under the rotor, more as it comes near with power on, on \
             the terrain types that have no effect of their own.",
            &mut self.downwash.any,
        );
        self.downwash.own_params(
            visitor,
            "Plays under the rotor on this type of terrain, in place of Downwash.",
        );
        visitor.effect(
            "Crash effect",
            "Plays where it crashes, such as the Explosion template of the Asset Library.",
            &mut self.crash,
        );
    }

    fn plays(&self) -> bool {
        self.flown
    }

    fn start(&mut self, context: &mut Context) {
        let Some(player) = &context.player else {
            return;
        };
        let matrix = context.entity.and_then(|id| context.world.world_matrix(id));
        let scale = matrix.map_or(Vec3::ONE, |matrix| matrix.to_scale_rotation_translation().0);
        let floor = Floor::new(context.map);
        let under = surface(&floor, context.map);
        let (at, yaw) = match matrix.filter(|_| !self.at_camera) {
            Some(matrix) => {
                let turned = context
                    .entity
                    .and_then(|id| context.world.world_rotation(id))
                    .unwrap_or_default();
                let nose = turned * Quat::from_rotation_y(-self.turn_deg.to_radians());
                let way = nose * Vec3::NEG_Z;
                let place = matrix.w_axis.truncate();
                let height = if self.in_air {
                    under(Vec2::new(place.x, place.z)).height + ENTITY_HEIGHT_M
                } else {
                    place.y
                };
                (place.with_y(height), way.x.atan2(-way.z))
            }
            None => {
                let camera = &player.camera;
                let ahead = Vec3::new(camera.yaw.sin(), 0.0, -camera.yaw.cos());
                let at = if self.in_air {
                    camera.eye
                } else {
                    camera.eye + ahead * AHEAD_M
                };
                (at, camera.yaw)
            }
        };
        let start = Start {
            at,
            yaw,
            flying: self.in_air,
        };
        let helicopter = Helicopter::new(start, &under);
        let chase = Chase::new(&helicopter, self.camera_m);
        self.flying = Some(Flying {
            helicopter,
            chase,
            scale,
            lens: player.camera.lens,
            zoom: 0.0,
            fitted: None,
            trails: Trails::default(),
        });
    }

    fn update(&mut self, context: &mut Context) {
        let Some(player) = &context.player else {
            return;
        };
        // While V or the middle button is held, the mouse looks around, and the tilt
        // stays as it is.
        let looking =
            player.input.is_mouse_down(MouseButton::Middle) || player.input.is_key_down(VK_V);
        let around = looking.then_some(player.look);
        let controls = self.controls(player.input, player.look, looking, context.seconds);
        let switch = player.input.is_key_pressed(VK_C);
        let zooming = player.input.is_mouse_down(MouseButton::Right);
        let Some(flying) = &mut self.flying else {
            return;
        };
        let floor = Floor::new(context.map);
        let under = surface(&floor, context.map);
        flying.chase.cockpit ^= switch;
        let model = context.entity.and_then(|id| context.world.get::<Model>(id));
        let loaded = model
            .and_then(|model| model.model)
            .and_then(|id| Some((id, context.models.stamp(id)?)));
        if flying.fitted != loaded {
            flying.fitted = loaded;
            let turn = self.turn_deg.to_radians();
            let own = worn(context, flying.scale, turn)
                .and_then(|worn| obstacles::own_parts(context.models, worn.id, worn.fit?));
            flying.helicopter.set_parts(own);
        }
        obstacles::near(
            context.models,
            context.forest,
            &floor,
            flying.helicopter.fuselage().position,
            obstacles::AIRCRAFT_REACH_M,
            &mut flying.helicopter.obstacles,
        );
        // A crash puts it back at its start: this is where it was.
        let before = flying.helicopter.fuselage().position;
        if flying.helicopter.update(context.seconds, controls, &under) {
            if let Some(effect) = self.crash {
                let ground = under(Vec2::new(before.x, before.z)).height;
                context.shown.blasts.push(Blast {
                    effect,
                    transform: Mat4::from_translation(before.with_y(before.y.max(ground))),
                });
            }
            let cockpit = flying.chase.cockpit;
            flying.chase = Chase::new(&flying.helicopter, self.camera_m);
            flying.chase.cockpit = cockpit;
        }
        if context.show_solids {
            flying.helicopter.outline(&mut context.shown.lines);
        }
        flying
            .chase
            .update(context.seconds, &flying.helicopter, around);
        let target = f32::from(u8::from(zooming));
        flying.zoom += (target - flying.zoom) * (1.0 - (-12.0 * context.seconds).exp());
        let worn = worn(context, flying.scale, self.turn_deg.to_radians());
        let eye = worn.as_ref().and_then(|worn| {
            let bones = context.models.bones(worn.id)?;
            rig::eye(bones, worn.fit?)
        });
        if let Some(player) = &mut context.player {
            let eye = eye.unwrap_or(PILOT_EYE);
            flying
                .chase
                .place(player.camera, &flying.helicopter, eye, |xz| {
                    under(xz).height
                });
            let fov = if flying.chase.cockpit {
                COCKPIT_FOV_DEG
            } else {
                flying.lens.fov_deg
            };
            player.camera.lens = Lens {
                fov_deg: fov * (1.0 - (1.0 - ZOOM) * flying.zoom),
                ..flying.lens
            };
        }
        show(context, flying, worn);
        let place = flying.helicopter.fuselage().position;
        wash(
            context,
            place,
            &floor,
            flying.helicopter.power(),
            &self.downwash,
            &mut flying.trails,
        );
    }
}

/// What the air that the rotor throws down does: it moves the particles around, and
/// shows on a ring of the ground under the helicopter at `place` the effect of the type of
/// terrain at each place of it.
fn wash(
    context: &mut Context,
    place: Vec3,
    floor: &Floor,
    power: f32,
    effects: &TerrainEffects,
    trails: &mut Trails,
) {
    let (map, water) = (context.map, context.water);
    let met = |xz| Footing::at(map, water, xz, floor.drawn(xz));
    let ground = met(Vec2::new(place.x, place.z)).height;
    let near = (1.0 - (place.y - ground) / WASH_HEIGHT_M).clamp(0.0, 1.0);
    let foot = place.with_y(ground);
    context.shown.fields.push(Field {
        kind: FieldKind::Wind,
        at: place,
        axis: Vec3::NEG_Y,
        radius_m: 2.0 * spec::ROTOR_RADIUS_M,
        strength: WASH_M_S * power,
    });
    // It goes out along the ground.
    context.shown.fields.push(Field {
        kind: FieldKind::Pull,
        at: foot,
        axis: Vec3::Y,
        radius_m: 2.0 * spec::ROTOR_RADIUS_M,
        strength: -WASH_M_S * power * near,
    });
    if !effects.is_none() {
        // The effect alone is lost in what the rotor blows around, so that it plays at
        // several places, with more births at each.
        for spot in 0..WASH_SPOTS {
            let angle = TAU * spot as f32 / WASH_SPOTS as f32;
            let xz = Vec2::new(foot.x, foot.z) + Vec2::from_angle(angle) * WASH_RING_M;
            let footing = met(xz);
            let at = Mat4::from_translation(Vec3::new(xz.x, footing.height, xz.y));
            let effect = effects.of(footing.terrain, true);
            trails.show(context, spot, at, effect, power * near * WASH_BIRTHS);
        }
    }
}

/// The model that the entity of the helicopter wears.
struct Worn {
    id: ModelId,
    cast_shadows: bool,
    /// Where it goes in the fuselage, once it is loaded.
    fit: Option<Mat4>,
}

/// The model of the entity. None for an entity without one, or whose model cannot be
/// loaded. `turn` brings its nose ahead.
fn worn(context: &Context, scale: Vec3, turn: f32) -> Option<Worn> {
    let model = context.world.get::<Model>(context.entity?)?;
    let id = model.model?;
    let models = &context.models;
    let fit = models.bounds(id).map(|(min, max)| {
        let hub = models.bones(id).and_then(rig::hub);
        looks::fit([min, max], hub, turn, scale)
    });
    if fit.is_none() && models.failure(id).is_some() {
        return None;
    }
    Some(Worn {
        id,
        cast_shadows: model.cast_shadows,
        fit,
    })
}

/// Brings the entity to where the helicopter is, and shows the helicopter: the model of
/// the entity, or boxes and tubes if it has none.
fn show(context: &mut Context, flying: &Flying, worn: Option<Worn>) {
    let body = looks::matrix(&flying.helicopter);
    let fit = worn.as_ref().and_then(|worn| worn.fit);
    let place = body * fit.unwrap_or(Mat4::from_scale(flying.scale));
    if let Some(id) = context.entity {
        let parent = context.world.parent_matrix(id).unwrap_or_default();
        context
            .world
            .set_transform(id, Transform::from_matrix(parent.inverse() * place));
    }
    if let Some(worn) = worn {
        context.shown.hidden.extend(context.entity);
        // Even before it is there, so that it is loaded.
        context.shown.models.push(ModelInstance {
            model: worn.id,
            world: place,
            cast_shadows: worn.cast_shadows,
            pose: fit.and_then(|fit| {
                let bones = context.models.bones(worn.id)?;
                rig::pose(bones, fit, &flying.helicopter)
            }),
            moving: true,
        });
        return;
    }
    for (id, make) in looks::models() {
        if !context.models.knows(id) {
            context.models.add(make(id));
        }
    }
    context
        .shown
        .models
        .extend(looks::instances(&flying.helicopter));
}
