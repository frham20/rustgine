//! The bar under the menu bar, over the whole width of the window: Play, the other
//! windows of the editor and the tools of the entities.

use super::{
    form::{Panel, Picture, Ui},
    play, Shell,
};
use crate::editor::{tools::transform_tool::Tool, EditorState};

pub fn draw(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    ui.panel(Panel::Toolbar, || {
        let playing = shell.playing.is_some();
        // The second press of a double click comes once the game plays.
        if play_button(ui, state, playing) && !playing {
            play::start(state, shell);
        }
        ui.same_line();
        ui.space();
        ui.same_line();
        if ui.button("Asset Library") {
            shell.library.show();
        }
        ui.tooltip(
            "The window of the biomes, the models, the materials and the textures, to edit \
             them and to drag them into the scene.",
        );
        ui.same_line();
        if ui.button("Tree Editor") {
            shell.tree_editor.show();
        }
        ui.tooltip("The window of the trees and the shrubs, to grow them and to export them.");
        ui.same_line();
        if ui.button("Profiler") {
            shell.profiler_requests += 1;
        }
        ui.tooltip(
            "What the frames spend on the GPU, the CPU and the memory, in a window of its own.",
        );
        ui.same_line();
        ui.space();
        entity_tools(ui, state);
    });
}

/// The tools that select, move, turn and scale entities, and what they work in.
fn entity_tools(ui: &Ui, state: &mut EditorState) {
    for tool in Tool::ALL {
        ui.same_line();
        let active = state.transform.tool == Some(tool);
        let picture = match tool {
            Tool::Select => Picture::Select,
            Tool::Move => Picture::Move,
            Tool::Rotate => Picture::Rotate,
            Tool::Scale => Picture::Scale,
        };
        if ui.picture_button(tool.name(), picture, active) {
            state.use_transform_tool((!active).then_some(tool));
        }
        let what = if tool == Tool::Select {
            "Click an entity's symbol in the view to select it, and anywhere else to select nothing"
                .to_owned()
        } else {
            format!("{} the selected entity", tool.name())
        };
        ui.tooltip(format!(
            "{what} ({}). Click again, or Esc, to put the tool down.",
            tool.letter()
        ));
    }
    ui.same_line();
    let space = if state.transform.local {
        "Local##space"
    } else {
        "World##space"
    };
    if ui.button(space) {
        state.transform.local = !state.transform.local;
    }
    ui.tooltip(
        "The axes of the handles: those of the world, or those of the entity. \
         Scale always follows the entity.",
    );
    ui.same_line();
    if ui.toggle_button("Snap", state.transform.snap) {
        state.transform.snap = !state.transform.snap;
    }
    ui.tooltip("Move by 1 m, turn by 15 degrees and scale by 0.1. Hold Ctrl for the same.");
}

/// The button that starts the game, lit while it plays. Returns whether it was pressed.
fn play_button(ui: &Ui, state: &EditorState, playing: bool) -> bool {
    // Not while the map is being generated, since the ground is not there yet.
    let blocked = state.generation_running();
    let pressed = {
        let _disabled = ui.disabled(blocked);
        ui.picture_button("Play", Picture::Play, playing)
    };
    ui.tooltip(if blocked {
        "Play is not available while the map is generating."
    } else {
        "Play (Esc to exit). Starts from the camera entity that is set to play, \
         or else from the view."
    });
    pressed && !blocked
}
