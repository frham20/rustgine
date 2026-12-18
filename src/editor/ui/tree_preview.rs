//! The preview of the tree: the picture that the renderer draws, turned with the
//! mouse, and the toolbar over it.

use super::panels::tooltip;
use crate::{
    editor::tree_editor::{Shown, TreeEditor},
    renderer::preview_texture,
    trees::view::ViewMode,
};
use dear_imgui_rs::{
    InvisibleButtonMouseButtons, InvisibleButtonOptions, Key, StyleColor, StyleVar, Ui,
    WindowFlags, WindowKey,
};
use glam::Vec2;

// Radians of turn for each pixel that the mouse drags.
const DRAG_TURN: f32 = 0.008;
// The distance of the camera that one notch of the wheel changes.
const WHEEL_ZOOM: f32 = 0.9;
const LABEL_MARGIN: f32 = 8.0;
const LABEL_PADDING: f32 = 6.0;
// The space round the buttons of the toolbar, and the width of its drop-down.
const BAR_PADDING: f32 = 6.0;
const LEVEL_WIDTH: f32 = 110.0;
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
    let across = ((corner.x + available.x) * scale).floor() - (corner.x * scale).ceil();
    // The bar is laid out for the width of the picture, which fixes its height, and
    // the picture takes what is under it.
    let (places, bar) = bar_layout(ui, &bar_widths(ui), across / scale);
    let min = (Vec2::new(corner.x, corner.y + bar) * scale).ceil();
    let pixels = Vec2::new(across, ((corner.y + available.y) * scale).floor() - min.y);
    if pixels.x < 1.0 || pixels.y < 1.0 {
        return;
    }
    let (position, size) = (min / scale, pixels / scale);
    editor.refresh([pixels.x as u32, pixels.y as u32], ui.io().delta_time());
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
    toolbar(
        ui,
        editor,
        Vec2::new(position.x, corner.y),
        size.x,
        (places, bar),
    );
}

/// The labels of the buttons of the toolbar after the drop-down, in order.
const BAR_BUTTONS: [&str; 3] = ["Ground", "Turntable", "Frame the tree"];

/// The width of each item of the toolbar, in the order they are drawn: the modes,
/// the drop-down, the other buttons.
fn bar_widths(ui: &Ui) -> Vec<f32> {
    let padding = 2.0 * ui.clone_style().frame_padding()[0];
    let button = |name: &str| ui.calc_text_size(name)[0] + padding;
    let modes = VIEW_MODES.iter().map(|(_, name, _)| button(name));
    let others = BAR_BUTTONS.iter().map(|name| button(name));
    modes
        .chain(std::iter::once(LEVEL_WIDTH))
        .chain(others)
        .collect()
}

/// Where each item goes from the corner of the bar, and the height of the bar:
/// the items fill a row of `width` and go on to the next one when they do not fit.
fn bar_layout(ui: &Ui, widths: &[f32], width: f32) -> (Vec<Vec2>, f32) {
    let spacing = ui.clone_style().item_spacing();
    let row = ui.frame_height() + spacing[1];
    let (mut x, mut y) = (BAR_PADDING, BAR_PADDING);
    let mut places = Vec::with_capacity(widths.len());
    for &item in widths {
        if x > BAR_PADDING && x + item + BAR_PADDING > width {
            (x, y) = (BAR_PADDING, y + row);
        }
        places.push(Vec2::new(x, y));
        x += item + spacing[0];
    }
    (places, y + ui.frame_height() + BAR_PADDING)
}

/// The bar over the picture: how the tree is drawn, which level of detail, the
/// ground, the turntable and the framing.
fn toolbar(
    ui: &Ui,
    editor: &mut TreeEditor,
    corner: Vec2,
    width: f32,
    (places, height): (Vec<Vec2>, f32),
) {
    ui.with_window_draw_list(|list| {
        list.add_rect(
            corner.to_array(),
            (corner + Vec2::new(width, height)).to_array(),
            ui.style_color(StyleColor::MenuBarBg),
        )
        .filled(true)
        .build();
    });
    let mut places = places.into_iter();
    let mut place =
        || ui.set_cursor_screen_pos((corner + places.next().unwrap_or_default()).to_array());
    for (mode, name, help) in VIEW_MODES {
        place();
        if toggle_button(ui, name, editor.view.mode == mode) {
            editor.view.mode = mode;
        }
        tooltip(ui, help);
    }
    place();
    ui.set_next_item_width(LEVEL_WIDTH);
    let names = LEVELS.map(|(_, name)| name);
    let mut level = LEVELS
        .iter()
        .position(|(shown, _)| *shown == editor.shown)
        .unwrap_or(0);
    if ui.combo_simple_string("##tree_level", &mut level, &names) {
        editor.shown = LEVELS[level].0;
    }
    tooltip(ui, "The level of detail of the tree.");
    place();
    if toggle_button(ui, "Ground", editor.view.ground) {
        editor.view.ground = !editor.view.ground;
    }
    tooltip(ui, "The ground and the shadow under the tree.");
    place();
    if toggle_button(ui, "Turntable", editor.turntable) {
        editor.turntable = !editor.turntable;
    }
    tooltip(ui, "The tree turns on its own.");
    place();
    if ui.button("Frame the tree") {
        editor.frame();
    }
    tooltip(
        ui,
        "Back to a view of the whole tree. F does the same over the preview.",
    );
}

/// A button that shows the accent colour while `on`; says whether it was pressed.
fn toggle_button(ui: &Ui, name: &str, on: bool) -> bool {
    let accent = ui.style_color(StyleColor::ButtonActive);
    let highlight = |slot| on.then(|| ui.push_style_color(slot, accent));
    let _button = highlight(StyleColor::Button);
    let _hovered = highlight(StyleColor::ButtonHovered);
    ui.button(name)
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
