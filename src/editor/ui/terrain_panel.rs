//! The Terrain panel: the tools, the generation and the facts of the map,
//! as four collapsible groups of one dockable window.

use super::{
    biome_group, generator_panel,
    panels::{infos, section, tools},
};
use crate::editor::EditorState;
use dear_imgui_rs::{Ui, WindowFlags, WindowKey};

/// Draws the panel window and the progress popup of a generation, once per frame.
pub fn draw(ui: &Ui, key: &WindowKey, open: &mut bool, state: &mut EditorState) {
    if *open {
        ui.window(key)
            .opened(open)
            .flags(WindowFlags::NO_COLLAPSE)
            .build(|| {
                if section(ui, "Tools", true) {
                    tools(ui, state);
                }
                if section(ui, "Biome", true) {
                    biome_group::draw(ui, state);
                }
                if section(ui, "Generate##section", false) {
                    generator_panel::settings(ui, state);
                }
                if section(ui, "Infos", true) {
                    infos(ui, state);
                }
            });
    }
    // Even with the panel closed, a running generation blocks the editor.
    generator_panel::running_popup(ui, state);
}
