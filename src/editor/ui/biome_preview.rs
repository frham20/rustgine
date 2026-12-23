//! The preview of the biome editor: a scene of its own, on the test patch, seen from a
//! camera that flies as the one over the map does.

use super::{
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
    let input = &mut pane.input;
    if input.flying {
        view_panel::fly(sketch, pane.look, &mut editor.camera);
    }
    input.flying &= sketch.is_mouse_down(MouseButton::Right);
    input.flying |= area.contains(sketch.mouse()) && sketch.is_mouse_clicked(MouseButton::Right);
}
