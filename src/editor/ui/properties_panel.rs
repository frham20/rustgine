//! The Properties panel: what the element selected in the Scene panel is made
//! of, and the tools that edit it.

use super::{
    atmosphere_group, biome_group, biome_panel, entity_panel, generator_panel,
    panels::{infos, planting_tools, sculpt_tools, section, value_column},
    SceneItem, Shell, Workspace,
};
use crate::editor::EditorState;
use dear_imgui_rs::{StyleColor, Ui, WindowFlags, WindowKey};

/// Draws the panel window, and the progress popup of a generation, once per frame.
pub fn draw(ui: &Ui, key: &WindowKey, open: &mut bool, state: &mut EditorState, shell: &mut Shell) {
    if *open {
        ui.window(key)
            .opened(open)
            .flags(WindowFlags::NO_COLLAPSE)
            .build(|| match shell.selection {
                SceneItem::Atmosphere => atmosphere(ui, state, shell),
                SceneItem::Terrain => terrain(ui, state),
                SceneItem::Biomes => biomes(ui, state, shell),
                SceneItem::Entity => entity_panel::draw(ui, state, shell),
                SceneItem::None => nothing_selected(ui),
            });
    }
    // Even with the panel closed, a running generation blocks the editor.
    generator_panel::running_popup(ui, state);
}

/// What the panel shows when nothing is selected: a dimmed line in the middle, and
/// where to click.
fn nothing_selected(ui: &Ui) {
    let [width, height] = ui.content_region_avail();
    let title = "Nothing selected";
    let top = ui.cursor_pos()[1] + 0.35 * height;
    ui.set_cursor_pos([((width - ui.calc_text_size(title)[0]) * 0.5).max(0.0), top]);
    ui.text_disabled(title);
    let _grey = ui.push_style_color(StyleColor::Text, ui.style_color(StyleColor::TextDisabled));
    ui.text_wrapped("Click an entity in the Scene panel or in the viewport.");
}

fn atmosphere(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    let before = state.map.atmosphere;
    atmosphere_group::draw(ui, &mut shell.animation, &mut state.map.atmosphere);
    if state.map.atmosphere != before {
        state.unsaved = true;
    }
}

fn terrain(ui: &Ui, state: &mut EditorState) {
    if section(ui, "Tools", true) {
        sculpt_tools(ui, state);
    }
    if section(ui, "Generate##section", false) {
        generator_panel::settings(ui, state);
    }
    if section(ui, "Infos", true) {
        infos(ui, state);
    }
}

fn biomes(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    if section(ui, "Tools", true) {
        planting_tools(ui, state);
    }
    if section(ui, "Biome", true) {
        biome_group::draw(ui, state);
        if ui.button_with_size("Biomes workspace", [-1.0, 0.0]) {
            shell.workspace = Workspace::Biomes;
        }
        if ui.is_item_hovered() {
            ui.tooltip_text("Edit the trees and the grass of a biome on a test patch.");
        }
    }
    if section(ui, "Grass", true) {
        let before = state.map.biome.grass;
        let column = value_column(ui, &["Grass density"]);
        biome_panel::grass(ui, column, &mut state.map.biome.grass);
        if state.map.biome.grass != before {
            state.unsaved = true;
        }
    }
}
