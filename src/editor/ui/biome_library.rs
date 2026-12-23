//! The Library window of the biome editor: the saved biomes, and the trees that
//! can be added to the biome.

use super::form::{Panel, Ui};
use super::panels::{label, section, tooltip, value_column};
use crate::{
    biomes::biome::{BiomeTree, MAX_TREES},
    editor::EditorState,
    trees::{
        file::Tree,
        params::{MAX_HEIGHT_M, MIN_HEIGHT_M},
    },
};

pub fn draw(ui: &Ui, state: &mut EditorState) {
    ui.panel(Panel::BiomeLibrary, || {
        if section(ui, "Add a tree", true) {
            add_tree(ui, state);
        }
        if section(ui, "Saved biomes", true) {
            saved_biomes(ui, state);
        }
    });
}

/// A tree of the biome with the heights that a tree of these parameters grows
/// to, and as much share as the others have on average.
fn new_tree(name: &str, tree: Tree, others: &[BiomeTree]) -> BiomeTree {
    // Not the name of a tree that the biome has: "Pine", then "Pine 2".
    let taken = |name: &str| others.iter().any(|tree| tree.name == name);
    let mut unique = name.to_string();
    let mut number = 2;
    while taken(&unique) && number < 100 {
        unique = format!("{name} {number}");
        number += 1;
    }
    let name = unique.as_str();
    let height = tree.params.clamped().height_m;
    let share = if others.is_empty() {
        100.0
    } else {
        others.iter().map(|tree| tree.share).sum::<f32>() / others.len() as f32
    };
    BiomeTree {
        name: name.to_string(),
        params: tree.params,
        lod: tree.lod,
        share,
        height_min_m: (height * 0.7).clamp(MIN_HEIGHT_M, MAX_HEIGHT_M),
        height_max_m: (height * 1.3).clamp(MIN_HEIGHT_M, MAX_HEIGHT_M),
    }
}

fn add_tree(ui: &Ui, state: &mut EditorState) {
    let editor = &mut state.biomes;
    let full = editor.edited.trees.len() >= MAX_TREES;
    if full {
        ui.text_wrapped(format!("A biome has at most {MAX_TREES} trees."));
    }
    let _full = ui.disabled(full);
    let current = state.tree_editor.tree();
    let library = &state.tree_editor.library;
    let name = match library.name.trim() {
        "" => current.params.preset_name().unwrap_or("Tree"),
        saved => saved,
    }
    .to_string();
    if ui.wide_button(&format!("The tree being edited ({name})")) {
        let tree = new_tree(&name, current, &editor.edited.trees);
        editor.edited.trees.push(tree);
        editor.selected = editor.edited.trees.len() - 1;
    }
    tooltip(
        ui,
        "A copy of the tree of the Trees workspace as it is now, saved or not.",
    );
    if library.names().is_empty() {
        ui.text_dim("No saved tree yet.");
    }
    let mut added = None;
    for saved in library.names() {
        if ui.selectable(saved, false) {
            added = Some(saved.clone());
        }
    }
    if let Some(saved) = added {
        match library.read(&saved) {
            Ok(read) => {
                let tree = new_tree(&saved, read, &editor.edited.trees);
                editor.edited.trees.push(tree);
                editor.selected = editor.edited.trees.len() - 1;
            }
            Err(message) => *state.files.error_mut() = Some(message),
        }
    }
}

fn saved_biomes(ui: &Ui, state: &mut EditorState) {
    let column = value_column(ui, &["Name"]);
    let editor = &mut state.biomes;
    label(ui, column, "Name");
    ui.text(&editor.edited.name);
    let name = &editor.edited.name;
    let text = if editor.library.holds(name) {
        "Overwrite##biome_save"
    } else {
        "Save##biome_save"
    };
    let saved = {
        let _unnamed = ui.disabled(!editor.library.accepts(name));
        ui.wide_button(text)
    };
    tooltip(
        ui,
        "Saves the biome under its name, which is set in the Biome panel.",
    );
    if saved {
        *state.files.error_mut() = editor.library.save(&editor.edited).err();
    }
    ui.space();
    if editor.library.names().is_empty() {
        ui.text_dim("No saved biome yet.");
    }
    let mut picked = None;
    for name in editor.library.names() {
        let current = *name == editor.edited.name;
        if ui.selectable(name, current) {
            picked = Some(name.clone());
        }
    }
    if let Some(name) = picked {
        match editor.library.load(&name) {
            Ok(biome) => {
                editor.edited = biome;
                editor.selected = 0;
            }
            Err(message) => *state.files.error_mut() = Some(message),
        }
    }
    if ui.wide_button("Read the folder again##biome_scan") {
        editor.library.scan();
    }
    if let Some(folder) = editor.library.folder() {
        tooltip(ui, &folder.display().to_string());
    }
}
