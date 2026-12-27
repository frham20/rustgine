//! What a layer of the ground shows of its biome: what its flora is made of.

use super::{form::Ui, panels::label};
use crate::biomes::biome::Biome;

/// The biome in a few lines, its labels as wide as `column`.
pub fn summary(ui: &Ui, column: f32, biome: &Biome) {
    label(ui, column, "Forest");
    ui.text(format!("{:.0} %", biome.forest_density * 100.0));
    ui.tooltip("How much of the forest that the ground allows the biome grows.");
    label(ui, column, "Grass");
    ui.text(format!(
        "{} % dense, {} % tall",
        biome.grass.density_percent, biome.grass.height_percent
    ));
    if biome.trees.is_empty() {
        ui.text_dim("No trees or models: no forest grows.");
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
}
