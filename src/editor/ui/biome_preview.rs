//! The preview of the biome editor: the scene as the renderer draws it, on the
//! test patch, seen from a camera that flies as the one over the map does.

use super::{
    view_panel::{self, Area},
    Shell,
};
use crate::{
    editor::EditorState,
    interface::{MouseButton, Sketch, Texture},
};

pub fn draw(sketch: &Sketch, state: &mut EditorState, shell: &mut Shell) {
    view_panel::cycle_mode(sketch, shell);
    let Some(area) = Area::of(shell) else {
        return;
    };
    shell.scene_size = Some(area.pixels);
    area.show(sketch, Texture::View);
    let input = &mut shell.view_input;
    if input.flying {
        view_panel::fly(sketch, shell.look, &mut state.biomes.camera);
    }
    input.flying &= sketch.is_mouse_down(MouseButton::Right);
    input.flying |= area.contains(sketch.mouse()) && sketch.is_mouse_clicked(MouseButton::Right);
}
