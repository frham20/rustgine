//! The bar under the menu bar, over the whole width of the window and outside
//! the dock space. It holds the Play button, and has room for more.

use super::{icons::Glyph, play, theme, Shell, Workspace};
use crate::editor::{tools::transform_tool::Tool, EditorState};
use dear_imgui_rs::{Condition, StyleColor, StyleVar, Ui, WindowFlags};

/// The height of the bar, in interface units.
pub const HEIGHT: f32 = 38.0;
const BUTTON_SIDE: f32 = 28.0;
const MARGIN: f32 = 8.0;
const PLAY_COLOR: [f32; 3] = [0.36, 0.80, 0.42];

/// Draws the bar at the top of the work area. The dock space starts `HEIGHT`
/// below.
pub fn draw(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    let viewport = ui.main_viewport();
    let (position, size) = (viewport.work_pos(), viewport.work_size());
    let _padding = ui.push_style_var(StyleVar::WindowPadding([
        MARGIN,
        (HEIGHT - BUTTON_SIDE) * 0.5,
    ]));
    let _rounding = ui.push_style_var(StyleVar::WindowRounding(0.0));
    let _border = ui.push_style_var(StyleVar::WindowBorderSize(0.0));
    let _background = ui.push_style_color(StyleColor::WindowBg, theme::CHROME);
    ui.window("##Toolbar")
        .position(position, Condition::Always)
        .size([size[0], HEIGHT], Condition::Always)
        .flags(
            WindowFlags::NO_DECORATION
                | WindowFlags::NO_MOVE
                | WindowFlags::NO_DOCKING
                | WindowFlags::NO_SAVED_SETTINGS
                | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS
                | WindowFlags::NO_NAV_FOCUS
                | WindowFlags::NO_SCROLLBAR,
        )
        .build(|| {
            if play_button(ui, state, shell) {
                play::start(state, shell);
            }
            workspace_switch(ui, shell);
            if shell.workspace == Workspace::Scene {
                entity_tools(ui, state);
            }
            // A line under the bar, like the one under the tab strips.
            ui.with_window_draw_list(|list| {
                let y = position[1] + HEIGHT - 1.0;
                list.add_line(
                    [position[0], y],
                    [position[0] + size[0], y],
                    theme::SEPARATOR,
                )
                .build();
            });
        });
}

/// The buttons that choose what the window is for.
fn workspace_switch(ui: &Ui, shell: &mut Shell) {
    ui.same_line();
    ui.dummy([12.0, 0.0]);
    for (workspace, name, help) in [
        (
            Workspace::Scene,
            "Scene",
            "Edit the scene: its sky, its terrain and its biomes.",
        ),
        (
            Workspace::Trees,
            "Trees",
            "Make trees and see them in a preview.",
        ),
        (
            Workspace::Biomes,
            "Biomes",
            "Choose the trees and the grass of a map, and see them on a patch.",
        ),
        (
            Workspace::Models,
            "Models",
            "Import models from USD files, for the entities to show.",
        ),
    ] {
        ui.same_line();
        let active = shell.workspace == workspace;
        let accent = ui.style_color(StyleColor::ButtonActive);
        let _button = active.then(|| ui.push_style_color(StyleColor::Button, accent));
        if ui.button_with_size(name, [0.0, BUTTON_SIDE]) {
            shell.workspace = workspace;
        }
        if ui.is_item_hovered() {
            ui.tooltip_text(help);
        }
    }
}

/// The tools that select, move, turn and scale entities, and what they work in.
fn entity_tools(ui: &Ui, state: &mut EditorState) {
    ui.same_line();
    ui.dummy([12.0, 0.0]);
    let accent = ui.style_color(StyleColor::ButtonActive);
    for tool in Tool::ALL {
        ui.same_line();
        let active = state.transform.tool == Some(tool);
        let pressed = {
            let _active = active.then(|| ui.push_style_color(StyleColor::Button, accent));
            ui.button_with_size(
                format!("##tool_{}", tool.name()),
                [BUTTON_SIDE, BUTTON_SIDE],
            )
        };
        let [left, top] = ui.item_rect_min();
        let center = [left + BUTTON_SIDE * 0.5, top + BUTTON_SIDE * 0.5];
        let glyph = match tool {
            Tool::Select => Glyph::Select,
            Tool::Move => Glyph::Move,
            Tool::Rotate => Glyph::Rotate,
            Tool::Scale => Glyph::Scale,
        };
        ui.with_window_draw_list(|list| {
            glyph.draw_on(list, center, BUTTON_SIDE * 0.32, [0.92, 0.92, 0.92, 1.0]);
        });
        if ui.is_item_hovered() {
            let key = format!("{:?}", tool.key());
            let what = if tool == Tool::Select {
                "Click an entity's symbol in the view to select it, and anywhere else to select nothing".to_owned()
            } else {
                format!("{} the selected entity", tool.name())
            };
            ui.tooltip_text(format!(
                "{what} ({key}). Click again, or Esc, to put the tool down."
            ));
        }
        if pressed {
            state.use_transform_tool((!active).then_some(tool));
        }
    }
    ui.same_line();
    let space = if state.transform.local {
        "Local"
    } else {
        "World"
    };
    if ui.button_with_size(space, [0.0, BUTTON_SIDE]) {
        state.transform.local = !state.transform.local;
    }
    if ui.is_item_hovered() {
        ui.tooltip_text(
            "The axes of the handles: those of the world, or those of the entity. \
             Scale always follows the entity.",
        );
    }
    ui.same_line();
    let _snap = state
        .transform
        .snap
        .then(|| ui.push_style_color(StyleColor::Button, accent));
    if ui.button_with_size("Snap", [0.0, BUTTON_SIDE]) {
        state.transform.snap = !state.transform.snap;
    }
    if ui.is_item_hovered() {
        ui.tooltip_text(
            "Move by 1 m, turn by 15 degrees and scale by 0.1. Hold Ctrl for the same.",
        );
    }
}

/// The button that starts the game. Returns whether it was pressed.
fn play_button(ui: &Ui, state: &EditorState, shell: &Shell) -> bool {
    // Not while the map is being generated, since the ground is not there yet,
    // and not while the biome editor shows its patch in place of the map.
    let patch = shell.workspace == Workspace::Biomes;
    let blocked = state.generation_running() || patch;
    let pressed = {
        let _disabled = ui.begin_disabled_with_cond(blocked);
        ui.button_with_size("##play", [BUTTON_SIDE, BUTTON_SIDE])
    };
    let [left, top] = ui.item_rect_min();
    let alpha = if blocked { 0.35 } else { 1.0 };
    let color = [PLAY_COLOR[0], PLAY_COLOR[1], PLAY_COLOR[2], alpha];
    // A triangle that points right, in the middle of the button.
    let inset = BUTTON_SIDE * 0.28;
    let (a, b, c) = (
        [left + inset + 1.5, top + inset],
        [left + inset + 1.5, top + BUTTON_SIDE - inset],
        [left + BUTTON_SIDE - inset + 1.5, top + BUTTON_SIDE * 0.5],
    );
    ui.with_window_draw_list(|list| {
        list.add_triangle(a, b, c, color).filled(true).build();
    });
    if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        if patch {
            ui.tooltip_text("Play walks on the map: leave the Biomes workspace first.");
        } else if blocked {
            ui.tooltip_text("Play is not available while the map is generating.");
        } else {
            ui.tooltip_text(
                "Play (Esc to exit). Starts from the camera entity that is set to play, \
                 or else from the view.",
            );
        }
    }
    pressed && !blocked
}
