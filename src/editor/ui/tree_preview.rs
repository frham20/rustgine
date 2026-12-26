//! The preview of the tree: the picture that the renderer draws, turned with the
//! mouse, and the toolbar over it.

use super::{
    form::{Panel, Ui},
    orbit,
    view_panel::Pane,
};
use crate::{
    editor::tree_editor::{Shown, TreeEditor},
    interface::Sketch,
    trees::view::ViewMode,
};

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

/// Draws the preview in the view of the workspace.
pub fn draw(sketch: &Sketch, editor: &mut TreeEditor, pane: &mut Pane) {
    let Some(area) = pane.area() else {
        return;
    };
    if editor.library.opened().is_none() {
        orbit::labels(sketch, &area, "No tree is open.", "");
        return;
    }
    editor.refresh(area.pixels, sketch.seconds);
    if orbit::show(sketch, &area, pane, &mut editor.camera) {
        editor.frame();
    }
    let mesh = editor.mesh();
    let drawn = if editor.shown == Shown::Billboard {
        "a billboard".into()
    } else {
        format!(
            "{} triangles, {} needle cards",
            mesh.triangle_count(),
            mesh.card_count()
        )
    };
    let facts = format!(
        "{drawn}   |   {:.1} m high, {:.1} m wide",
        mesh.max.y,
        mesh.crown_diameter(),
    );
    let controls = format!("{}   F frame the tree", orbit::CONTROLS);
    orbit::labels(sketch, &area, &controls, &facts);
}

/// The bar above the picture: how the tree is drawn, which level of detail, the
/// ground, the turntable and the framing.
pub fn toolbar(ui: &Ui, editor: &mut TreeEditor) {
    ui.panel(Panel::ViewBar, || {
        for (mode, name, help) in VIEW_MODES {
            ui.same_line();
            if ui.toggle_button(name, editor.view.mode == mode) {
                editor.view.mode = mode;
            }
            ui.tooltip(help);
        }
        ui.same_line();
        let names = LEVELS.map(|(_, name)| name);
        let mut level = LEVELS
            .iter()
            .position(|(shown, _)| *shown == editor.shown)
            .unwrap_or(0);
        if ui.combo("##tree_level", &mut level, &names) {
            editor.shown = LEVELS[level].0;
        }
        ui.tooltip("The level of detail of the tree.");
        ui.same_line();
        if ui.toggle_button("Ground", editor.view.ground) {
            editor.view.ground = !editor.view.ground;
        }
        ui.tooltip("The ground and the shadow under the tree.");
        ui.same_line();
        if ui.toggle_button("Turntable", editor.turntable) {
            editor.turntable = !editor.turntable;
        }
        ui.tooltip("The tree turns on its own.");
        ui.same_line();
        if ui.button("Frame the tree") {
            editor.frame();
        }
        ui.tooltip("Back to a view of the whole tree. F does the same over the preview.");
    });
}
