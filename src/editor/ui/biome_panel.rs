//! The panel of the biome editor: the biome, its trees and their shares, the
//! grass, and the button that puts the biome on the map.

use super::panels::{label, section, slider, tooltip, value_column};
use crate::{
    biomes::biome::{
        GrassLook, MAX_DENSITY_PERCENT, MAX_FOREST_DENSITY, MAX_HEIGHT_PERCENT, MAX_NAME_BYTES,
        MAX_SHARE, MIN_HEIGHT_PERCENT,
    },
    editor::EditorState,
    trees::params::{MAX_HEIGHT_M, MIN_HEIGHT_M},
};
use dear_imgui_rs::{SliderFlags, Ui, WindowFlags, WindowKey};

pub fn draw(ui: &Ui, key: &WindowKey, open: &mut bool, state: &mut EditorState) {
    if !*open {
        return;
    }
    ui.window(key)
        .opened(open)
        .flags(WindowFlags::NO_COLLAPSE)
        .build(|| {
            let column = value_column(ui, &["Forest density", "Grass height"]);
            if section(ui, "Biome", true) {
                general(ui, column, state);
            }
            if section(ui, "Trees", true) {
                trees(ui, column, state);
            }
            if section(ui, "Grass", true) {
                grass(ui, column, &mut state.biomes.edited.grass);
            }
            if section(ui, "On the map", true) {
                on_the_map(ui, state);
            }
        });
}

fn general(ui: &Ui, column: f32, state: &mut EditorState) {
    let biome = &mut state.biomes.edited;
    label(ui, column, "Name");
    ui.set_next_item_width(-1.0);
    ui.input_text("##biome_name", &mut biome.name).build();
    // A name that fits in a file.
    while biome.name.len() > MAX_NAME_BYTES {
        biome.name.pop();
    }
    tooltip(ui, "The name of the biome, and of its file in the library.");
    label(ui, column, "Forest density");
    slider(
        ui,
        "##forest_density",
        0.0,
        MAX_FOREST_DENSITY,
        "%.2f",
        &mut biome.forest_density,
    );
    tooltip(
        ui,
        "How much forest the biome grows where the ground allows it. 1 is the forest that \
         maps had before biomes; 0 grows none.",
    );
}

fn trees(ui: &Ui, column: f32, state: &mut EditorState) {
    let editor = &mut state.biomes;
    editor.clamp_selection();
    if editor.edited.trees.is_empty() {
        ui.text_wrapped("No trees: the forest grows nothing. Add trees from the Library.");
        return;
    }
    let total: f32 = editor.edited.trees.iter().map(|tree| tree.share).sum();
    let mut picked = None;
    for (i, tree) in editor.edited.trees.iter().enumerate() {
        let percent = if total > 0.0 {
            100.0 * tree.share / total
        } else {
            0.0
        };
        let text = format!("{}   {percent:.0} %##tree_{i}", tree.name);
        if ui
            .selectable_config(text)
            .selected(i == editor.selected)
            .build()
        {
            picked = Some(i);
        }
    }
    if let Some(i) = picked {
        editor.selected = i;
    }
    let selected = editor.selected;
    let library = &state.tree_editor.library;
    let tree = &mut editor.edited.trees[selected];
    ui.spacing();
    label(ui, column, "Name");
    ui.set_next_item_width(-1.0);
    ui.input_text("##tree_name", &mut tree.name).build();
    label(ui, column, "Share");
    slider(ui, "##tree_share", 0.0, MAX_SHARE, "%.0f", &mut tree.share);
    tooltip(
        ui,
        "How common the tree is next to the others of the biome. The percentage in the \
         list is the chance of the tree. 0 never grows it.",
    );
    label(ui, column, "Min height");
    height_slider(ui, "##tree_min", &mut tree.height_min_m);
    label(ui, column, "Max height");
    height_slider(ui, "##tree_max", &mut tree.height_max_m);
    tree.height_max_m = tree.height_max_m.max(tree.height_min_m);
    tooltip(ui, "The forest grows the tree at a height between the two.");
    // The tree of the library that has the name of this one.
    let again = library.holds(&tree.name);
    let reread = {
        let _none = ui.begin_disabled_with_cond(!again);
        ui.button_with_size("Read it from the library again", [-1.0, 0.0])
    };
    tooltip(
        ui,
        "The biome keeps a copy of its trees. This takes the saved tree of the same name again.",
    );
    if reread {
        match library.read(&tree.name) {
            Ok(saved) => {
                tree.params = saved.params;
                tree.lod = saved.lod;
            }
            Err(message) => *state.files.error_mut() = Some(message),
        }
    }
    if ui.button_with_size("Remove the tree", [-1.0, 0.0]) {
        editor.edited.trees.remove(selected);
        editor.clamp_selection();
    }
}

fn height_slider(ui: &Ui, id: &str, value: &mut f32) {
    ui.set_next_item_width(-1.0);
    ui.slider_config(id, MIN_HEIGHT_M, MAX_HEIGHT_M)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(super::panels::format("%.0f m"))
        .build(value);
}

pub(super) fn grass(ui: &Ui, column: f32, look: &mut GrassLook) {
    label(ui, column, "Grass density");
    ui.set_next_item_width(-1.0);
    ui.slider_config("##grass_density", 0, MAX_DENSITY_PERCENT)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(super::panels::format("%u%%"))
        .build(&mut look.density_percent);
    label(ui, column, "Grass height");
    ui.set_next_item_width(-1.0);
    ui.slider_config("##grass_height", MIN_HEIGHT_PERCENT, MAX_HEIGHT_PERCENT)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(super::panels::format("%u%%"))
        .build(&mut look.height_percent);
    label(ui, column, "Grass color");
    ui.set_next_item_width(-1.0);
    ui.color_edit3("##grass_color", &mut look.color);
    tooltip(
        ui,
        "How far the grass is drawn is a quality setting of the renderer, in Settings.",
    );
}

/// The biome of the map, and the two ways between it and the biome being edited.
fn on_the_map(ui: &Ui, state: &mut EditorState) {
    ui.text_wrapped(format!("The map has the biome {}.", state.map.biome.name));
    let same = state.map.biome == state.biomes.edited;
    let pressed = {
        let _same = ui.begin_disabled_with_cond(same);
        ui.button_with_size("Use on the map##biome", [-1.0, 0.0])
    };
    tooltip(
        ui,
        "The forest and the grass of the map become this biome, as one step that Undo takes \
         back. The trees placed by hand keep their trees. Save the map to keep it.",
    );
    if pressed {
        let biome = state.biomes.edited.clone();
        state.history.replace_biome(&mut state.map, biome);
        state.unsaved = true;
    }
    let taken = {
        let _same = ui.begin_disabled_with_cond(same);
        ui.button_with_size("Edit the biome of the map", [-1.0, 0.0])
    };
    tooltip(
        ui,
        "Brings the biome of the map here, in place of this one.",
    );
    if taken {
        state.biomes.edited = state.map.biome.clone();
        state.biomes.selected = 0;
    }
}
