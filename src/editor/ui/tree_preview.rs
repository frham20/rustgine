//! The preview of the tree: the picture that the renderer draws, turned with the
//! mouse, and the toolbar over it.

use super::{
    orbit::{self, button_width, toggle_button, Stage},
    panels::tooltip,
};
use crate::{
    editor::tree_editor::{Shown, TreeEditor},
    trees::view::ViewMode,
};
use dear_imgui_rs::{Ui, WindowKey};

// The width of the drop-down of the toolbar.
const LEVEL_WIDTH: f32 = 110.0;
const VIEW_MODES: [(ViewMode, &str, &str); 3] = [
    (ViewMode::Lit, "Lit", "The tree as it is lit."),
    (
        ViewMode::Wireframe,
        "Wireframe",
        "The lit tree, dimmed, under the edges of its triangles.",
    ),
    (
        ViewMode::Skeleton,
        "Skeleton",
        "The trunk and the branches as lines.",
    ),
];
const LEVELS: [(Shown, &str); 4] = [
    (Shown::Lod0, "LOD 0"),
    (Shown::Lod1, "LOD 1"),
    (Shown::Lod2, "LOD 2"),
    (Shown::Billboard, "Billboard"),
];

/// Draws the window of the preview. `scale` is the physical pixels of an
/// interface unit.
pub fn draw(ui: &Ui, key: &WindowKey, open: &mut bool, editor: &mut TreeEditor, scale: f32) {
    orbit::window(ui, key, open, || {
        let Some(stage) = Stage::new(ui, &bar_widths(ui), scale) else {
            return;
        };
        editor.refresh(stage.pixels, ui.io().delta_time());
        if stage.show(ui, "##tree_preview", &mut editor.camera) {
            editor.frame();
        }
        facts(ui, editor, &stage);
        toolbar(ui, editor, &stage);
    });
}

/// The labels of the buttons of the toolbar after the drop-down, in order.
const BAR_BUTTONS: [&str; 3] = ["Ground", "Turntable", "Frame the tree"];

/// The width of each item of the toolbar, in the order they are drawn: the modes,
/// the drop-down, the other buttons.
fn bar_widths(ui: &Ui) -> Vec<f32> {
    let modes = VIEW_MODES.iter().map(|(_, name, _)| button_width(ui, name));
    let others = BAR_BUTTONS.iter().map(|name| button_width(ui, name));
    modes
        .chain(std::iter::once(LEVEL_WIDTH))
        .chain(others)
        .collect()
}

/// The bar over the picture: how the tree is drawn, which level of detail, the
/// ground, the turntable and the framing.
fn toolbar(ui: &Ui, editor: &mut TreeEditor, stage: &Stage) {
    let mut place = stage.bar(ui);
    for (mode, name, help) in VIEW_MODES {
        place();
        if toggle_button(ui, name, editor.view.mode == mode) {
            editor.view.mode = mode;
        }
        tooltip(ui, help);
    }
    place();
    ui.set_next_item_width(LEVEL_WIDTH);
    let names = LEVELS.map(|(_, name)| name);
    let mut level = LEVELS
        .iter()
        .position(|(shown, _)| *shown == editor.shown)
        .unwrap_or(0);
    if ui.combo_simple_string("##tree_level", &mut level, &names) {
        editor.shown = LEVELS[level].0;
    }
    tooltip(ui, "The level of detail of the tree.");
    place();
    if toggle_button(ui, "Ground", editor.view.ground) {
        editor.view.ground = !editor.view.ground;
    }
    tooltip(ui, "The ground and the shadow under the tree.");
    place();
    if toggle_button(ui, "Turntable", editor.turntable) {
        editor.turntable = !editor.turntable;
    }
    tooltip(ui, "The tree turns on its own.");
    place();
    if ui.button("Frame the tree") {
        editor.frame();
    }
    tooltip(
        ui,
        "Back to a view of the whole tree. F does the same over the preview.",
    );
}

/// What the tree is made of and the controls, over the picture.
fn facts(ui: &Ui, editor: &TreeEditor, stage: &Stage) {
    let mesh = editor.mesh();
    let facts = format!(
        "{} triangles, {} needle cards   |   {:.1} m high, {:.1} m wide",
        mesh.triangle_count(),
        mesh.card_count(),
        mesh.max.y,
        mesh.crown_diameter(),
    );
    let controls = "Drag to turn, wheel to zoom, F to frame the tree";
    stage.labels(ui, controls, &facts);
}
