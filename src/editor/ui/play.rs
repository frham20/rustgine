//! Play mode: the interface stays around the view, but the game has the mouse and the
//! keys, which go to one of the logics of the scene (`crate::logic`). Escape goes back to
//! the editor.

use super::{view_panel::ViewInput, Shell};
use crate::{
    camera::Lens,
    editor::EditorState,
    interface::{Sketch, Texture, VK_ESCAPE},
    logic::{Session, Tick},
    renderer::Models,
};
use glam::Vec2;

/// Enters play mode, seeing from the camera that is set to play from, with its lens, if
/// there is one.
pub fn start(state: &mut EditorState, shell: &mut Shell) {
    // An edit that is still open would take the moves of the game for its own.
    state.history.commit_entities(&state.entities);
    let world = &state.entities;
    if let Some(seen) = world
        .play_camera()
        .and_then(|id| shell.camera.through(world, id))
    {
        shell.camera = seen;
    }
    shell.through = None;
    shell.playing = Some(Session::new(world));
    shell.effects.play_changed();
    shell.stop_play = false;
    shell.pane.input = ViewInput::default();
}

/// Leaves play mode. The scene is as it was before, but the editor's camera stays where
/// that of the game was.
pub fn stop(state: &mut EditorState, shell: &mut Shell) {
    if let Some(game) = shell.playing.take() {
        game.stop(&mut state.entities);
        shell.effects.play_changed();
    }
    shell.camera.lens = Lens::EDITOR;
    shell.camera.roll = 0.0;
    shell.camera.seated = false;
    shell.stop_play = false;
}

/// One frame of play mode: the logics run, and the scene is shown in the view.
pub fn frame(sketch: &Sketch, state: &mut EditorState, shell: &mut Shell, models: &mut Models) {
    // No edit happens in the game, and no tool shows its brush.
    state.view = None;
    shell.pane.size = None;
    // Escape is only taken once the frame is over, so that the editor's own
    // frame, which comes next, does not also see it.
    if sketch.input.is_key_pressed(VK_ESCAPE) {
        shell.stop_play = true;
    }
    if let Some(game) = &mut shell.playing {
        game.update(Tick {
            world: &mut state.entities,
            map: &state.map,
            models,
            seconds: sketch.seconds.min(0.1),
            input: sketch.input,
            look: shell.pane.look.unwrap_or(Vec2::ZERO),
            camera: &mut shell.camera,
        });
    }
    if let Some(area) = shell.pane.area() {
        shell.pane.size = Some(area.pixels);
        area.show(sketch, Texture::View);
    }
}
