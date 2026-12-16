//! The editor's look, close to Unreal Editor's dark theme. The demo keeps Dear
//! ImGui's default style and font.

use dear_imgui_rs::{Context, Direction, FontSource, StyleColor};
use std::{env, fs, path::PathBuf};

// In interface units, which the display scale turns into pixels. The built-in
// font is wider than Segoe UI, so it is used a little smaller.
const FONT_SIZE: f32 = 16.0;
const FALLBACK_FONT_SIZE: f32 = 14.0;

const fn gray(level: u8) -> [f32; 4] {
    rgb(level, level, level)
}

const fn rgb(r: u8, g: u8, b: u8) -> [f32; 4] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0]
}

const fn alpha([r, g, b, _]: [f32; 4], a: f32) -> [f32; 4] {
    [r, g, b, a]
}

const ACCENT: [f32; 4] = rgb(0, 112, 224);
const ACCENT_BRIGHT: [f32; 4] = rgb(38, 148, 255);
/// The colour of window chrome: menu bar, tab strips and status bar.
pub const CHROME: [f32; 4] = gray(crate::window::CAPTION_GRAY);
/// The thin lines between parts of the window.
pub const SEPARATOR: [f32; 4] = gray(52);
const PANEL: [f32; 4] = gray(36);
const FIELD: [f32; 4] = gray(15);
const CONTROL: [f32; 4] = gray(56);
const CONTROL_HOVERED: [f32; 4] = gray(76);

/// Applies the theme and loads the font. Call before the first frame.
pub fn apply(context: &mut Context) {
    let font_size = load_font(context);
    let style = context.style_mut();
    style.set_font_size_base(font_size);

    style.set_window_padding([10.0, 10.0]);
    style.set_frame_padding([8.0, 4.0]);
    style.set_item_spacing([8.0, 6.0]);
    style.set_item_inner_spacing([6.0, 4.0]);
    style.set_window_rounding(0.0);
    style.set_child_rounding(3.0);
    style.set_frame_rounding(4.0);
    style.set_popup_rounding(4.0);
    style.set_grab_rounding(3.0);
    style.set_tab_rounding(4.0);
    style.set_scrollbar_rounding(6.0);
    style.set_scrollbar_size(12.0);
    style.set_grab_min_size(10.0);
    style.set_window_border_size(1.0);
    style.set_frame_border_size(1.0);
    style.set_popup_border_size(1.0);
    style.set_tab_bar_overline_size(2.0);
    style.set_docking_separator_size(3.0);
    // Each tab closes itself, and the View menu brings it back.
    style.set_window_menu_button_position(Direction::None);
    style.set_docking_node_has_close_button(false);

    for (slot, color) in [
        (StyleColor::Text, gray(208)),
        (StyleColor::TextDisabled, gray(128)),
        (StyleColor::WindowBg, PANEL),
        (StyleColor::ChildBg, alpha(PANEL, 0.0)),
        (StyleColor::PopupBg, gray(26)),
        (StyleColor::Border, SEPARATOR),
        (StyleColor::BorderShadow, alpha(FIELD, 0.0)),
        (StyleColor::FrameBg, FIELD),
        (StyleColor::FrameBgHovered, gray(28)),
        (StyleColor::FrameBgActive, gray(34)),
        (StyleColor::TitleBg, CHROME),
        (StyleColor::TitleBgActive, CHROME),
        (StyleColor::TitleBgCollapsed, CHROME),
        (StyleColor::MenuBarBg, CHROME),
        (StyleColor::ScrollbarBg, alpha(FIELD, 0.4)),
        (StyleColor::ScrollbarGrab, CONTROL),
        (StyleColor::ScrollbarGrabHovered, CONTROL_HOVERED),
        (StyleColor::ScrollbarGrabActive, gray(96)),
        (StyleColor::CheckMark, ACCENT_BRIGHT),
        (StyleColor::CheckboxSelectedBg, FIELD),
        (StyleColor::SliderGrab, gray(98)),
        (StyleColor::SliderGrabActive, ACCENT_BRIGHT),
        (StyleColor::Button, CONTROL),
        (StyleColor::ButtonHovered, CONTROL_HOVERED),
        (StyleColor::ButtonActive, ACCENT),
        (StyleColor::Header, gray(50)),
        (StyleColor::HeaderHovered, gray(62)),
        (StyleColor::HeaderActive, ACCENT),
        (StyleColor::Separator, SEPARATOR),
        (StyleColor::SeparatorHovered, ACCENT),
        (StyleColor::SeparatorActive, ACCENT_BRIGHT),
        (StyleColor::ResizeGrip, alpha(CONTROL, 0.6)),
        (StyleColor::ResizeGripHovered, ACCENT),
        (StyleColor::ResizeGripActive, ACCENT_BRIGHT),
        (StyleColor::Tab, CHROME),
        (StyleColor::TabHovered, gray(54)),
        (StyleColor::TabSelected, PANEL),
        (StyleColor::TabSelectedOverline, ACCENT_BRIGHT),
        (StyleColor::TabDimmed, CHROME),
        (StyleColor::TabDimmedSelected, PANEL),
        (StyleColor::TabDimmedSelectedOverline, alpha(ACCENT, 0.0)),
        (StyleColor::DockingPreview, alpha(ACCENT_BRIGHT, 0.6)),
        (StyleColor::DockingEmptyBg, CHROME),
        (StyleColor::PlotHistogram, ACCENT),
        (StyleColor::PlotHistogramHovered, ACCENT_BRIGHT),
        (StyleColor::TextSelectedBg, alpha(ACCENT, 0.6)),
        (StyleColor::DragDropTarget, ACCENT_BRIGHT),
        (StyleColor::NavCursor, ACCENT_BRIGHT),
    ] {
        style.set_color(slot, color);
    }
}

/// Uses Segoe UI from the Windows fonts folder, or Dear ImGui's scalable font
/// when it cannot be loaded. Returns the size to use it at.
fn load_font(context: &mut Context) -> f32 {
    let windows = env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let path = PathBuf::from(windows).join("Fonts").join("segoeui.ttf");
    let atlas = context.font_atlas();
    let loaded = fs::read(&path)
        .map_err(|error| error.to_string())
        .and_then(|data| {
            atlas
                .try_add_font(&[FontSource::ttf_bytes(&data)])
                .map_err(|error| error.to_string())
        });
    let Err(error) = loaded else {
        return FONT_SIZE;
    };
    eprintln!(
        "Cannot load {}: {error}. Using the built-in font.",
        path.display()
    );
    atlas.add_font(&[FontSource::default_vector_with_size(FALLBACK_FONT_SIZE)]);
    FALLBACK_FONT_SIZE
}
