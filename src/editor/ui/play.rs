//! Play mode: the interface stays around the view, but the game has the mouse and the
//! keys. The keys drive a Jeep, and the mouse turns the camera around it. Escape goes
//! back to the editor.

use super::{view_panel::ViewInput, Shell};
use crate::{
    camera::Lens,
    editor::EditorState,
    interface::{Input, Sketch, Texture, VK_A, VK_D, VK_ESCAPE, VK_S, VK_SPACE, VK_W},
    terrain::floor::Floor,
    vehicle::{
        chase::{Chase, DISTANCE_M},
        Controls, Vehicle,
    },
};
use glam::Vec2;

/// The Jeep falls from this high above the ground.
const DROP_M: f32 = 0.7;

/// What plays: the vehicle, and the camera behind it.
pub struct Game {
    pub vehicle: Vehicle,
    chase: Chase,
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
    shell.playing = Some(Game { vehicle, chase });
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
    let Some(Game { vehicle, chase }) = shell.playing.as_mut() else {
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
