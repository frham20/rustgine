//! Play mode: the interface stays around the view, but the game has the mouse and the
//! keys. The keys drive a Jeep, and the mouse turns the camera around it. Escape goes
//! back to the editor.

use super::{view_panel::ViewInput, Shell};
use crate::{
    camera::Lens,
    ecs::{component::Model, id::EntityId, transform::Transform, world::World},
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
use glam::{Vec2, Vec3};

/// The Jeep falls from this high above the ground.
const DROP_M: f32 = 0.7;

/// The entity of this name, in any case, is the vehicle.
const PLAYER: &str = "player";

/// The entity that the vehicle moves, with all that is under it.
struct Player {
    id: EntityId,
    /// Where it was, and goes back once the game ends.
    before: Transform,
    /// Its scale in the world.
    scale: Vec3,
}

/// What plays: the vehicle, and the camera behind it.
pub struct Game {
    pub vehicle: Vehicle,
    chase: Chase,
    player: Option<Player>,
    /// What the status bar says of the model of the player.
    pub remark: Option<&'static str>,
}

impl Game {
    /// The entity that is the vehicle: `show` gives its model.
    pub fn player(&self) -> Option<EntityId> {
        self.player.as_ref().map(|player| player.id)
    }

    /// Brings the player to where the vehicle is, and returns what the vehicle looks like:
    /// the model of the player, or the boxes and cylinders if it has none.
    pub fn show(&mut self, world: &mut World, models: &mut Models) -> Vec<ModelInstance> {
        self.remark = None;
        let mut shown = Vec::new();
        if let Some(player) = &self.player {
            let worn = world.get::<Model>(player.id);
            let worn = worn.and_then(|worn| Some((worn.model?, worn.cast_shadows)));
            let known = worn.and_then(|(id, _)| models.bones(id).zip(models.bounds(id)));
            let (bones, (min, max)) = known.unwrap_or_default();
            let rig = Rig::new(bones, [min, max], player.scale);
            let place = rig.place(&self.vehicle);
            let parent = world.parent_matrix(player.id).unwrap_or_default();
            world.set_transform(player.id, Transform::from_matrix(parent.inverse() * place));
            if let Some((id, cast_shadows)) = worn {
                // Even before it is there, so that it is loaded.
                shown.push(rig.instance(id, cast_shadows, &self.vehicle));
                if known.is_some() {
                    if !rig.has_wheels() {
                        self.remark = Some(
                            "The model of the player has no bones for four wheels: it moves in \
                             one piece. If its file has some, import it again",
                        );
                    }
                    return shown;
                }
                if models.failure(id).is_some() {
                    self.remark = Some("The model of the player could not be loaded");
                }
            }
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
pub fn start(state: &mut EditorState, shell: &mut Shell) {
    // An edit that is still open would take the moves of the player for its own.
    state.history.commit_entities(&state.entities);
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
        .filter(|&id| !world.is_folder(id))
        .and_then(|id| {
            let (scale, ..) = world.world_matrix(id)?.to_scale_rotation_translation();
            Some(Player {
                id,
                before: world.transform(id)?,
                scale,
            })
        });
    shell.playing = Some(Game {
        vehicle,
        chase,
        player,
        remark: None,
    });
    shell.stop_play = false;
    shell.pane.input = ViewInput::default();
}

/// Leaves play mode. The scene is as it was before, but the editor's camera stays where
/// that of the game was.
pub fn stop(state: &mut EditorState, shell: &mut Shell) {
    if let Some(player) = shell.playing.take().and_then(|game| game.player) {
        state.entities.set_transform(player.id, player.before);
    }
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
