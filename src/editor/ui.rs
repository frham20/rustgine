//! The window layout: menu bar, dock space and status bar.

use super::{file_menu, generator_panel, sculpt, EditorState};
use dear_imgui_rs::{Condition, StyleVar, Ui, WindowFlags};

pub fn draw(ui: &Ui, state: &mut EditorState) {
    menu_bar(ui, state);
    dock_space(ui, state);
    generator_panel::draw(ui, state);
    file_menu::draw(ui, state);
    // After the panels, so that it sees the view of this frame.
    sculpt::update(ui, state);
}

fn menu_bar(ui: &Ui, state: &mut EditorState) {
    let Some(_bar) = ui.begin_main_menu_bar() else {
        return;
    };
    if let Some(_menu) = ui.begin_menu("File") {
        file_menu::items(ui, state);
    }
    if let Some(_menu) = ui.begin_menu("Edit") {
        sculpt::edit_menu(ui, state);
    }
    if let Some(_menu) = ui.begin_menu("View") {}
}

/// Fills the area under the menu bar with the dock space, and keeps one line at
/// the bottom for the status bar.
fn dock_space(ui: &Ui, state: &EditorState) {
    let viewport = ui.main_viewport();
    let (position, size) = (viewport.work_pos(), viewport.work_size());
    let _padding = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
    let _rounding = ui.push_style_var(StyleVar::WindowRounding(0.0));
    let _border = ui.push_style_var(StyleVar::WindowBorderSize(0.0));
    let _spacing = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
    ui.window("##EditorHost")
        .position(position, Condition::Always)
        .size(size, Condition::Always)
        .flags(
            WindowFlags::NO_DECORATION
                | WindowFlags::NO_MOVE
                | WindowFlags::NO_DOCKING
                | WindowFlags::NO_SAVED_SETTINGS
                | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS
                | WindowFlags::NO_NAV_FOCUS,
        )
        .build(|| {
            let [width, height] = ui.content_region_avail();
            ui.dockspace()
                .root_id(ui.get_id("EditorDockSpace"))
                .current_window([width, (height - ui.frame_height()).max(1.0)])
                .build()
                .expect("docking is enabled and the root ID is not zero");
            ui.dummy([8.0, 0.0]);
            ui.same_line();
            ui.align_text_to_frame_padding();
            status_bar(ui, state);
        });
}

fn status_bar(ui: &Ui, state: &EditorState) {
    let map = &state.map;
    let side_km = map.side_m() / 1000.0;
    ui.text(format!(
        "Map {side_km:.2} x {side_km:.2} km   |   {samples} x {samples} samples   |   {step:.2} m spacing",
        samples = map.samples(),
        step = map.step_m,
    ));
}
