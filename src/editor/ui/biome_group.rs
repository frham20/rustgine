//! The Biome group of the Biomes properties: what the flora of the map is made of,
//! and a way to take another biome from a file.

use super::form::Ui;
use super::panels::{label, value_column};
use crate::editor::EditorState;

pub fn draw(ui: &Ui, state: &mut EditorState) {
    let biome = &state.map.biome;
    let column = value_column(ui, &["Forest", "Grass"]);
    label(ui, column, "Name");
    ui.text(&biome.name);
    label(ui, column, "Forest");
    ui.text(format!("{:.0} %", biome.forest_density * 100.0));
    ui.tooltip("How much of the forest that the ground allows the biome grows.");
    label(ui, column, "Grass");
    ui.text(format!(
        "{} % dense, {} % tall",
        biome.grass.density_percent, biome.grass.height_percent
    ));
    if biome.trees.is_empty() {
        ui.text_dim("No trees: the forest grows nothing.");
    }
    let total: f32 = biome.trees.iter().map(|tree| tree.share).sum();
    for tree in &biome.trees {
        label(ui, column, "Tree");
        let share = if total > 0.0 {
            100.0 * tree.share / total
        } else {
            0.0
        };
        ui.text(format!("{}  {share:.0} %", tree.name));
        ui.tooltip(format!(
            "{:.0} to {:.0} m tall.",
            tree.height_min_m, tree.height_max_m
        ));
    }
    if ui.wide_button("Open biome...") {
        state.files.ask_open_biome();
    }
    ui.tooltip("Replace the biome of the map with one from a .rgbiome file.");
}
