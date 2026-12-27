//! The logic of the Huey: it flies the helicopter of `crate::helicopter` with the keys
//! and the mouse, laid out as Battlefield lays them on a PC, keeps the camera on it, and
//! brings the entity and its model along.

use super::{Context, GameLogic, Visitor};
use crate::{
    camera::Lens,
    ecs::{component::Model, id::ModelId, transform::Transform},
    helicopter::{
        chase::{Chase, DISTANCE_M, PILOT_EYE},
        looks, rig, spec, Controls, Crash, Helicopter, Start, Tuning, Under,
    },
    interface::{
        Input, MouseButton, VK_A, VK_C, VK_D, VK_DOWN, VK_LEFT, VK_RIGHT, VK_S, VK_SPACE, VK_UP,
        VK_V, VK_W,
    },
    scene::ModelInstance,
    terrain::{floor::Floor, map::TerrainMap},
};
use glam::{Mat4, Quat, Vec2, Vec3};

/// Km/h for a metre per second.
const KMH: f32 = 3.6;
/// How long the status bar says why the helicopter crashed, and that it landed hard.
const CRASH_SECONDS: f32 = 4.0;
const HARD_SECONDS: f32 = 3.0;
/// Of the transmission. The governor goes some way over 100 % for a moment, to bring the
/// rotor back to its speed after a pull of the lever.
const MOST_TORQUE: f32 = 1.25;
/// The rotor is slow under this many turns a minute, and lift runs out.
const LOW_RPM: f32 = 300.0;
/// Under this part of its weight in thrust, a teetering rotor can strike its mast.
const LOW_G: f32 = 0.4;
/// A start at the camera is this far in front of it, so that it is seen.
const AHEAD_M: f32 = 20.0;
/// A start in the air above its entity.
const ENTITY_HEIGHT_M: f32 = 50.0;
/// What the arrow keys move the stick by, in pixels of the mouse a second.
const ARROW_PIXELS: f32 = 500.0;
/// The field of view in the cockpit, and what zooming leaves of the field of view.
const COCKPIT_FOV_DEG: f32 = 72.0;
const ZOOM: f32 = 0.5;

/// The helicopter and the camera on it, once the game has started.
struct Flying {
    helicopter: Helicopter,
    chase: Chase,
    /// The scale of the entity in the world.
    scale: Vec3,
    /// The height of the skids above what is under them.
    height: f32,
    /// The lens of the camera that the game started with, and how far it is zoomed, from
    /// 0 to 1.
    lens: Lens,
    zoom: f32,
}

pub struct Huey {
    flown: bool,
    at_camera: bool,
    in_air: bool,
    mass_kg: f32,
    power: f32,
    agility: f32,
    assist: bool,
    sensitivity: f32,
    centering: f32,
    inverted: bool,
    turn_deg: f32,
    camera_m: f32,
    flying: Option<Flying>,
}

