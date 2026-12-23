//! Applies the active brush to the map under the mouse, and undo and redo.

use super::{
    brush::{self, BrushTool},
    gizmo,
    history::History,
    pick::pick,
    tree_tool,
};
use crate::terrain::map::{DirtyRect, TerrainMap};
use crate::{ecs::world::World, editor::EditorState};
use dear_imgui_rs::{Key, PopupQueryFlags, Ui};
use glam::Vec2;

/// The longest time that one frame applies, so that a stall does not leave a
/// spike in the terrain.
const MAX_FRAME_SECONDS: f32 = 0.1;

/// Runs once per frame, after the panels.
pub fn update(ui: &Ui, state: &mut EditorState) {
    // A stroke lasts from the first edit until the button is released. The
    // history has an open edit for exactly that long.
    let held = state.view.is_some_and(|view| view.pressed);
    if !held && state.history.is_editing() {
        tree_tool::finish_stroke(state);
        state.history.commit(&state.map);
    }
    // An edit of the entities lasts as long as a field is being dragged or
    // typed in, or a handle of the view is held: while an item is active.
    if !ui.is_any_item_active() {
        state.history.commit_entities(&state.entities);
    }
    shortcuts(ui, state);

    let Some(view) = state.view else {
        return;
    };
    if !state.tool_active() {
        return;
    }
    let Some(hit) = view
        .ray
        .and_then(|(origin, direction)| pick(&state.map, origin, direction, view.curve))
    else {
        return;
    };
    let center = Vec2::new(hit.x, hit.z);
    if state.trees.is_active() {
        tree_tool::update(ui, state, &view, center);
        return;
    }
    if view.pressed && !state.history.is_editing() {
        state.brush.target_height = hit.y;
    }
    let mut brush = state.brush;
    if ui.io().key_shift() {
        brush.tool = BrushTool::Smooth;
    }
    if view.pressed {
        let area = brush::footprint(&state.map, &brush, center);
        state.history.touch(&state.map, area);
        let seconds = ui.io().delta_time().min(MAX_FRAME_SECONDS);
        let changed = brush::apply(&mut state.map, &brush, center, seconds);
        state.mark_region(changed);
    }
    // Flatten works toward the height where the stroke began, and before that,
    // toward the one that a click here would start with.
    let target = if view.pressed {
        brush.target_height
    } else {
        hit.y
    };
    gizmo::brush(ui, &view, &state.map, &brush, center, target);
}

/// Draws the items of the Edit menu, while it is open.
pub fn edit_menu(ui: &Ui, state: &mut EditorState) {
    let idle = !state.history.is_busy();
    let undo = idle && state.history.can_undo();
    if ui.menu_item_enabled_selected_with_shortcut("Undo", "Ctrl+Z", false, undo) {
        travel(state, History::undo);
    }
    let redo = idle && state.history.can_redo();
    if ui.menu_item_enabled_selected_with_shortcut("Redo", "Ctrl+Y", false, redo) {
        travel(state, History::redo);
    }
}

fn shortcuts(ui: &Ui, state: &mut EditorState) {
    let io = ui.io();
    // Escape puts the tool down, unless it already means something else: closing
    // a dialog, ending the edit of a field, or a stroke that is still going.
    if ui.is_key_pressed_with_repeat(Key::Escape, false)
        && state.any_tool_active()
        && !io.want_text_input()
        && !state.history.is_busy()
        && !state.view.is_some_and(|view| view.pressed)
        && !ui.is_popup_open_with_flags(
            "",
            PopupQueryFlags::ANY_POPUP_ID | PopupQueryFlags::ANY_POPUP_LEVEL,
        )
    {
        state.deselect_tool();
    }
    if io.want_text_input() || !io.key_ctrl() || state.history.is_busy() {
        return;
    }
    let shift = io.key_shift();
    if ui.is_key_pressed(Key::Z) {
        travel(state, if shift { History::redo } else { History::undo });
    } else if ui.is_key_pressed(Key::Y) {
        travel(state, History::redo);
    }
}

/// Undoes or redoes one step and asks for the map to be shown again.
pub(in crate::editor) fn travel(
    state: &mut EditorState,
    step: fn(&mut History, &mut TerrainMap, &mut World) -> DirtyRect,
) {
    let changed = step(&mut state.history, &mut state.map, &mut state.entities);
    // A step over every sample may be another map, to be loaded like a new one.
    if changed == DirtyRect::all(&state.map) {
        state.mark_replaced();
    } else {
        state.mark_region(changed);
    }
    if let Some(area) = state.history.take_tree_change() {
        state.mark_trees(area);
    }
    // The renderer follows the biome of the map by itself, every frame.
    if state.history.take_biome_change() || state.history.take_entities_change() {
        state.unsaved = true;
    }
}
