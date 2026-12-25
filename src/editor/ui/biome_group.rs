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
        ui.text_dim("No trees or models: the forest grows nothing.");
    }
    let total: f32 = biome.trees.iter().map(|tree| tree.share).sum();
    for tree in &biome.trees {
        let [low, high] = tree.size_range();
        let (kind, sizes) = if tree.model_id().is_some() {
            ("Model", format!("Scale {low:.2} to {high:.2}."))
        } else {
            ("Tree", format!("{low:.0} to {high:.0} m tall."))
        };
        label(ui, column, kind);
        let share = if total > 0.0 {
            100.0 * tree.share / total
        } else {
            0.0
        };
        ui.text(format!("{}  {share:.0} %", tree.name));
        ui.tooltip(sizes);
    }
    if ui.wide_button("Open biome...") {
        state.files.ask_open_biome();
    }
    ui.tooltip("Replace the biome of the map with one from a .biome.toml file.");
}
