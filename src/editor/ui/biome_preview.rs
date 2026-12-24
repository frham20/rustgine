//! The preview of the biome editor: a scene of its own, on the test patch, seen from a
//! camera that flies as the one over the map does, or turns around the middle of the
//! patch.

use super::{
    camera_mode::{self, Motion},
    orbit,
    view_panel::{self, Pane},
};
use crate::{
    editor::biome_editor::BiomeEditor,
    interface::{MouseButton, Sketch, Texture},
    renderer::RenderMode,
};

/// Draws the preview. `ready` says whether the renderer has the patch.
pub fn draw(
    sketch: &Sketch,
    editor: &mut BiomeEditor,
    pane: &mut Pane,
    mode: &mut RenderMode,
    ready: bool,
) {
    view_panel::cycle_mode(sketch, mode);
    let Some(area) = pane.area() else {
        return;
    };
    if editor.library.opened().is_none() {
        orbit::labels(sketch, &area, "No biome is open.", "");
        return;
    }
    if !ready {
        orbit::labels(sketch, &area, "Loading...", "");
        return;
    }
    pane.size = Some(area.pixels);
    area.show(sketch, Texture::Patch);
    let hovered = area.contains(sketch.mouse());
    if pane.input.flying {
        view_panel::fly(sketch, pane.look, &mut editor.camera);
    } else {
        let held = pane.input.orbiting;
        let wheel = if hovered || held {
            sketch.input.wheel()
        } else {
            0.0
        };
        let motion = Motion::new(sketch, pane, held, wheel);
        if let Some((camera, pivot, floor)) = editor.orbit().filter(|_| !motion.is_none()) {
            camera_mode::around(camera, pivot, &motion, &area, &floor);
        }
    }
    let input = &mut pane.input;
    input.flying &= sketch.is_mouse_down(MouseButton::Right);
    input.flying |= hovered && !input.orbiting && sketch.is_mouse_clicked(MouseButton::Right);
    orbit::hold(sketch, pane, hovered);
}
