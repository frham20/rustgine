//! The Scene panel: the elements of the scene in a tree. The one that is
//! selected is what the Properties panel shows.

use super::{SceneItem, Shell};
use crate::editor::EditorState;
use dear_imgui_rs::{TreeNodeToken, Ui, WindowFlags, WindowKey};

/// The tree of the scene: the atmosphere, and the terrain with its biomes.
pub fn draw(ui: &Ui, key: &WindowKey, open: &mut bool, state: &mut EditorState, shell: &mut Shell) {
    if !*open {
        return;
    }
    ui.window(key)
        .opened(open)
        .flags(WindowFlags::NO_COLLAPSE)
        .build(|| {
            let selected = shell.selection;
            let mut picked = None;
            let mut row =
                |item, name, help, leaf| node(ui, selected, &mut picked, item, name, help, leaf);
            drop(row(
                SceneItem::Atmosphere,
                "Atmosphere",
                "The time of day, the Sun, the air, the clouds and the lens.",
                true,
            ));
            let terrain = row(
                SceneItem::Terrain,
                "Terrain",
                "The ground: sculpting, generation and the facts of the map.",
                false,
            );
            if terrain.is_some() {
                drop(row(
                    SceneItem::Biomes,
                    "Biomes",
                    "The forest and the grass of the map, and the tools that plant trees.",
                    true,
                ));
            }
            drop(terrain);
            if let Some(item) = picked.filter(|&item| item != shell.selection) {
                shell.selection = item;
                // A tool belongs to the element whose properties show it.
                state.deselect_tool();
            }
        });
}

/// One row of the tree. A click on the arrow opens or closes the row and does not
/// select it. The token is `Some` while a row with children is open.
fn node<'ui>(
    ui: &'ui Ui,
    selected: SceneItem,
    picked: &mut Option<SceneItem>,
    item: SceneItem,
    name: &str,
    help: &str,
    leaf: bool,
) -> Option<TreeNodeToken<'ui>> {
    let token = ui
        .tree_node_config(name)
        .open_on_arrow(true)
        .span_avail_width(true)
        .default_open(true)
        .leaf(leaf)
        .selected(selected == item)
        .push();
    if ui.is_item_clicked() && !ui.is_item_toggled_open() {
        *picked = Some(item);
    }
    if ui.is_item_hovered() {
        ui.tooltip_text(help);
    }
    token
}
