//! The logic of the Jeep: it drives the vehicle of `crate::vehicle` with the keys, keeps
//! the camera behind it or in its driver's seat, and brings the entity and its model along.

use super::{
    obstacles,
    terrain_effects::{TerrainEffects, Trails},
    Context, GameLogic, Visitor,
};
use crate::{
    camera::Lens,
    collision::Obstacles,
    ecs::{
        component::Model,
        id::{EntityId, ModelId},
        transform::Transform,
    },
    interface::{Input, VK_A, VK_C, VK_D, VK_S, VK_SPACE, VK_W},
    renderer::Models,
    terrain::{floor::Floor, footing::Footing},
    vehicle::{
        chase::{Chase, DISTANCE_M, DRIVER_EYE},
        looks,
        rig::Rig,
        Controls, Tuning, Vehicle,
    },
};
use glam::{Mat4, Quat, Vec2, Vec3};

/// Trunks whose foot is this far from the middle of the Jeep can meet it, and this many
/// seconds of its speed farther.
const REACH_M: f32 = 6.0;
const AHEAD_SECONDS: f32 = 0.2;
/// The farthest that a start is moved to be clear of the rocks, and by how much at a time.
const CLEAR_M: f32 = 18.0;
const CLEAR_STEP_M: f32 = 3.0;
/// Km/h for a metre per second.
const KMH: f32 = 3.6;
/// The field of view in the cockpit.
const COCKPIT_FOV_DEG: f32 = 72.0;
/// The wheels raise dust past the first speed, and all of it at the second, in m/s.
const DUST_M_S: [f32; 2] = [1.0, 12.0];

/// The vehicle and the camera on it, once the game has started.
struct Driving {
    vehicle: Vehicle,
    chase: Chase,
    /// The scale of the entity in the world.
    scale: Vec3,
    /// The lens of the camera that the game started with.
    lens: Lens,
    /// The rig of the model that the entity wears, with that model and its load: it is
    /// made again only when they change.
    rig: Option<(Option<(ModelId, u64)>, Rig)>,
    /// The dust that the rear wheels raised of late.
    trails: Trails,
}

pub struct Jeep {
    driven: bool,
    at_camera: bool,
    drop_m: f32,
    engine: f32,
    grip: f32,
    brakes: f32,
    springs: f32,
    steer_deg: f32,
    top_kmh: f32,
    stability_control: bool,
    camera_m: f32,
    dust: TerrainEffects,
    driving: Option<Driving>,
}

impl Default for Jeep {
    fn default() -> Self {
        let tuning = Tuning::default();
        Self {
            driven: true,
            at_camera: true,
            drop_m: 0.7,
            engine: tuning.engine,
            grip: tuning.grip,
            brakes: tuning.brakes,
            springs: tuning.springs,
            steer_deg: tuning.max_steer.to_degrees().round(),
            top_kmh: (tuning.top_speed * KMH).round(),
            stability_control: tuning.stability_control,
            camera_m: DISTANCE_M,
            dust: TerrainEffects::default(),
            driving: None,
        }
    }
}

/// The place to start at: `at`, or else the nearest one found around it with no rock
/// under the Jeep, which one would throw.
fn clear_of_rocks(context: &Context, floor: &Floor, at: Vec2, yaw: f32) -> Vec2 {
    let mut obstacles = Obstacles::default();
    let middle = Vec3::new(at.x, 0.0, at.y);
    let reach = CLEAR_M + REACH_M;
    obstacles::near(
        context.models,
        context.forest,
        floor,
        middle,
        reach,
        &mut obstacles,
    );
    let rings = 0..=(CLEAR_M / CLEAR_STEP_M) as usize;
    let mut places = rings.flat_map(|ring| {
        // The middle once, then eight places around, those behind first.
        (0..if ring == 0 { 1 } else { 8 }).map(move |i| {
            let turn = yaw + std::f32::consts::PI + i as f32 * std::f32::consts::FRAC_PI_4;
            at + Vec2::new(turn.sin(), -turn.cos()) * (ring as f32 * CLEAR_STEP_M)
        })
    });
    let ground = |xz| floor.drawn(xz);
    places
        .find(|&place| Vehicle::stands_clear(&obstacles.rocks, place, yaw, &ground))
        .unwrap_or(at)
}

