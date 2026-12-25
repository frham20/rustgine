//! The preview of a texture: its levels as the GPU decodes them, and the toolbar over
//! them.

use super::{
    camera_mode::Motion,
    form::{Panel, Ui},
    orbit,
    view_panel::Pane,
};
use crate::{
    editor::{texture_library::TextureLibrary, texture_view::TextureView, EditorState},
    interface::{Sketch, Texture as Picture, VK_F},
    renderer::{Channels, Models},
};
use glam::Vec2;

const CONTROLS: &str = "Middle button slide   Wheel zoom   F fit";

/// Draws the preview in the view of the workspace, and follows the mouse over it.
pub fn draw(sketch: &Sketch, state: &mut EditorState, models: &Models, pane: &mut Pane) {
    let (library, view) = (&mut state.textures, &mut state.texture_view);
    let Some(area) = pane.area() else {
        return;
    };
    let Some(id) = library.selected() else {
        orbit::labels(sketch, &area, "No texture is open.", "");
        return;
    };
    let levels = match library.texture() {
        Some(Ok(texture)) => texture.levels(),
        _ => 1,
    };
    view.refresh(area.pixels, id, levels);
    area.show(sketch, Picture::Preview);
    let hovered = area.contains(sketch.mouse());
    let held = pane.input.orbiting;
    let wheel = if hovered || held {
        sketch.input.wheel()
    } else {
        0.0
    };
    let motion = Motion::new(sketch, pane, held, wheel);
    let middle = area.min + 0.5 * area.size;
    let at = if wheel != 0.0 {
        (sketch.mouse() - middle) * pane.scale
    } else {
        Vec2::ZERO
    };
    view.navigate(motion.turn + motion.slide, wheel, at);
    orbit::hold(sketch, pane, hovered);
    if hovered && sketch.is_key_pressed(VK_F) {
        view.fit();
    }
    let bottom = if matches!(library.texture(), Some(Err(_))) {
        "The texture could not be loaded."
    } else if models.texture_loading() {
        "Compressing..."
    } else {
        ""
    };
    let top = format!("{CONTROLS}{}", shown_level(library, view));
    orbit::labels(sketch, &area, &top, bottom);
}

/// The level that fills the view, for the label.
fn shown_level(library: &mut TextureLibrary, view: &TextureView) -> String {
    let (Some(level), Some(Ok(texture))) = (view.level, library.texture()) else {
        return String::new();
    };
    let [width, height] = texture.level_size(level);
    format!("   |   Mip level {level}: {width} x {height}")
}

/// Which level and which channels show.
pub fn toolbar(ui: &Ui, library: &mut TextureLibrary, view: &mut TextureView) {
    let levels = match library.texture() {
        Some(Ok(texture)) => texture.levels(),
        _ => 1,
    };
    ui.panel(Panel::ViewBar, || {
        if ui.toggle_button("All levels", view.level.is_none()) {
            view.level = match view.level {
                Some(_) => None,
                None => Some(0),
            };
            view.fit();
        }
        ui.tooltip("Every mip level side by side, each texel as large as in the others.");
        ui.same_line();
        {
            let level = view.level.unwrap_or(0);
            let _first = ui.disabled(view.level.is_none() || level == 0);
            if ui.button("Larger level") {
                view.level = Some(level.saturating_sub(1));
            }
            ui.tooltip("The mip level before this one, twice its size.");
        }
        ui.same_line();
        {
            let level = view.level.unwrap_or(0);
            let _last = ui.disabled(view.level.is_none() || level + 1 >= levels);
            if ui.button("Smaller level") {
                view.level = Some(level + 1);
            }
            ui.tooltip("The next mip level, half the size of this one.");
        }
        ui.same_line();
        let channels = [
            (Channels::All, "All##channels", "The texture as it is."),
            (Channels::Red, "R", "The red channel alone."),
            (Channels::Green, "G", "The green channel alone."),
            (Channels::Blue, "B", "The blue channel alone."),
            (Channels::Alpha, "A", "The alpha channel alone."),
        ];
        for (channels, name, help) in channels {
            if ui.toggle_button(name, view.channels == channels) {
                view.channels = channels;
            }
            ui.tooltip(help);
            ui.same_line();
        }
        if ui.button("Fit") {
            view.fit();
        }
        ui.tooltip("Back to a view of the whole texture. F does the same over the preview.");
    });
}
