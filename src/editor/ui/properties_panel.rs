//! The Properties panel: what the element selected in the Scene panel is made
//! of, and the tools that edit it.

use super::{
    atmosphere_group, biome_group, biome_panel, entity_panel,
    form::{Panel, Ui},
    generator_panel, ground_panel,
    panels::{infos, planting_tools, resolution, sculpt_tools, section, value_column},
    road_panel, SceneItem, Shell,
};
use crate::editor::EditorState;

pub fn draw(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    ui.panel(Panel::Properties, || match shell.selection {
        SceneItem::Atmosphere => atmosphere(ui, state),
        SceneItem::Terrain => terrain(ui, state),
        SceneItem::Ground => ground_panel::draw(ui, state, shell),
        SceneItem::Biomes => biomes(ui, state, shell),
        SceneItem::Roads => road_panel::draw(ui, state, shell),
        SceneItem::Entity => entity_panel::draw(ui, state, shell),
        SceneItem::None => nothing_selected(ui),
    });
}

/// What the panel shows when nothing is selected, and where to click.
fn nothing_selected(ui: &Ui) {
    ui.text_dim("Nothing selected");
    ui.text_wrapped("Click an entity in the Scene panel or in the viewport.");
}

fn atmosphere(ui: &Ui, state: &mut EditorState) {
    let before = state.map.atmosphere;
    atmosphere_group::draw(ui, &mut state.map.atmosphere);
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
    if section(ui, "Resolution", false) {
        resolution(ui, state);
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
        if ui.wide_button("Edit in the Asset Library") {
            match state.asset_of_map() {
                Ok(asset) => shell.library.show_asset(state, asset),
                Err(error) => state.files.report(error),
            }
        }
        ui.tooltip(
            "Opens the biome of this name, on a test patch, or adds this one to the library if it \
             has none.",
        );
    }
    if section(ui, "Grass", true) {
        let before = state.map.biome.grass;
        let column = value_column(ui, &["Grass density", "Atlas columns"]);
        let look = &mut state.map.biome.grass;
        biome_panel::grass(ui, column, look, state.materials.entries());
        if state.map.biome.grass != before {
            state.unsaved = true;
        }
    }
}