impl GameLogic for Jeep {
    fn params(&mut self, visitor: &mut dyn Visitor) {
        visitor.flag(
            "Driven",
            "The keys and the camera of Play go to this Jeep. Only the first such one of the \
             scene has them; the others stand with the handbrake on.",
            &mut self.driven,
        );
        visitor.flag(
            "Start at the camera",
            "A driven Jeep starts in front of the camera. Otherwise it starts where its \
             entity is, headed as its model faces.",
            &mut self.at_camera,
        );
        visitor.number(
            "Drop height",
            "How far above the ground the Jeep starts.",
            [0.0, 20.0],
            "%.1f m",
            &mut self.drop_m,
        );
        visitor.number(
            "Engine torque",
            "A factor of that of the real one.",
            [0.2, 4.0],
            "%.2f",
            &mut self.engine,
        );
        visitor.number(
            "Tire grip",
            "A factor of that of all-terrain tires on dry ground.",
            [0.2, 3.0],
            "%.2f",
            &mut self.grip,
        );
        visitor.number(
            "Brake force",
            "A factor of that of the real one.",
            [0.2, 3.0],
            "%.2f",
            &mut self.brakes,
        );
        visitor.number(
            "Spring rate",
            "A factor of that of the factory's springs.",
            [0.5, 2.5],
            "%.2f",
            &mut self.springs,
        );
        visitor.number(
            "Steering lock",
            "The farthest that the front wheels turn.",
            [10.0, 45.0],
            "%.0f deg",
            &mut self.steer_deg,
        );
        visitor.number(
            "Top speed",
            "The engine pushes no more past this speed.",
            [20.0, 300.0],
            "%.0f km/h",
            &mut self.top_kmh,
        );
        visitor.flag(
            "Stability control",
            "Brakes a wheel and lets go of the engine when the Jeep slides or leans too far.",
            &mut self.stability_control,
        );
        visitor.number(
            "Camera distance",
            "From the camera to the Jeep that it follows.",
            [3.0, 30.0],
            "%.1f m",
            &mut self.camera_m,
        );
        visitor.effect(
            "Dust",
            "Plays under the rear wheels, more as the Jeep goes faster, on the terrain types \
             that have no effect of their own, water aside. The Dust template of the Asset \
             Library is made for it.",
            &mut self.dust.any,
        );
        self.dust.own_params(
            visitor,
            "Plays under a rear wheel on this type of terrain, in place of Dust. Without one, \
             Dust plays, except on water, where nothing does.",
        );
    }

    fn plays(&self) -> bool {
        self.driven
    }

    fn start(&mut self, context: &mut Context) {
        let matrix = context.entity.and_then(|id| context.world.world_matrix(id));
        let scale = matrix.map_or(Vec3::ONE, |matrix| matrix.to_scale_rotation_translation().0);
        let camera = (context.player.as_ref())
            .filter(|_| self.at_camera || matrix.is_none())
            .map(|player| (player.camera.eye, player.camera.yaw));
        let (at, yaw) = if let Some((eye, yaw)) = camera {
            let ahead = Vec2::new(yaw.sin(), -yaw.cos()) * self.camera_m;
            (Vec2::new(eye.x, eye.z) + ahead, yaw)
        } else {
            let at = matrix.map_or(Vec3::ZERO, |matrix| matrix.w_axis.truncate());
            let way = context
                .entity
                .map_or(Vec3::NEG_Z, |id| facing(context, id, scale));
            (Vec2::new(at.x, at.z), way.x.atan2(-way.z))
        };
        let floor = Floor::new(context.map);
        let at = clear_of_rocks(context, &floor, at, yaw);
        let mut vehicle = Vehicle::new(at, yaw, self.drop_m, &|xz| floor.drawn(xz));
        vehicle.tuning = Tuning {
            engine: self.engine,
            grip: self.grip,
            brakes: self.brakes,
            springs: self.springs,
            max_steer: self.steer_deg.to_radians(),
            top_speed: self.top_kmh / KMH,
            stability_control: self.stability_control,
        };
        let chase = Chase::new(&vehicle, yaw, self.camera_m);
        let lens = (context.player.as_ref()).map_or(Lens::EDITOR, |player| player.camera.lens);
        self.driving = Some(Driving {
            vehicle,
            chase,
            scale,
            lens,
            rig: None,
            trails: Trails::default(),
        });
    }

