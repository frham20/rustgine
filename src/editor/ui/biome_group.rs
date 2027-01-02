//! What a layer of the ground shows of its biome: what its flora is made of.

use super::{form::Ui, panels::label};
use crate::biomes::biome::Biome;

/// The biome in a few lines, its labels as wide as `column`.
pub fn summary(ui: &Ui, column: f32, biome: &Biome) {
    label(ui, column, "Forest");
    ui.text(format!("{:.0} %", biome.density() * 100.0));
    ui.tooltip(
        "How much of the forest that the ground allows the biome grows: the densities of \
         its models together, times its own.",
    );
    label(ui, column, "Grass");
    ui.text(format!(
        "{} % dense, {} % tall",
        biome.grass.density_percent, biome.grass.height_percent
    ));
    if biome.trees.is_empty() {
        ui.text_dim("No models: no forest grows.");
    }
    for bush in &biome.undergrowth {
        let [low, high] = bush.size_range();
        label(ui, column, "Undergrowth");
        ui.text(format!("{}  {:.0} %", bush.name, bush.density * 100.0));
        ui.tooltip(format!("Scale {low:.2} to {high:.2}."));
    }
    for tree in &biome.trees {
        let [low, high] = tree.size_range();
        label(ui, column, "Model");
        ui.text(format!("{}  {:.2}", tree.name, tree.density));
        ui.tooltip(format!("Scale {low:.2} to {high:.2}."));
    }
}
