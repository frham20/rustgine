//! The logic of the Jeep: it drives the vehicle of `crate::vehicle` with the keys, keeps
//! the camera behind it, and brings the entity and its model along.

use super::{Context, GameLogic, Visitor};
use crate::{
    ecs::{component::Model, id::EntityId, transform::Transform},
    interface::{Input, VK_A, VK_D, VK_S, VK_SPACE, VK_W},
    renderer::Models,
    terrain::floor::Floor,
    vehicle::{
        chase::{Chase, DISTANCE_M},
        looks,
        rig::Rig,
        Controls, Tuning, Vehicle,
    },
};
use glam::{Vec2, Vec3};

/// Km/h for a metre per second.
const KMH: f32 = 3.6;

/// The vehicle and the camera behind it, once the game has started.
struct Driving {
    vehicle: Vehicle,
    chase: Chase,
    /// The scale of the entity in the world.
    scale: Vec3,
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
    driving: Option<Driving>,
    /// What the status bar says of the model.
    remark: Option<&'static str>,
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
            driving: None,
            remark: None,
        }
    }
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
        self.driving = Some(Driving {
            vehicle,
            chase,
            scale,
        });
    }

    fn update(&mut self, context: &mut Context) {
        let Some(Driving {
            vehicle,
            chase,
            scale,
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
        vehicle.update(context.seconds, controls, &|xz| floor.drawn(xz), water);
        if let Some(player) = &mut context.player {
            chase.update(context.seconds, player.look, vehicle);
            chase.place(player.camera, vehicle, water, |xz| floor.eye_level(xz));
        }
        self.remark = show(context, vehicle, *scale);
    }

    fn status(&self) -> Option<String> {
        let vehicle = &self.driving.as_ref()?.vehicle;
        let (speed, gear) = (vehicle.speed().abs() * KMH, vehicle.gear());
        let remark = self
            .remark
            .map_or_else(String::new, |remark| format!("{remark}   |   "));
        Some(format!(
            "{remark}{speed:.0} km/h   Gear {gear}   |   W accelerate   S brake, reverse   \
             A/D steer   Space handbrake"
        ))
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
/// entity, or the boxes and cylinders if it has none. Returns what the status bar should
/// say of the model.
fn show(context: &mut Context, vehicle: &Vehicle, scale: Vec3) -> Option<&'static str> {
    let mut remark = None;
    if let Some(id) = context.entity {
        let worn = context.world.get::<Model>(id);
        let rig = rig_of(context.models, worn, scale);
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
                return (!rig.has_wheels()).then_some(
                    "The model of the Jeep has no bones for four wheels: it moves in one \
                     piece. If its file has some, import it again",
                );
            }
            if context.models.failure(model).is_some() {
                remark = Some("The model of the Jeep could not be loaded");
            }
        }
    }
    for (id, make) in looks::models() {
        if !context.models.knows(id) {
            context.models.add(make(id));
        }
    }
    context.shown.models.extend(looks::instances(vehicle));
    remark
}
