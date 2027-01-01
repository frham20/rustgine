//! The preview of a model: the chosen model at one of its levels of
//! detail, and the toolbar over it.

use super::{
    form::{Panel, Ui},
    orbit,
    view_panel::Pane,
};
use crate::{
    editor::{model_library::ModelLibrary, model_view::ModelView, EditorState},
    interface::{Sketch, Texture},
    models::lods::Auto,
    renderer::Models,
    trees::view::ViewMode,
};

const VIEW_MODES: [(ViewMode, &str, &str); 2] = [
    (ViewMode::Lit, "Lit", "The model as it is lit."),
    (
        ViewMode::Wireframe,
        "Wireframe",
        "The lit model, dimmed, under the edges of its triangles.",
    ),
];

/// Draws the preview in the view of the workspace.
pub fn draw(sketch: &Sketch, state: &mut EditorState, models: &Models, pane: &mut Pane) {
    let (library, view) = (&mut state.models, &mut state.model_view);
    let Some(area) = pane.area() else {
        return;
    };
    let Some(id) = library.selected() else {
        orbit::labels(sketch, &area, "No model is open.", "");
        return;
    };
    let facts = match library.facts() {
        Some(Ok(facts)) => facts,
        // The Model panel says why.
        _ => return,
    };
    let bounds = [facts.min, facts.max];
    view.refresh(area.pixels, sketch.seconds, id, bounds, facts.levels.len());
    let picture = Texture::Preview;
    if orbit::show(sketch, &area, pane, picture, &mut view.camera) {
        view.frame();
    }
    let levels = facts.levels.len();
    let from = view.level.checked_sub(1).map(|i| facts.distances.ends_m[i]);
    let until = if view.level + 1 < levels {
        Some(facts.distances.ends_m[view.level])
    } else {
        facts.distances.hide_m
    };
    let bottom = if models.drawable(id) {
        format!(
            "LOD {}   |   {}   |   shown from {:.0} m {}",
            view.level,
            if facts.lods.get(view.level).and_then(|lod| lod.auto) == Some(Auto::Billboard) {
                "billboard".into()
            } else {
                let triangles = format!("{} triangles", facts.levels[view.level][1]);
                match facts.voxels.get(view.level) {
                    Some(&count) if count > 0 => format!("{count} voxels"),
                    _ => triangles,
                }
            },
            from.unwrap_or(0.0),
            until.map_or("on".into(), |until| format!("to {until:.0} m")),
        )
    } else if models.failure(id).is_some() {
        "The model could not be loaded.".into()
    } else {
        "Loading...".into()
    };
    let top = format!("{}   F frame the model", orbit::CONTROLS);
    orbit::labels(sketch, &area, &top, &bottom);
}

/// How the model is drawn, which level of detail, the ground, the turntable and the
/// framing.
pub fn toolbar(ui: &Ui, library: &mut ModelLibrary, view: &mut ModelView) {
    ui.panel(Panel::ViewBar, || {
        let Some(Ok(facts)) = library.facts() else {
            return;
        };
        for (mode, name, help) in VIEW_MODES {
            ui.same_line();
            if ui.toggle_button(name, view.view.mode == mode) {
                view.view.mode = mode;
            }
            ui.tooltip(help);
        }
        // Numbers alone, so that a model with all the levels it can have fits in the bar.
        ui.same_line();
        ui.text("LOD");
        for level in 0..facts.levels.len() {
            ui.same_line();
            if ui.toggle_button(&format!("{level}##preview_lod"), view.level == level) {
                view.level = level;
            }
            ui.tooltip("This level of detail, whatever the distance.");
        }
        ui.same_line();
        if ui.toggle_button("Ground", view.view.ground) {
            view.view.ground = !view.view.ground;
        }
        ui.tooltip("The ground and the shadow under the model.");
        ui.same_line();
        if ui.toggle_button("Turntable", view.turntable) {
            view.turntable = !view.turntable;
        }
        ui.tooltip("The model turns on its own.");
        ui.same_line();
        if ui.button("Frame the model") {
            view.frame();
        }
        ui.tooltip("Back to a view of the whole model. F does the same over the preview.");
    });
}
