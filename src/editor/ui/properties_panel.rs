//! The Properties panel: what the element selected in the Scene panel is made
//! of, and the tools that edit it.

use super::{
    atmosphere_group, entity_panel,
    form::{Panel, Ui},
    generator_panel, ground_panel,
    panels::{infos, resolution, sculpt_tools, section},
    spline_panel, SceneItem, Shell,
};
use crate::{editor::EditorState, rivers, roads};

pub fn draw(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    ui.panel(Panel::Properties, || match shell.selection {
        SceneItem::Atmosphere => atmosphere(ui, state),
        SceneItem::Terrain => terrain(ui, state),
        SceneItem::Ground => ground_panel::draw(ui, state, shell),
        SceneItem::Roads => spline_panel::draw::<roads::network::Style>(ui, state, shell),
        SceneItem::Rivers => spline_panel::draw::<rivers::network::Style>(ui, state, shell),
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
