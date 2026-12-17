//! The bar under the menu bar, over the whole width of the window and outside
//! the dock space. It holds the Play button, and has room for more.

use super::{play, theme, Shell, Workspace};
use crate::editor::EditorState;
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
            if play_button(ui, state) {
                play::start(state, shell);
            }
            workspace_switch(ui, shell);
            if shell.workspace == Workspace::Trees {
                export_button(ui, state);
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

/// The two buttons that choose what the window is for.
fn workspace_switch(ui: &Ui, shell: &mut Shell) {
    ui.same_line();
    ui.dummy([12.0, 0.0]);
    for (workspace, name, help) in [
        (
            Workspace::Terrain,
            "Terrain",
            "Sculpt, generate and look over the map.",
        ),
        (
            Workspace::Trees,
            "Trees",
            "Make trees and see them in a preview.",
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

/// Exports the tree, as the Library window has it set.
fn export_button(ui: &Ui, state: &mut EditorState) {
    ui.same_line();
    ui.dummy([12.0, 0.0]);
    ui.same_line();
    if ui.button_with_size("Export USD", [0.0, BUTTON_SIDE]) {
        state.tree_editor.export_asked = true;
    }
    if ui.is_item_hovered() {
        ui.tooltip_text("Save the tree as a .usdz file.");
    }
}

/// The button that starts the game. Returns whether it was pressed.
fn play_button(ui: &Ui, state: &EditorState) -> bool {
    // Not while the map is being generated, since the ground is not there yet.
    let blocked = state.generation_running();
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
        if blocked {
            ui.tooltip_text("Play is not available while the map is generating.");
        } else {
            ui.tooltip_text("Play (Esc to exit)");
        }
    }
    pressed && !blocked
}
