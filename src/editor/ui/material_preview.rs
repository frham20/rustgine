//! The preview of a material: a sphere that wears it, and the toolbar over it.

use super::{
    form::{Panel, Ui},
    orbit,
    view_panel::Pane,
};
use crate::{
    editor::{material_library::PREVIEW_SPHERE, model_view::ModelView, EditorState},
    interface::{Sketch, Texture},
    renderer::Models,
};
use glam::Vec3;

/// Draws the preview in the view of the workspace.
pub fn draw(sketch: &Sketch, state: &mut EditorState, models: &Models, pane: &mut Pane) {
    let (library, view) = (&mut state.materials, &mut state.material_view);
    let Some(area) = pane.area() else {
        return;
    };
    let Some(id) = library.selected() else {
        orbit::labels(sketch, &area, "No material is open.", "");
        return;
    };
    // The box of the sphere, which stands on the ground.
    let (min, max) = (Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 2.0, 1.0));
    view.refresh(area.pixels, sketch.seconds, *PREVIEW_SPHERE, [min, max], 1);
    let picture = Texture::Preview;
    if orbit::show(sketch, &area, pane, picture, &mut view.camera) {
        view.frame();
    }
    let bottom = if matches!(library.material(), Some(Err(_))) {
        "The material could not be loaded."
    } else if models.material_loading(id) {
        "Loading..."
    } else if !models.material_drawable(id) {
        "The material could not be loaded."
    } else {
        ""
    };
    let top = format!("{}   F frame the sphere", orbit::CONTROLS);
    orbit::labels(sketch, &area, &top, bottom);
}

/// The ground, the turntable and the framing.
pub fn toolbar(ui: &Ui, view: &mut ModelView) {
    ui.panel(Panel::ViewBar, || {
        if ui.toggle_button("Ground", view.view.ground) {
            view.view.ground = !view.view.ground;
        }
        ui.tooltip("The ground and the shadow under the sphere.");
        ui.same_line();
        if ui.toggle_button("Turntable", view.turntable) {
            view.turntable = !view.turntable;
        }
        ui.tooltip("The sphere turns on its own.");
        ui.same_line();
        if ui.button("Frame the sphere") {
            view.frame();
        }
        ui.tooltip("Back to a view of the whole sphere. F does the same over the preview.");
    });
}
