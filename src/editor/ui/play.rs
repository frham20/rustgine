//! Play mode: the interface stays around the view, but the game has the mouse and the
//! keys. The keys drive a Jeep, and the mouse turns the camera around it. Escape goes
//! back to the editor.

use super::{view_panel::ViewInput, Shell};
use crate::{
    camera::Lens,
    ecs::{component::Model, id::EntityId, world::World},
    editor::EditorState,
    interface::{Input, Sketch, Texture, VK_A, VK_D, VK_ESCAPE, VK_S, VK_SPACE, VK_W},
    renderer::Models,
    scene::ModelInstance,
    terrain::floor::Floor,
    vehicle::{
        chase::{Chase, DISTANCE_M},
        looks,
        rig::Rig,
        Controls, Vehicle,
    },
};
use glam::Vec2;

/// The Jeep falls from this high above the ground.
const DROP_M: f32 = 0.7;

/// The entity of this name, in any case, gives its model to the vehicle.
const PLAYER: &str = "player";

/// What plays: the vehicle, and the camera behind it.
pub struct Game {
    pub vehicle: Vehicle,
    chase: Chase,
    /// The entity called `player`, if it has a model.
    player: Option<EntityId>,
    /// What the status bar says of its model.
    pub remark: Option<&'static str>,
}

impl Game {
    /// The entity whose model is the vehicle: it is not drawn where it is.
    pub fn player(&self) -> Option<EntityId> {
        self.player
    }

    /// What the vehicle looks like in this frame: the model of the player, or the boxes
    /// and cylinders if there is none.
    pub fn models(&mut self, world: &World, models: &mut Models) -> Vec<ModelInstance> {
        self.remark = None;
        let mut shown = Vec::new();
        let worn = self.player.and_then(|id| {
            let worn = world.get::<Model>(id)?;
            Some((worn.model?, worn.cast_shadows, world.world_matrix(id)?))
        });
        if let Some((id, cast_shadows, placed)) = worn {
            let (scale, ..) = placed.to_scale_rotation_translation();
            let rig = (models.bones(id).zip(models.bounds(id)))
                .map(|(bones, (min, max))| Rig::new(bones, [min, max], scale));
            if let Some(rig) = rig {
                if !rig.has_wheels() {
                    self.remark = Some(
                        "The model of the player has no bones for four wheels: it moves in one \
                         piece. If its file has some, import it again",
                    );
                }
                return vec![rig.instance(id, cast_shadows, &self.vehicle)];
            }
            if models.failure(id).is_some() {
                self.remark = Some("The model of the player could not be loaded");
            }
            // Named here so that it is loaded.
            shown.push(ModelInstance {
                model: id,
                world: placed,
                cast_shadows,
                pose: None,
            });
        }
        for (id, make) in looks::models() {
            if !models.knows(id) {
                models.add(make(id));
            }
        }
        shown.extend(looks::instances(&self.vehicle));
        shown
    }
}

/// Enters play mode, with the Jeep in front of the place where the camera is, or where
/// the camera that is set to play from is, seeing with that camera's lens. The camera
/// comes down to it.
pub fn start(state: &EditorState, shell: &mut Shell) {
    let world = &state.entities;
    if let Some(seen) = world
        .play_camera()
        .and_then(|id| shell.camera.through(world, id))
    {
        shell.camera = seen;
    }
    shell.through = None;
    let yaw = shell.camera.yaw;
    let ahead = Vec2::new(yaw.sin(), -yaw.cos()) * DISTANCE_M;
    let at = Vec2::new(shell.camera.eye.x, shell.camera.eye.z) + ahead;
    let floor = Floor::new(&state.map);
    let vehicle = Vehicle::new(at, yaw, DROP_M, &|xz| floor.drawn(xz));
    let chase = Chase::new(&vehicle, yaw);
    let player = (world.find(PLAYER))
        .filter(|&id| world.get::<Model>(id).is_some_and(|m| m.model.is_some()));
    shell.playing = Some(Game {
        vehicle,
        chase,
        player,
        remark: None,
    });
    shell.stop_play = false;
    shell.pane.input = ViewInput::default();
}

/// Leaves play mode. The editor's camera stays where that of the game was.
pub fn stop(shell: &mut Shell) {
    shell.playing = None;
    shell.camera.lens = Lens::EDITOR;
    shell.stop_play = false;
}

/// One frame of play mode: the keys drive, the mouse turns the camera, and the scene is
/// shown in the view.
pub fn frame(sketch: &Sketch, state: &mut EditorState, shell: &mut Shell) {
    // No edit happens in the game, and no tool shows its brush.
    state.view = None;
    shell.pane.size = None;
    // Escape is only taken once the frame is over, so that the editor's own
    // frame, which comes next, does not also see it.
    if sketch.input.is_key_pressed(VK_ESCAPE) {
        shell.stop_play = true;
    }
    drive(sketch, state, shell);
    if let Some(area) = shell.pane.area() {
        shell.pane.size = Some(area.pixels);
        area.show(sketch, Texture::View);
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

fn drive(sketch: &Sketch, state: &EditorState, shell: &mut Shell) {
    let Some(Game { vehicle, chase, .. }) = shell.playing.as_mut() else {
        return;
    };
    let seconds = sketch.seconds.min(0.1);
    let map = &state.map;
    let floor = Floor::new(map);
    let ground = |xz| floor.drawn(xz);
    vehicle.update(seconds, controls(sketch.input), &ground, map.water_level);
    let look = shell.pane.look.unwrap_or(Vec2::ZERO);
    chase.update(seconds, look, vehicle);
    chase.place(&mut shell.camera, vehicle, map.water_level, |xz| {
        floor.eye_level(xz)
    });
}
