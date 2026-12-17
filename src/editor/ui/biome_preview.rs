//! The preview of the biome editor: the scene as the renderer draws it, on the
//! test patch, seen from a camera that flies as the one over the map does.

use super::{view_panel, Shell};
use crate::editor::EditorState;
use crate::renderer::view_texture;
use dear_imgui_rs::{
    InvisibleButtonMouseButtons, InvisibleButtonOptions, MouseButton, StyleVar, Ui, WindowFlags,
    WindowHoveredFlags, WindowKey,
};
use glam::Vec2;

pub fn draw(ui: &Ui, key: &WindowKey, state: &mut EditorState, shell: &mut Shell) {
    shell.scene_size = None;
    let mut open = shell.panels.biome_preview;
    if open {
        let _padding = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        ui.window(key)
            .opened(&mut open)
            .flags(
                WindowFlags::NO_SCROLLBAR
                    | WindowFlags::NO_SCROLL_WITH_MOUSE
                    | WindowFlags::NO_COLLAPSE
                    | WindowFlags::NO_NAV_INPUTS,
            )
            .build(|| contents(ui, key, state, shell));
        shell.panels.biome_preview = open;
    }
    if shell.scene_size.is_none() {
        shell.view_input = Default::default();
    }
}

fn contents(ui: &Ui, key: &WindowKey, state: &mut EditorState, shell: &mut Shell) {
    view_panel::toolbar(ui, shell);
    // The image covers whole pixels, so that the scene is shown one to one.
    let scale = shell.scale;
    let corner = Vec2::from(ui.cursor_screen_pos());
    let available = Vec2::from(ui.content_region_avail());
    let min = (corner * scale).ceil();
    let pixels = ((corner + available) * scale).floor() - min;
    if pixels.x < 1.0 || pixels.y < 1.0 {
        return;
    }
    let (position, size) = (min / scale, pixels / scale);
    shell.scene_size = Some([pixels.x as u32, pixels.y as u32]);
    ui.with_window_draw_list(|list| {
        list.add_image(
            view_texture(),
            position.to_array(),
            (position + size).to_array(),
            [0.0, 0.0],
            [1.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
        );
    });
    ui.set_cursor_screen_pos(position.to_array());
    // Taking every button also ends text editing in another panel.
    let options = InvisibleButtonOptions::new().mouse_buttons(InvisibleButtonMouseButtons::all());
    ui.invisible_button_options("##biome_scene", size.to_array(), options);
    let mouse = Vec2::from(ui.mouse_pos());
    let over = ui
        .is_window_hovered_with_flags(WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
        && mouse.cmpge(position).all()
        && mouse.cmplt(position + size).all();
    let input = &mut shell.view_input;
    if input.flying {
        view_panel::fly(ui, shell.look, shell.scale, &mut state.biomes.camera);
    }
    let input = &mut shell.view_input;
    input.flying &= ui.is_mouse_down(MouseButton::Right);
    if !input.flying && over && ui.is_mouse_clicked(MouseButton::Right) {
        input.flying = true;
        // Keys go to the camera, not to a field that was being edited.
        ui.set_window_focus(Some(&format!(
            "{}###{}",
            key.default_title(),
            key.stable_id()
        )));
    }
}