impl Default for Huey {
    fn default() -> Self {
        let tuning = Tuning::default();
        let controls = Controls::default();
        Self {
            flown: true,
            at_camera: true,
            in_air: false,
            mass_kg: tuning.mass_kg,
            power: tuning.power,
            agility: tuning.agility,
            assist: controls.assist,
            sensitivity: controls.sensitivity,
            centering: controls.centering,
            inverted: false,
            turn_deg: 180.0,
            camera_m: DISTANCE_M,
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
            collective: key(VK_W) - key(VK_S),
            pedals: key(VK_D) - key(VK_A),
            stick,
            stop: input.is_key_down(VK_SPACE),
            sensitivity: self.sensitivity,
            centering: self.centering,
            assist: self.assist,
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
            "Gross weight",
            "The helicopter, its fuel and its load. Empty it weighs about 2,360 kg, and \
             it may take off at up to 4,310 kg.",
            [2500.0, 4310.0],
            "%.0f kg",
            &mut self.mass_kg,
        );
        visitor.number(
            "Engine power",
            "A factor of the 1,400 shp of the engine.",
            [0.5, 1.5],
            "%.2f",
            &mut self.power,
        );
        visitor.number(
            "Agility",
            "How many times more easily than a real one it turns: its inertia, the delay of \
             its disc and the hold of its stabilizer bar are divided by it. At 1 it is as \
             slow to answer as a real Huey.",
            [1.0, 4.0],
            "%.1f",
            &mut self.agility,
        );
        visitor.flag(
            "Flight assist",
            "An assisting pilot works the controls: the mouse tilts the helicopter, which \
             keeps its attitude, the collective goes back to that of level flight without W \
             and S, and A and D turn. Off, the mouse and the keys are the controls \
             themselves, and the helicopter wanders as a Huey does.",
            &mut self.assist,
        );
        visitor.number(
            "Mouse sensitivity",
            "How much a movement of the mouse tilts the helicopter or moves the stick.",
            [0.2, 4.0],
            "%.2f",
            &mut self.sensitivity,
        );
        visitor.number(
            "Stick centering",
            "Without the flight assist: how fast the stick goes back to where it hovers once the \
             mouse stops. 0 leaves it where it is.",
            [0.0, 6.0],
            "%.1f",
            &mut self.centering,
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
        let tuning = Tuning {
            mass_kg: self.mass_kg,
            power: self.power,
            agility: self.agility,
        };
        let start = Start {
            at,
            yaw,
            flying: self.in_air,
        };
        let helicopter = Helicopter::new(start, tuning, &under);
        let chase = Chase::new(&helicopter, self.camera_m);
        self.flying = Some(Flying {
            helicopter,
            chase,
            scale,
            height: 0.0,
            lens: player.camera.lens,
            zoom: 0.0,
        });
    }

    fn update(&mut self, context: &mut Context) {
        let Some(player) = &context.player else {
            return;
        };
        // While V or the middle button is held, the mouse looks around, and the stick is
        // as if the mouse were left alone.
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
        if flying.helicopter.update(context.seconds, controls, &under) {
            let cockpit = flying.chase.cockpit;
            flying.chase = Chase::new(&flying.helicopter, self.camera_m);
            flying.chase.cockpit = cockpit;
        }
        let at = flying.helicopter.pose().position;
        let skids = at.y + spec::SKID_BOTTOM_Y - under(Vec2::new(at.x, at.z)).height;
        flying.height = skids.max(0.0);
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
    }

    fn status(&self) -> Option<String> {
        let flying = self.flying.as_ref()?;
        let helicopter = &flying.helicopter;
        let warning = if let Some(crash) = helicopter.crashed_within(CRASH_SECONDS) {
            match crash {
                Crash::HardLanding => "CRASHED, too hard a landing",
                Crash::RotorStrike => "CRASHED, the rotor struck the ground",
                Crash::Struck => "CRASHED, it struck the ground",
                Crash::RolledOver => "CRASHED, it rolled over",
                Crash::Water => "CRASHED into the water",
            }
        } else if helicopter.rotor_rpm() < LOW_RPM {
            "LOW ROTOR RPM, lower the collective"
        } else if helicopter.load_factor() < LOW_G && !helicopter.on_ground() && flying.height > 1.0
        {
            "LOW G, mast bumping: pull the stick back gently"
        } else if helicopter.vortex() > 0.3 {
            "VORTEX RING, lower the collective and fly forward"
        } else if helicopter.torque() > MOST_TORQUE {
            "OVERTORQUE"
        } else if helicopter.speed() > spec::MAX_SPEED_M_S {
            "OVERSPEED"
        } else if helicopter.hard_within(HARD_SECONDS) {
            "HARD LANDING"
        } else {
            ""
        };
        let warning = match warning {
            "" => String::new(),
            warning => format!("{warning}   |   "),
        };
        Some(format!(
            "{warning}Collective {:.0} %   Torque {:.0} %   Rotor {:.0} rpm   {:.0} km/h   \
             {:+.1} m/s   {:.0} m above ground   |   W/S collective   A/D pedals   \
             Mouse or arrows: pitch and roll   Space: hover   V: look   C: view   \
             Right button: zoom",
            helicopter.collective() * 100.0,
            helicopter.torque() * 100.0,
            helicopter.rotor_rpm(),
            helicopter.speed() * KMH,
            helicopter.climb(),
            flying.height,
        ))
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
