//! The preview of the effect of the Asset Library: it plays on the test patch, seen from
//! a camera that turns around it or flies.

use super::{
    camera_mode::{self, Motion},
    form::{Panel, Ui},
    orbit,
    view_panel::{self, Pane},
};
use crate::{
    editor::{effect_library::EffectLibrary, effect_view::EffectView, EditorState},
    interface::{MouseButton, Sketch, Texture},
};

/// The buttons above the preview.
pub fn toolbar(ui: &Ui, library: &EffectLibrary, view: &mut EffectView) {
    ui.panel(Panel::ViewBar, || {
        if ui.button("Restart##effect_preview") {
            view.restart();
        }
        ui.tooltip("Start the effect over.");
        ui.same_line();
        let paused = view.paused();
        if ui.toggle_button("Pause##effect_preview", paused) {
            view.set_paused(!paused);
        }
        ui.tooltip("Freeze the particles, to look at them from all around.");
        ui.same_line();
        if ui.button("Frame##effect_preview") {
            view.reset_camera(library);
        }
        ui.tooltip("Put the camera back where it sees the whole effect (Home).");
    });
}

/// Draws the preview. `ready` says whether the renderer has the patch.
pub fn draw(sketch: &Sketch, state: &mut EditorState, pane: &mut Pane, ready: bool) {
    let Some(area) = pane.area() else {
        return;
    };
    if state.effects.selected().is_none() {
        orbit::labels(sketch, &area, "No effect is open.", "");
        return;
    }
    if !ready {
        orbit::labels(sketch, &area, "Loading...", "");
        return;
    }
    let view = &mut state.effect_view;
    pane.size = Some(area.pixels);
    area.show(sketch, Texture::Patch);
    let hovered = area.contains(sketch.mouse());
    if pane.input.flying {
        view_panel::fly(sketch, pane.look, &mut view.camera);
    } else {
        let held = pane.input.orbiting;
        let wheel = if hovered || held {
            sketch.input.wheel()
        } else {
            0.0
        };
        let motion = Motion::new(sketch, pane, held, wheel);
        if let Some((camera, pivot, floor)) = view.orbit().filter(|_| !motion.is_none()) {
            camera_mode::around(camera, pivot, &motion, &area, &floor);
        }
    }
    let input = &mut pane.input;
    input.flying &= sketch.is_mouse_down(MouseButton::Right);
    input.flying |= hovered && !input.orbiting && sketch.is_mouse_clicked(MouseButton::Right);
    orbit::hold(sketch, pane, hovered);
}
