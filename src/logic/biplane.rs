//! The logic of the biplane: it flies the airplane of `crate::airplane` with the keys and
//! the mouse, keeps the camera on it, and brings the entity and its model along.

use super::{obstacles, Blast, Context, GameLogic, Visitor};
use crate::{
    airplane::{
        chase::{Chase, DISTANCE_M, PILOT_EYE},
        looks, rig, Airplane, Controls, Tuning,
    },
    camera::Lens,
    ecs::{
        component::Model,
        id::{EffectId, ModelId},
        transform::Transform,
    },
    interface::{Input, MouseButton, VK_A, VK_C, VK_D, VK_S, VK_V, VK_W},
    scene::ModelInstance,
    terrain::{floor::Floor, map::TerrainMap},
};
use glam::{Mat4, Quat, Vec2, Vec3};

/// Km/h for a metre per second.
const KMH: f32 = 3.6;
/// The field of view in the cockpit, and what zooming leaves of the field of view.
const COCKPIT_FOV_DEG: f32 = 72.0;
const ZOOM: f32 = 0.5;
/// How long a crash is watched before the airplane flies again, in seconds.
const WRECK_S: f32 = 2.0;
/// How far above the ground the camera stays when it steps back from a crash.
const WRECK_CLEARANCE_M: f32 = 1.5;

/// The airplane and the camera on it, once the game has started.
struct Flying {
    airplane: Airplane,
    chase: Chase,
    /// The scale of the entity in the world.
    scale: Vec3,
    /// The lens of the camera that the game started with, and how far it is zoomed, from
    /// 0 to 1.
    lens: Lens,
    zoom: f32,
    /// The model that the airplane has its parts from, and its load.
    fitted: Option<(ModelId, u64)>,
    /// The seconds before it flies again after a crash, 0 or less while it flies.
    wreck_s: f32,
}

pub struct Biplane {
    flown: bool,
    at_camera: bool,
    altitude_m: f32,
    speed_kmh: f32,
    power: f32,
    effects: f32,
    sensitivity: f32,
    centering: f32,
    inverted: bool,
    turn_deg: f32,
    camera_m: f32,
    crash: Option<EffectId>,
    flying: Option<Flying>,
}

impl Default for Biplane {
    fn default() -> Self {
        let tuning = Tuning::default();
        let controls = Controls::default();
        Self {
            flown: true,
            at_camera: true,
            altitude_m: tuning.altitude,
            speed_kmh: (tuning.speed * KMH).round(),
            power: tuning.power,
            effects: tuning.effects,
            sensitivity: controls.sensitivity,
            centering: controls.centering,
            inverted: controls.inverted,
            turn_deg: 180.0,
            camera_m: DISTANCE_M,
            crash: None,
            flying: None,
        }
    }
}

/// The height of what the airplane would hit: the ground or the water.
fn surface<'f, 'm>(floor: &'f Floor<'m>, map: &TerrainMap) -> impl Fn(Vec2) -> f32 + use<'f, 'm> {
    let water = map.water_level;
    move |xz| floor.drawn(xz).max(water)
}

impl Biplane {
    /// The keys and the mouse of this frame.
    fn controls(&self, input: &Input, mouse: Vec2) -> Controls {
        let key = |key| f32::from(u8::from(input.is_key_down(key)));
        Controls {
            throttle: key(VK_W) - key(VK_S),
            pedals: key(VK_D) - key(VK_A),
            mouse,
            sensitivity: self.sensitivity,
            centering: self.centering,
            inverted: self.inverted,
        }
    }
}

