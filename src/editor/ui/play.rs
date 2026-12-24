//! Play mode: the interface stays around the view, but the game has the mouse
//! and the keys. The mouse turns the camera and the camera is a person walking
//! on the terrain. Escape goes back to the editor.

use super::{view_panel::ViewInput, Shell};
use crate::{
    camera::Lens,
    editor::EditorState,
    interface::{Sketch, Texture, VK_A, VK_D, VK_ESCAPE, VK_S, VK_SPACE, VK_W},
    player::{Player, Walk},
    terrain::floor::Floor,
};
use glam::Vec2;

/// The player starts at most this high above the ground, whatever height the
/// editor's camera is at: the fall from there takes about three seconds.
const MAX_DROP_M: f32 = 50.0;

/// Enters play mode, with the player standing where the camera is, or where the
/// camera that is set to play from is, seeing with that camera's lens.
pub fn start(state: &EditorState, shell: &mut Shell) {
    let world = &state.entities;
    if let Some(seen) = world
        .play_camera()
        .and_then(|id| shell.camera.through(world, id))
    {
        shell.camera = seen;
    }
    shell.through = None;
    let floor = Floor::new(&state.map);
    shell.playing = Some(Player::new(shell.camera.eye, &floor, MAX_DROP_M));
    shell.stop_play = false;
    shell.pane.input = ViewInput::default();
}

/// Leaves play mode. The editor's camera stays where the player's eyes are,
/// and looks where the player looked.
pub fn stop(shell: &mut Shell) {
    if let Some(player) = shell.playing.take() {
        shell.camera.eye = player.latest_eye();
    }
    shell.camera.lens = Lens::EDITOR;
    shell.stop_play = false;
}

/// One frame of play mode: the keys and the mouse move the player, and the
/// scene is shown in the view.
pub fn frame(sketch: &Sketch, state: &mut EditorState, shell: &mut Shell) {
    // No edit happens in the game, and no tool shows its brush.
    state.view = None;
    shell.pane.size = None;
    // Escape is only taken once the frame is over, so that the editor's own
    // frame, which comes next, does not also see it.
    if sketch.input.is_key_pressed(VK_ESCAPE) {
        shell.stop_play = true;
    }
    walk(sketch, state, shell);
    if let Some(area) = shell.pane.area() {
        shell.pane.size = Some(area.pixels);
        area.show(sketch, Texture::View);
    }
}

fn walk(sketch: &Sketch, state: &EditorState, shell: &mut Shell) {
    let input = sketch.input;
    let seconds = sketch.seconds.min(0.1);
    // The mouse turns the head, in pixels as in the editor's mouse look.
    let look = shell.pane.look.unwrap_or(Vec2::ZERO);
    shell.camera.update(Vec2::ZERO, look, 0.0, false);
    let key = |key| f32::from(u8::from(input.is_key_down(key)));
    let walk = Walk {
        movement: Vec2::new(key(VK_D) - key(VK_A), key(VK_W) - key(VK_S)),
        run: input.shift(),
        jump: input.is_key_pressed(VK_SPACE),
    };
    let floor = Floor::new(&state.map);
    let yaw = shell.camera.yaw;
    if let Some(player) = shell.playing.as_mut() {
        player.update(seconds, yaw, walk, &state.map, &floor);
        shell.camera.eye = player.eye();
    }
}
