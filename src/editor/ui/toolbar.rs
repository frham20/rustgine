//! The bar under the menu bar, over the whole width of the window: Play, the choice of
//! the workspace and the tools of the entities.

use super::{
    form::{Panel, Picture, Ui},
    play, Shell, Workspace,
};
use crate::editor::{tools::transform_tool::Tool, EditorState};

pub fn draw(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    ui.panel(Panel::Toolbar, || {
        if play_button(ui, state, shell) {
            play::start(state, shell);
        }
        ui.same_line();
        ui.space();
        workspace_switch(ui, shell);
        if shell.workspace == Workspace::Scene {
            ui.same_line();
            ui.space();
            entity_tools(ui, state);
        }
    });
}

/// The buttons that choose what the window is for.
fn workspace_switch(ui: &Ui, shell: &mut Shell) {
    for (workspace, help) in [
        (
            Workspace::Scene,
            "Edit the scene: its sky, its terrain and its biomes.",
        ),
        (Workspace::Trees, "Make trees and see them in a preview."),
        (
            Workspace::Biomes,
            "Choose the trees and the grass of a map, and see them on a patch.",
        ),
        (
            Workspace::Models,
            "Import models from USD files, for the entities to show.",
        ),
    ] {
        ui.same_line();
        if ui.toggle_button(workspace.name(), shell.workspace == workspace) {
            shell.workspace = workspace;
        }
        ui.tooltip(help);
    }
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

/// The button that starts the game. Returns whether it was pressed.
fn play_button(ui: &Ui, state: &EditorState, shell: &Shell) -> bool {
    // Not while the map is being generated, since the ground is not there yet,
    // and not while the biome editor shows its patch in place of the map.
    let patch = shell.workspace == Workspace::Biomes;
    let blocked = state.generation_running() || patch;
    let pressed = {
        let _disabled = ui.disabled(blocked);
        ui.picture_button("Play", Picture::Play, false)
    };
    ui.tooltip(if patch {
        "Play walks on the map: leave the Biomes workspace first."
    } else if blocked {
        "Play is not available while the map is generating."
    } else {
        "Play (Esc to exit). Starts from the camera entity that is set to play, \
         or else from the view."
    });
    pressed && !blocked
}