    fn update(&mut self, context: &mut Context) {
        let Some(Driving {
            vehicle,
            chase,
            scale,
            lens,
            rig,
            trails,
        }) = &mut self.driving
        else {
            return;
        };
        let floor = Floor::new(context.map);
        let controls = context.player.as_ref().map_or(
            Controls {
                handbrake: true,
                ..Controls::default()
            },
            |player| controls(player.input),
        );
        let water = context.map.water_level;
        let at = vehicle.position();
        obstacles::near(
            context.models,
            context.forest,
            &floor,
            at,
            REACH_M + vehicle.speed().abs() * AHEAD_SECONDS,
            &mut vehicle.obstacles,
        );
        vehicle.update(context.seconds, controls, &|xz| floor.drawn(xz), water);
        if context.show_solids {
            vehicle.outline(&mut context.shown.lines);
        }
        let worn = (context.entity).and_then(|id| context.world.get::<Model>(id));
        let loaded = worn
            .and_then(|worn| worn.model)
            .and_then(|id| Some((id, context.models.stamp(id)?)));
        if rig.as_ref().is_some_and(|(of, _)| *of != loaded) {
            *rig = None;
        }
        let (_, rig) = rig.get_or_insert_with(|| {
            let rig = rig_of(context.models, worn, *scale);
            let own =
                loaded.and_then(|(id, _)| obstacles::own_parts(context.models, id, rig.fit()));
            vehicle.set_parts(own);
            (loaded, rig)
        });
        if let Some(player) = &mut context.player {
            if player.input.is_key_pressed(VK_C) {
                chase.switch();
            }
            chase.update(context.seconds, player.look, vehicle);
            let eye = rig.eye().unwrap_or(DRIVER_EYE);
            chase.place(player.camera, vehicle, eye, water, |xz| floor.eye_level(xz));
            player.camera.lens = if chase.cockpit {
                Lens {
                    fov_deg: COCKPIT_FOV_DEG,
                    ..*lens
                }
            } else {
                *lens
            };
        }
        show(context, vehicle, worn, rig);
        if !self.dust.is_none() {
            raise_dust(context, vehicle, &self.dust, trails, &|xz| floor.drawn(xz));
        }
    }
}

/// Shows where each rear tire touches the ground or the water over it the effect of the
/// type of terrain there.
fn raise_dust(
    context: &mut Context,
    vehicle: &Vehicle,
    effects: &TerrainEffects,
    trails: &mut Trails,
    ground: &impl Fn(Vec2) -> f32,
) {
    let [slow, fast] = DUST_M_S;
    let rate = ((vehicle.speed().abs() - slow) / (fast - slow)).clamp(0.0, 1.0);
    let turn = Quat::from_rotation_y(-vehicle.yaw().unwrap_or_default());
    for (spot, contact) in (0u64..).zip(vehicle.rear_contacts(ground)) {
        let met = contact.map(|at| {
            let xz = Vec2::new(at.x, at.z);
            let footing = Footing::at(context.map, context.water, xz, at.y);
            (footing.terrain, at.with_y(footing.height))
        });
        let effect = met.and_then(|(terrain, _)| effects.of(terrain, false));
        let at = met.map_or_else(|| vehicle.position(), |(_, at)| at);
        let place = Mat4::from_rotation_translation(turn, at);
        trails.show(context, spot, place, effect, rate);
    }
}

fn controls(input: &Input) -> Controls {
    let key = |key| f32::from(u8::from(input.is_key_down(key)));
    Controls {
        accelerate: input.is_key_down(VK_W),
        brake: input.is_key_down(VK_S),
        steer: key(VK_D) - key(VK_A),
        handbrake: input.is_key_down(VK_SPACE),
    }
}

/// The rig of the model of the entity, or one without bones.
fn rig_of(models: &Models, worn: Option<Model>, scale: Vec3) -> Rig {
    let known = worn
        .and_then(|worn| worn.model)
        .and_then(|id| models.bones(id).zip(models.bounds(id)));
    let (bones, (min, max)) = known.unwrap_or_default();
    Rig::new(bones, [min, max], scale)
}

/// The way that the entity faces in the world: that of the front of its model.
fn facing(context: &Context, id: EntityId, scale: Vec3) -> Vec3 {
    let front = rig_of(context.models, context.world.get::<Model>(id), scale).front();
    context.world.world_rotation(id).unwrap_or_default() * front
}

/// Brings the entity to where the vehicle is, and shows the vehicle: the model of the
/// entity, or the boxes and cylinders if it has none.
fn show(context: &mut Context, vehicle: &Vehicle, worn: Option<Model>, rig: &Rig) {
    if let Some(id) = context.entity {
        let place = rig.place(vehicle);
        let parent = context.world.parent_matrix(id).unwrap_or_default();
        context
            .world
            .set_transform(id, Transform::from_matrix(parent.inverse() * place));
        if let Some((model, cast_shadows)) =
            worn.and_then(|worn| Some((worn.model?, worn.cast_shadows)))
        {
            context.shown.hidden.push(id);
            // Even before it is there, so that it is loaded.
            context
                .shown
                .models
                .push(rig.instance(model, cast_shadows, vehicle));
            if context.models.bounds(model).is_some() {
                return;
            }
        }
    }
    for (id, make) in looks::models() {
        if !context.models.knows(id) {
            context.models.add(make(id));
        }
    }
    context.shown.models.extend(looks::instances(vehicle));
}
