//! The preview of the Models workspace: the chosen model at one of its levels of
//! detail, and the toolbar over it.

use super::{
    orbit::{self, button_width, toggle_button, Stage},
    panels::tooltip,
};
use crate::{
    editor::{model_library::ModelLibrary, model_view::ModelView},
    renderer::Models,
    trees::view::ViewMode,
};
use dear_imgui_rs::{Ui, WindowKey};

const VIEW_MODES: [(ViewMode, &str, &str); 2] = [
    (ViewMode::Lit, "Lit", "The model as it is lit."),
    (
        ViewMode::Wireframe,
        "Wireframe",
        "The lit model, dimmed, under the edges of its triangles.",
    ),
];
const LEVELS: [&str; crate::models::model::MAX_LEVELS] = ["LOD 0", "LOD 1", "LOD 2", "LOD 3"];
const GROUND: &str = "Ground";
const TURNTABLE: &str = "Turntable";
const FRAME: &str = "Frame the model";

/// Draws the window of the preview. `scale` is the physical pixels of an interface
/// unit.
pub fn draw(
    ui: &Ui,
    key: &WindowKey,
    open: &mut bool,
    library: &mut ModelLibrary,
    models: &Models,
    view: &mut ModelView,
    scale: f32,
) {
    orbit::window(ui, key, open, || {
        let Some(id) = library.selected() else {
            ui.text_disabled("  No model selected.");
            return;
        };
        let facts = match library.facts() {
            Some(Ok(facts)) => facts,
            // The Model window says why.
            _ => return,
        };
        let levels = facts.levels.len();
        let buttons = VIEW_MODES.iter().map(|(_, name, _)| *name);
        let widths: Vec<f32> = buttons
            .chain(LEVELS.into_iter().take(levels))
            .chain([GROUND, TURNTABLE, FRAME])
            .map(|name| button_width(ui, name))
            .collect();
        let Some(stage) = Stage::new(ui, &widths, scale) else {
            return;
        };
        view.refresh(stage.pixels, ui.io().delta_time(), id, facts);
        if stage.show(ui, "##model_preview", &mut view.camera) {
            view.frame();
        }
        let from = view.level.checked_sub(1).map(|i| facts.distances.ends_m[i]);
        let until = if view.level + 1 < levels {
            Some(facts.distances.ends_m[view.level])
        } else {
            facts.distances.hide_m
        };
        let bottom = if models.drawable(id) {
            format!(
                "LOD {}   |   {} triangles   |   shown from {:.0} m {}",
                view.level,
                facts.levels[view.level][1],
                from.unwrap_or(0.0),
                until.map_or("on".into(), |until| format!("to {until:.0} m")),
            )
        } else if models.failure(id).is_some() {
            "The model could not be loaded.".into()
        } else {
            "Loading...".into()
        };
        let top = "Drag to turn, wheel to zoom, F to frame the model";
        stage.labels(ui, top, &bottom);
        toolbar(ui, view, levels, &stage);
    });
}

/// How the model is drawn, which level of detail, the ground, the turntable and the
/// framing.
fn toolbar(ui: &Ui, view: &mut ModelView, levels: usize, stage: &Stage) {
    let mut place = stage.bar(ui);
    for (mode, name, help) in VIEW_MODES {
        place();
        if toggle_button(ui, name, view.view.mode == mode) {
            view.view.mode = mode;
        }
        tooltip(ui, help);
    }
    for (level, name) in LEVELS.into_iter().enumerate().take(levels) {
        place();
        if toggle_button(ui, name, view.level == level) {
            view.level = level;
        }
        tooltip(ui, "This level of detail, whatever the distance.");
    }
    place();
    if toggle_button(ui, GROUND, view.view.ground) {
        view.view.ground = !view.view.ground;
    }
    tooltip(ui, "The ground and the shadow under the model.");
    place();
    if toggle_button(ui, TURNTABLE, view.turntable) {
        view.turntable = !view.turntable;
    }
    tooltip(ui, "The model turns on its own.");
    place();
    if ui.button(FRAME) {
        view.frame();
    }
    tooltip(
        ui,
        "Back to a view of the whole model. F does the same over the preview.",
    );
}
