//! The preview of the tree: the picture that the renderer draws, turned with the
//! mouse.

use crate::{editor::tree_editor::TreeEditor, renderer::preview_texture};
use dear_imgui_rs::{
    InvisibleButtonMouseButtons, InvisibleButtonOptions, Key, StyleVar, Ui, WindowFlags, WindowKey,
};
use glam::Vec2;

// Radians of turn for each pixel that the mouse drags.
const DRAG_TURN: f32 = 0.008;
// The distance of the camera that one notch of the wheel changes.
const WHEEL_ZOOM: f32 = 0.9;
const LABEL_MARGIN: f32 = 8.0;
const LABEL_PADDING: f32 = 6.0;

/// Draws the window of the preview. `scale` is the physical pixels of an
/// interface unit.
pub fn draw(ui: &Ui, key: &WindowKey, open: &mut bool, editor: &mut TreeEditor, scale: f32) {
    if !*open {
        return;
    }
    let _padding = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
    ui.window(key)
        .opened(open)
        .flags(
            WindowFlags::NO_SCROLLBAR
                | WindowFlags::NO_SCROLL_WITH_MOUSE
                | WindowFlags::NO_COLLAPSE
                | WindowFlags::NO_NAV_INPUTS,
        )
        .build(|| contents(ui, editor, scale));
}

fn contents(ui: &Ui, editor: &mut TreeEditor, scale: f32) {
    // The image covers whole pixels, so that it is shown one to one.
    let corner = Vec2::from(ui.cursor_screen_pos());
    let available = Vec2::from(ui.content_region_avail());
    let min = (corner * scale).ceil();
    let pixels = ((corner + available) * scale).floor() - min;
    if pixels.x < 1.0 || pixels.y < 1.0 {
        return;
    }
    let (position, size) = (min / scale, pixels / scale);
    editor.update(ui.io().delta_time());
    editor.show_preview([pixels.x as u32, pixels.y as u32]);
    ui.with_window_draw_list(|list| {
        list.add_image(
            preview_texture(),
            position.to_array(),
            (position + size).to_array(),
            [0.0, 0.0],
            [1.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
        );
    });
    ui.set_cursor_screen_pos(position.to_array());
    let options = InvisibleButtonOptions::new().mouse_buttons(InvisibleButtonMouseButtons::all());
    ui.invisible_button_options("##tree_preview", size.to_array(), options);
    let hovered = ui.is_item_hovered();
    if ui.is_item_active() {
        let [dx, dy] = ui.io().mouse_delta();
        editor.camera.turn(-dx * DRAG_TURN, dy * DRAG_TURN);
    }
    if hovered {
        let wheel = ui.io().mouse_wheel();
        if wheel != 0.0 {
            editor.camera.zoom(WHEEL_ZOOM.powf(wheel));
        }
        if !ui.io().want_text_input() && ui.is_key_pressed(Key::F) {
            editor.frame();
        }
    }
    facts(ui, editor, position, size);
}

/// Two labels over the picture: what the tree is made of, and the controls.
fn facts(ui: &Ui, editor: &TreeEditor, position: Vec2, size: Vec2) {
    let mesh = editor.mesh();
    let facts = format!(
        "{} triangles, {} needle cards   |   {:.1} m high, {:.1} m wide",
        mesh.triangle_count(),
        mesh.card_count(),
        mesh.max.y,
        mesh.crown_diameter(),
    );
    let controls = "Drag to turn, wheel to zoom, F to frame the tree";
    let height = ui.text_line_height() + 2.0 * LABEL_PADDING;
    let lines = [
        (controls.to_string(), LABEL_MARGIN),
        (facts, size.y - height - LABEL_MARGIN),
    ];
    ui.with_window_draw_list(|list| {
        for (line, y) in lines {
            let width = ui.calc_text_size(&line)[0] + 2.0 * LABEL_PADDING;
            let top_left = [position.x + LABEL_MARGIN, position.y + y];
            list.add_rect(
                top_left,
                [top_left[0] + width, top_left[1] + height],
                [0.06, 0.06, 0.07, 0.72],
            )
            .filled(true)
            .rounding(4.0)
            .build();
            list.add_text(
                [top_left[0] + LABEL_PADDING, top_left[1] + LABEL_PADDING],
                [0.86, 0.86, 0.88, 1.0],
                line,
            );
        }
    });
}
