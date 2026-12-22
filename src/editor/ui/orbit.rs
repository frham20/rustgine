//! What the previews of the Trees and Models workspaces share: the picture that the
//! renderer draws, turned with the mouse, the toolbar above it and the labels over it.

use crate::{renderer::preview_texture, trees::view::OrbitCamera};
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
// The space round the buttons of the toolbar.
const BAR_PADDING: f32 = 6.0;

/// Draws a window that a preview fills to its edges.
pub fn window(ui: &Ui, key: &WindowKey, open: &mut bool, contents: impl FnOnce()) {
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
        .build(contents);
}

/// Where the picture and the toolbar of a preview are.
pub struct Stage {
    /// The size of the picture in pixels.
    pub pixels: [u32; 2],
    /// The picture, in interface units.
    position: Vec2,
    size: Vec2,
    /// The corner of the toolbar, and where each of its items goes from there.
    corner: Vec2,
    places: Vec<Vec2>,
}

impl Stage {
    /// Divides the window between a toolbar whose items have these widths and the
    /// picture under it. `scale` is the physical pixels of an interface unit. `None`
    /// if there is no room.
    pub fn new(ui: &Ui, widths: &[f32], scale: f32) -> Option<Self> {
        // The image covers whole pixels, so that it is shown one to one.
        let corner = Vec2::from(ui.cursor_screen_pos());
        let available = Vec2::from(ui.content_region_avail());
        let across = ((corner.x + available.x) * scale).floor() - (corner.x * scale).ceil();
        // The bar is laid out for the width of the picture, which fixes its height, and
        // the picture takes what is under it.
        let (places, bar) = bar_layout(ui, widths, across / scale);
        let min = (Vec2::new(corner.x, corner.y + bar) * scale).ceil();
        let pixels = Vec2::new(across, ((corner.y + available.y) * scale).floor() - min.y);
        (pixels.x >= 1.0 && pixels.y >= 1.0).then(|| Self {
            pixels: [pixels.x as u32, pixels.y as u32],
            position: min / scale,
            size: pixels / scale,
            corner: Vec2::new(min.x / scale, corner.y),
            places,
        })
    }

    /// Draws the picture, and turns the camera with the mouse. Returns whether the key
    /// that frames was pressed over it.
    pub fn show(&self, ui: &Ui, id: &str, camera: &mut OrbitCamera) -> bool {
        ui.with_window_draw_list(|list| {
            list.add_image(
                preview_texture(),
                self.position.to_array(),
                (self.position + self.size).to_array(),
                [0.0, 0.0],
                [1.0, 1.0],
                [1.0, 1.0, 1.0, 1.0],
            );
        });
        ui.set_cursor_screen_pos(self.position.to_array());
        let options =
            InvisibleButtonOptions::new().mouse_buttons(InvisibleButtonMouseButtons::all());
        ui.invisible_button_options(id, self.size.to_array(), options);
        let hovered = ui.is_item_hovered();
        if ui.is_item_active() {
            let [dx, dy] = ui.io().mouse_delta();
            camera.turn(-dx * DRAG_TURN, dy * DRAG_TURN);
        }
        let wheel = ui.io().mouse_wheel();
        if hovered && wheel != 0.0 {
            camera.zoom(WHEEL_ZOOM.powf(wheel));
        }
        hovered && !ui.io().want_text_input() && ui.is_key_pressed(Key::F)
    }

    /// Draws the back of the toolbar. Each call of what it returns puts the cursor where
    /// the next item goes.
    pub fn bar<'a>(&'a self, ui: &'a Ui) -> impl FnMut() + 'a {
        let height = self.position.y - self.corner.y;
        ui.with_window_draw_list(|list| {
            list.add_rect(
                self.corner.to_array(),
                (self.corner + Vec2::new(self.size.x, height)).to_array(),
                ui.style_color(StyleColor::MenuBarBg),
            )
            .filled(true)
            .build();
        });
        let mut places = self.places.iter();
        move || {
            let place = places.next().copied().unwrap_or_default();
            ui.set_cursor_screen_pos((self.corner + place).to_array());
        }
    }

    /// A line over the top of the picture, and one over its bottom.
    pub fn labels(&self, ui: &Ui, top: &str, bottom: &str) {
        let height = ui.text_line_height() + 2.0 * LABEL_PADDING;
        let lines = [
            (top, LABEL_MARGIN),
            (bottom, self.size.y - height - LABEL_MARGIN),
        ];
        ui.with_window_draw_list(|list| {
            for (line, y) in lines {
                let width = ui.calc_text_size(line)[0] + 2.0 * LABEL_PADDING;
                let top_left = [self.position.x + LABEL_MARGIN, self.position.y + y];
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
}

/// The width of a button of the toolbar.
pub fn button_width(ui: &Ui, name: &str) -> f32 {
    ui.calc_text_size(name)[0] + 2.0 * ui.clone_style().frame_padding()[0]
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

/// A button that shows the accent colour while `on`; says whether it was pressed.
pub fn toggle_button(ui: &Ui, name: &str, on: bool) -> bool {
    let accent = ui.style_color(StyleColor::ButtonActive);
    let highlight = |slot| on.then(|| ui.push_style_color(slot, accent));
    let _button = highlight(StyleColor::Button);
    let _hovered = highlight(StyleColor::ButtonHovered);
    ui.button(name)
}
