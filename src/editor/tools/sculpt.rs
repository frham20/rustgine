//! Applies the active brush to the map under the mouse, and undo and redo
//! (chantier C).

use super::{
    brush::{self, BrushTool},
    history::History,
    pick::pick,
    tree_tool,
};
use crate::editor::{EditorState, ViewState};
use crate::terrain::map::{DirtyRect, TerrainMap};
use dear_imgui_rs::{Key, Ui};
use glam::{Vec2, Vec3, Vec4};
use std::f32::consts::TAU;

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
    shortcuts(ui, state);

    let Some(view) = state.view else {
        return;
    };
    let Some(hit) = view
        .ray
        .and_then(|(origin, direction)| pick(&state.map, origin, direction))
    else {
        return;
    };
    let center = Vec2::new(hit.x, hit.z);
    if state.trees.is_active() {
        tree_tool::update(ui, state, &view, center);
        return;
    }
    if view.pressed {
        if !state.history.is_editing() {
            state.brush.target_height = hit.y;
        }
        let mut brush = state.brush;
        if ui.io().key_shift() {
            brush.tool = BrushTool::Smooth;
        }
        let area = brush::footprint(&state.map, &brush, center);
        state.history.touch(&state.map, area);
        let seconds = ui.io().delta_time().min(MAX_FRAME_SECONDS);
        let changed = brush::apply(&mut state.map, &brush, center, seconds);
        state.mark_region(changed);
    }
    let radius = brush::radius(&state.map, &state.brush);
    ring(ui, &view, &state.map, center, radius);
}

/// Draws the items of the Edit menu, while it is open.
pub fn edit_menu(ui: &Ui, state: &mut EditorState) {
    let idle = !state.history.is_editing();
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
    if io.want_text_input() || !io.key_ctrl() || state.history.is_editing() {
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
fn travel(state: &mut EditorState, step: fn(&mut History, &mut TerrainMap) -> DirtyRect) {
    let changed = step(&mut state.history, &mut state.map);
    // A step over every sample may be another map, to be loaded like a new one.
    if changed == DirtyRect::all(&state.map) {
        state.mark_replaced();
    } else {
        state.mark_region(changed);
    }
    if let Some(area) = state.history.take_tree_change() {
        state.mark_trees(area);
    }
}

/// Outlines the brush on the terrain, over the 3D view.
pub(super) fn ring(ui: &Ui, view: &ViewState, map: &TerrainMap, center: Vec2, radius: f32) {
    let segments = ((radius / map.step_m * 4.0) as usize).clamp(64, 256);
    let half = map.side_m() * 0.5;
    // Points outside the map have no terrain to lie on.
    let points: Vec<Option<Vec4>> = (0..=segments)
        .map(|i| {
            let p = center + radius * Vec2::from_angle(TAU * i as f32 / segments as f32);
            (p.abs().max_element() <= half)
                .then(|| view.view_projection * Vec3::new(p.x, map.height_at(p), p.y).extend(1.0))
        })
        .collect();
    let [left, top] = view.position;
    let [width, height] = view.size;
    let screen = |clip: Vec4| {
        [
            left + (0.5 + 0.5 * clip.x / clip.w) * width,
            top + (0.5 - 0.5 * clip.y / clip.w) * height,
        ]
    };
    let lines: Vec<_> = points
        .windows(2)
        .filter_map(|pair| in_front(pair[0]?, pair[1]?))
        .map(|(a, b)| (screen(a), screen(b)))
        .collect();
    let draw = ui.get_foreground_draw_list();
    draw.with_clip_rect(view.position, [left + width, top + height], || {
        // A dark edge keeps the ring readable on snow.
        for (color, thickness) in [([0.0, 0.0, 0.0, 0.6], 4.0), ([1.0, 1.0, 1.0, 0.95], 2.0)] {
            for &(a, b) in &lines {
                draw.add_line(a, b, color).thickness(thickness).build();
            }
        }
    });
}

/// The part of a clip-space segment that is in front of the camera.
fn in_front(a: Vec4, b: Vec4) -> Option<(Vec4, Vec4)> {
    const NEAR: f32 = 0.1;
    if a.w >= NEAR && b.w >= NEAR {
        return Some((a, b));
    }
    if a.w < NEAR && b.w < NEAR {
        return None;
    }
    let cut = a.lerp(b, (NEAR - a.w) / (b.w - a.w));
    Some(if a.w >= NEAR { (a, cut) } else { (cut, b) })
}