impl GameLogic for Biplane {
    fn params(&mut self, visitor: &mut dyn Visitor) {
        visitor.flag(
            "Flown",
            "The keys, the mouse and the camera of Play go to this airplane. Only the first \
             such one of the scene has them.",
            &mut self.flown,
        );
        visitor.flag(
            "Start at the camera",
            "It starts where the camera is, headed where the camera looks. Otherwise at \
             Height above its entity, headed as its model faces.",
            &mut self.at_camera,
        );
        visitor.number(
            "Height",
            "Above the ground, where it comes back after hitting it, and where it starts \
             above its entity.",
            [50.0, 3000.0],
            "%.0f m",
            &mut self.altitude_m,
        );
        visitor.number(
            "Start speed",
            "At the start and after a crash, with the throttle that holds it.",
            [130.0, 240.0],
            "%.0f km/h",
            &mut self.speed_kmh,
        );
        visitor.number(
            "Engine power",
            "A factor of the 450 hp of the real one.",
            [0.3, 2.0],
            "%.2f",
            &mut self.power,
        );
        visitor.number(
            "Engine effects",
            "The torque and the pull of the propeller. 0 leaves only its thrust.",
            [0.0, 2.0],
            "%.2f",
            &mut self.effects,
        );
        visitor.number(
            "Mouse sensitivity",
            "How far the stick goes for a movement of the mouse.",
            [0.2, 4.0],
            "%.2f",
            &mut self.sensitivity,
        );
        visitor.number(
            "Stick centering",
            "How fast the stick goes back to the middle when the mouse stops. 0 leaves it \
             where it is.",
            [0.0, 6.0],
            "%.1f",
            &mut self.centering,
        );
        visitor.flag(
            "Inverted mouse",
            "Pushing the mouse away raises the nose, instead of pulling it.",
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
            "From the camera behind to the airplane.",
            [8.0, 80.0],
            "%.0f m",
            &mut self.camera_m,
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
        let ground = surface(&floor, context.map);
        let (at, yaw) = match matrix.filter(|_| !self.at_camera) {
            Some(matrix) => {
                let turned = context
                    .entity
                    .and_then(|id| context.world.world_rotation(id))
                    .unwrap_or_default();
                let nose = turned * Quat::from_rotation_y(-self.turn_deg.to_radians());
                let way = nose * Vec3::NEG_Z;
                let under = Vec2::new(matrix.w_axis.x, matrix.w_axis.z);
                let height = ground(under) + self.altitude_m;
                let at = Vec3::new(under.x, height, under.y);
                (at, way.x.atan2(-way.z))
            }
            None => (player.camera.eye, player.camera.yaw),
        };
        let tuning = Tuning {
            power: self.power,
            effects: self.effects,
            altitude: self.altitude_m,
            speed: self.speed_kmh / KMH,
        };
        let airplane = Airplane::new(at, yaw, tuning, &ground);
        let chase = Chase::new(&airplane, self.camera_m);
        self.flying = Some(Flying {
            airplane,
            chase,
            scale,
            lens: player.camera.lens,
            zoom: 0.0,
            fitted: None,
            wreck_s: 0.0,
        });
    }

    fn update(&mut self, context: &mut Context) {
        let Some(player) = &context.player else {
            return;
        };
        // While V or the middle button is held, the mouse looks around, and the stick
        // is as if the mouse were left alone.
        let looking =
            player.input.is_mouse_down(MouseButton::Middle) || player.input.is_key_down(VK_V);
        let around = looking.then_some(player.look);
        let stick = if looking { Vec2::ZERO } else { player.look };
        let controls = self.controls(player.input, stick);
        let switch = player.input.is_key_pressed(VK_C);
        let zooming = player.input.is_mouse_down(MouseButton::Right);
        let Some(flying) = &mut self.flying else {
            return;
        };
        if flying.wreck_s > 0.0 {
            // The camera stays where it was, and nothing of the airplane shows.
            flying.wreck_s -= context.seconds;
            context.shown.hidden.extend(context.entity);
            return;
        }
        let floor = Floor::new(context.map);
        let ground = surface(&floor, context.map);
        flying.chase.cockpit ^= switch;
        let worn = context.entity.and_then(|id| context.world.get::<Model>(id));
        let loaded = worn
            .and_then(|worn| worn.model)
            .and_then(|id| Some((id, context.models.stamp(id)?)));
        if flying.fitted != loaded {
            flying.fitted = loaded;
            let turn = self.turn_deg.to_radians();
            let own = loaded.and_then(|(id, _)| {
                let (min, max) = context.models.bounds(id)?;
                let fit = looks::fit([min, max], turn, flying.scale);
                obstacles::own_parts(context.models, id, fit)
            });
            flying.airplane.set_parts(own);
        }
        obstacles::near(
            context.models,
            context.forest,
            &floor,
            flying.airplane.pose().position,
            obstacles::AIRCRAFT_REACH_M,
            &mut flying.airplane.obstacles,
        );
        // A crash puts it back in the air: this is where it was.
        let before = flying.airplane.pose().position;
        if flying.airplane.update(context.seconds, controls, &ground) {
            if let Some(effect) = self.crash {
                let height = ground(Vec2::new(before.x, before.z));
                context.shown.blasts.push(Blast {
                    effect,
                    transform: Mat4::from_translation(before.with_y(before.y.max(height))),
                });
            }
            let cockpit = flying.chase.cockpit;
            flying.chase = Chase::new(&flying.airplane, self.camera_m);
            flying.chase.cockpit = cockpit;
            flying.wreck_s = WRECK_S;
            context.shown.hidden.extend(context.entity);
            // From the cockpit the camera would sit in the crash: it steps back to see it.
            if let Some(player) = context.player.as_mut().filter(|_| cockpit) {
                let mut eye = player.camera.eye - player.camera.forward() * self.camera_m;
                let under = ground(Vec2::new(eye.x, eye.z));
                eye.y = eye.y.max(under + WRECK_CLEARANCE_M);
                player.camera.eye = eye;
                player.camera.roll = 0.0;
                player.camera.look_along(before - eye);
            }
            return;
        }
        if context.show_solids {
            flying.airplane.outline(&mut context.shown.lines);
        }
        flying
            .chase
            .update(context.seconds, &flying.airplane, around);
        let target = f32::from(u8::from(zooming));
        flying.zoom += (target - flying.zoom) * (1.0 - (-12.0 * context.seconds).exp());
        let turn = self.turn_deg.to_radians();
        let eye = eye(context, flying.scale, turn).unwrap_or(PILOT_EYE);
        if let Some(player) = &mut context.player {
            flying
                .chase
                .place(player.camera, &flying.airplane, eye, &ground);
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
        show(context, flying, turn);
    }
}

/// Where the model of the entity has the eyes of its pilot, if it says it and is loaded.
fn eye(context: &Context, scale: Vec3, turn: f32) -> Option<Vec3> {
    let model = context.world.get::<Model>(context.entity?)?.model?;
    let (min, max) = context.models.bounds(model)?;
    rig::eye(
        context.models.bones(model)?,
        looks::fit([min, max], turn, scale),
    )
}

/// Brings the entity to where the airplane is, and shows the airplane: the model of the
/// entity, or boxes and cylinders if it has none.
fn show(context: &mut Context, flying: &Flying, turn: f32) {
    let body = looks::matrix(&flying.airplane);
    let worn = context.entity.and_then(|id| context.world.get::<Model>(id));
    let model = worn.and_then(|worn| Some((worn.model?, worn.cast_shadows)));
    let bounds = model.and_then(|(model, _)| context.models.bounds(model));
    if let Some(id) = context.entity {
        let fit = bounds.map(|(min, max)| looks::fit([min, max], turn, flying.scale));
        let place = body * fit.unwrap_or(Mat4::from_scale(flying.scale));
        let parent = context.world.parent_matrix(id).unwrap_or_default();
        context
            .world
            .set_transform(id, Transform::from_matrix(parent.inverse() * place));
        if let Some((model, cast_shadows)) = model {
            context.shown.hidden.push(id);
            // Even before it is there, so that it is loaded.
            context.shown.models.push(ModelInstance {
                model,
                world: place,
                cast_shadows,
                pose: fit.and_then(|fit| {
                    let bones = context.models.bones(model)?;
                    rig::pose(bones, fit, &flying.airplane)
                }),
                moving: true,
            });
        }
    }
    if bounds.is_none() {
        for (id, make) in looks::models() {
            if !context.models.knows(id) {
                context.models.add(make(id));
            }
        }
        context
            .shown
            .models
            .extend(looks::instances(&flying.airplane));
    }
}
