//! The Biomes group of the Trees properties: what grows on each layer of the ground.
//! The biomes are changed where the layers are, with the ground.

use super::form::Ui;
use super::panels::{label, value_column};
use crate::editor::EditorState;

pub fn draw(ui: &Ui, state: &mut EditorState) {
    let ground = &state.map.ground;
    let column = value_column(ui, &["High rock", "Forest floor"]);
    for layer in ground.layers.iter().rev() {
        label(ui, column, &layer.name);
        let Some(at) = ground.biome_of(layer) else {
            ui.text_dim("None");
            continue;
        };
        let biome = &ground.biomes[at];
        ui.text(&biome.name);
        let trees: Vec<String> = biome.trees.iter().map(|tree| tree.name.clone()).collect();
        let trees = match trees.is_empty() {
            true => "No tree or model.".to_owned(),
            false => format!("Trees: {}.", trees.join(", ")),
        };
        ui.tooltip(format!(
            "{trees}\nForest {:.0} %, grass {} % dense and {} % tall.",
            biome.forest_density * 100.0,
            biome.grass.density_percent,
            biome.grass.height_percent
        ));
    }
    ui.text_wrapped("Pick the biome of a layer with the ground of the terrain, under Look.");
}
