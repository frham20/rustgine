//! Applies the active brush to the map under the mouse, and undo and redo.

use super::{
    brush::{self, BrushTool},
    gizmo,
    history::History,
    paint_tool::{self, Mode},
    pick::pick,
    tree_tool,
};
use crate::terrain::map::{DirtyRect, TerrainMap};
use crate::{
    ecs::world::World,
    editor::{ui::form::Ui, EditorState},
    interface::{Sketch, VK_ESCAPE, VK_Y, VK_Z},
};
use glam::Vec2;

/// The longest time that one frame applies, so that a stall does not leave a
/// spike in the terrain.
const MAX_FRAME_SECONDS: f32 = 0.1;

/// Runs once per frame, after the panels.
pub fn update(sketch: &Sketch, state: &mut EditorState) {
    // A stroke lasts from the first edit until the button is released. The
    // history has an open edit for exactly that long.
    let held = state.view.is_some_and(|view| view.pressed);
    if !held && state.history.is_editing() {
        tree_tool::finish_stroke(state);
        state.history.commit(&state.map);
    }
    // An edit of the entities lasts as long as a field is being dragged or
    // typed in, or a handle of the view is held: while an item is active.
    if !sketch.busy {
        state.history.commit_entities(&state.entities);
        if !held {
            state.history.commit_roads(&state.map);
            state.history.commit_ground(&state.map);
        }
    }
    shortcuts(sketch, state);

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
        tree_tool::update(sketch, state, &view, center);
        return;
    }
    if state.ground.mode != Mode::Off {
        paint_tool::update(sketch, state, &view, center);
        return;
    }
    if view.pressed && !state.history.is_editing() {
        state.brush.target_height = hit.y;
    }
    let mut brush = state.brush;
    if sketch.input.shift() {
        brush.tool = BrushTool::Smooth;
    }
    if view.pressed {
        let area = brush::footprint(&state.map, &brush, center);
        state.history.touch(&state.map, area);
        let seconds = sketch.seconds.min(MAX_FRAME_SECONDS);
        let changed = (state.map).edit_natural(|map| brush::apply(map, &brush, center, seconds));
        state.mark_region(changed);
    }
    // Flatten works toward the height where the stroke began, and before that,
    // toward the one that a click here would start with.
    let target = if view.pressed {
        brush.target_height
    } else {
        hit.y
    };
    gizmo::brush(sketch, &view, &state.map, &brush, center, target);
}

/// Draws the items of the Edit menu, while it is open.
pub fn edit_menu(ui: &Ui, state: &mut EditorState) {
    let idle = !state.history.is_busy();
    let undo = idle && state.history.can_undo();
    if ui.menu_item("Undo", "Ctrl+Z", undo) {
        travel(state, History::undo);
    }
    let redo = idle && state.history.can_redo();
    if ui.menu_item("Redo", "Ctrl+Y", redo) {
        travel(state, History::redo);
    }
}

fn shortcuts(sketch: &Sketch, state: &mut EditorState) {
    let input = sketch.input;
    // Escape puts the tool down, unless it already means something else: closing
    // a dialog, ending the edit of a field, or a stroke that is still going.
    if sketch.is_key_pressed(VK_ESCAPE)
        && state.any_tool_active()
        && !state.history.is_busy()
        && !state.view.is_some_and(|view| view.pressed)
    {
        // First what the tool has begun, then the tool.
        if !state.roads.step_back() {
            state.deselect_tool();
        }
    }
    if sketch.typing || !input.ctrl() || state.history.is_busy() {
        return;
    }
    let shift = input.shift();
    if input.is_key_typed(VK_Z) {
        travel(state, if shift { History::redo } else { History::undo });
    } else if input.is_key_typed(VK_Y) {
        travel(state, History::redo);
    }
}

/// Undoes or redoes one step and asks for the map to be shown again.
pub(in crate::editor) fn travel(
    state: &mut EditorState,
    step: fn(&mut History, &mut TerrainMap, &mut World) -> DirtyRect,
) {
    let changed = step(&mut state.history, &mut state.map, &mut state.entities);
    if state.history.take_map_replaced() {
        state.mark_replaced();
    } else {
        state.mark_region(changed);
    }
    if let Some(area) = state.history.take_tree_change() {
        state.mark_trees(area);
    }
    if let Some(rect) = state.history.take_paint_change() {
        state.mark_paint(rect);
    }
    // The renderer follows the biome of the map and the layers of its ground by itself,
    // every frame.
    if state.history.take_biome_change()
        || state.history.take_entities_change()
        || state.history.take_ground_change()
    {
        state.unsaved = true;
    }
}
