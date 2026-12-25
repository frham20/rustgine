//! The panel of the biome editor: the biome, its trees and models and their shares,
//! the grass, and the button that puts the biome on the map.

use super::form::{Drag, Line, Panel, Scale, Takes, Ui};
use super::panels::{label, section, slider, tooltip, value_column};
use crate::{
    biomes::biome::{
        Biome, GrassLook, TreeKind, MAX_DENSITY_PERCENT, MAX_FOREST_DENSITY, MAX_HEIGHT_PERCENT,
        MAX_SCALE, MAX_SHARE, MIN_HEIGHT_PERCENT, MIN_SCALE,
    },
    editor::{
        assets::{model_for, tree_for, Asset},
        EditorState,
    },
    trees::params::{MAX_HEIGHT_M, MIN_HEIGHT_M},
};

/// `error` receives what went wrong with a tree of the library.
pub fn draw(ui: &Ui, state: &mut EditorState, error: &mut Option<String>) {
    ui.panel(Panel::Biome, || {
        if state.biomes.library.opened().is_none() {
            ui.text_dim("No biome is open.");
            return;
        }
        let mut added = None;
        let column = value_column(ui, &["Forest density", "Grass height"]);
        if section(ui, "Biome", true) {
            general(ui, column, state);
        }
        if section(ui, "Trees and models", true) {
            added = trees(ui, column, state, error);
        }
        if section(ui, "Grass", true) {
            grass(ui, column, &mut state.biomes.edited.grass);
        }
        if section(ui, "On the map", true) {
            on_the_map(ui, state);
        }
        added = added.or(ui
            .drop_room("a tree or a model", Takes::Flora, None)
            .dropped);
        if let Some(Drag::Asset(asset)) = added {
            *error = add(state, &asset).err();
        }
    });
}

fn general(ui: &Ui, column: f32, state: &mut EditorState) {
    let biome = &mut state.biomes.edited;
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

/// Puts a tree or a model of the library in the biome, as common as the others.
fn add(state: &mut EditorState, asset: &Asset) -> Result<(), String> {
    let biome = &state.biomes.edited;
    let share = if biome.trees.is_empty() {
        MAX_SHARE
    } else {
        biome.trees.iter().map(|tree| tree.share).sum::<f32>() / biome.trees.len() as f32
    };
    let added = match asset {
        Asset::Tree(name) => tree_for(biome, name, state.current_tree(name)?, share)?,
        Asset::Model(id) => model_for(biome, &state.asset_name(asset), *id, share)?,
        Asset::Biome(_) | Asset::Material(_) | Asset::Texture(_) => return Ok(()),
    };
    let biome = &mut state.biomes.edited;
    biome.trees.push(added);
    state.biomes.selected = biome.trees.len() - 1;
    Ok(())
}

/// Returns what is to be added.
fn trees(
    ui: &Ui,
    column: f32,
    state: &mut EditorState,
    error: &mut Option<String>,
) -> Option<Drag> {
    let names = state.tree_editor.library.names();
    let choices: Vec<_> = names.iter().map(|name| (name.as_str(), "")).collect();
    let picked = {
        let _none = ui.disabled(choices.is_empty());
        ui.menu_button("Add a tree", &choices)
    };
    tooltip(
        ui,
        "Adds a copy of a tree of the library. A tree that is dragged onto the panel does the \
         same.",
    );
    let mut added = picked.map(|index| Drag::Asset(Asset::Tree(names[index].clone())));
    let models = state.models.entries();
    let choices: Vec<_> = (models.iter())
        .map(|model| (model.name.as_str(), ""))
        .collect();
    let picked = {
        let _none = ui.disabled(choices.is_empty());
        ui.menu_button("Add a model", &choices)
    };
    tooltip(
        ui,
        "Has the forest grow a model of the library as it grows its trees. A model that is \
         dragged onto the panel does the same.",
    );
    added = added.or(picked.map(|index| Drag::Asset(Asset::Model(models[index].id))));
    let editor = &mut state.biomes;
    editor.clamp_selection();
    if editor.edited.trees.is_empty() {
        ui.text_wrapped("No trees or models: the forest grows nothing.");
        return added;
    }
    let total: f32 = editor.edited.trees.iter().map(|tree| tree.share).sum();
    let mut picked = None;
    for (i, tree) in editor.edited.trees.iter().enumerate() {
        let percent = if total > 0.0 {
            100.0 * tree.share / total
        } else {
            0.0
        };
        let missing = tree
            .model_id()
            .is_some_and(|id| state.models.name(id).is_none());
        let actions = ui.line(
            i,
            Line {
                name: tree.name.clone(),
                detail: if missing {
                    "Missing model".into()
                } else {
                    format!("{percent:.0} %")
                },
                selected: i == editor.selected,
                takes: Takes::Flora,
                ..Default::default()
            },
        );
        if actions.clicked {
            picked = Some(i);
        }
        added = added.or(actions.dropped);
    }
    if let Some(i) = picked {
        editor.selected = i;
    }
    let selected = editor.selected;
    let tree = &mut editor.edited.trees[selected];
    ui.space();
    label(ui, column, "Name");
    ui.field("##tree_name", "", &mut tree.name);
    label(ui, column, "Share");
    slider(ui, "##tree_share", 0.0, MAX_SHARE, "%.0f", &mut tree.share);
    tooltip(
        ui,
        "How common it is next to the others of the biome. The percentage in the list is \
         its chance. 0 never grows it.",
    );
    match &mut tree.kind {
        TreeKind::Conifer {
            params,
            lod,
            height_min_m,
            height_max_m,
        } => {
            label(ui, column, "Min height");
            height_slider(ui, "##tree_min", height_min_m);
            label(ui, column, "Max height");
            height_slider(ui, "##tree_max", height_max_m);
            *height_max_m = height_max_m.max(*height_min_m);
            tooltip(ui, "The forest grows the tree at a height between the two.");
            // The tree of the library that has the name of this one.
            let library = &state.tree_editor.library;
            let again = library.find(&tree.name).is_some();
            let reread = {
                let _none = ui.disabled(!again);
                ui.wide_button("Read it from the library again")
            };
            tooltip(
                ui,
                "The biome keeps a copy of its trees. This takes the saved tree of the same \
                 name again.",
            );
            if reread {
                match library.read(&tree.name) {
                    Ok(saved) => {
                        *params = saved.params;
                        *lod = saved.lod;
                    }
                    Err(message) => *error = Some(message),
                }
            }
        }
        TreeKind::Model {
            id,
            scale_min,
            scale_max,
        } => {
            label(ui, column, "Model");
            ui.text(state.models.name(*id).unwrap_or("Missing model"));
            tooltip(
                ui,
                "The biome shows the model of the library as it is, with its levels of detail \
                 and the distances set for it.",
            );
            label(ui, column, "Min scale");
            scale_slider(ui, "##model_min", scale_min);
            label(ui, column, "Max scale");
            scale_slider(ui, "##model_max", scale_max);
            *scale_max = scale_max.max(*scale_min);
            tooltip(
                ui,
                "The forest grows the model at a scale between the two. 1 is the size that it \
                 has.",
            );
        }
    }
    if ui.wide_button("Remove from the biome") {
        editor.edited.trees.remove(selected);
        editor.clamp_selection();
    }
    added
}

fn height_slider(ui: &Ui, id: &str, value: &mut f32) {
    ui.slider(
        id,
        [MIN_HEIGHT_M, MAX_HEIGHT_M],
        Scale::Linear,
        "%.0f m",
        value,
    );
}

fn scale_slider(ui: &Ui, id: &str, value: &mut f32) {
    ui.slider(
        id,
        [MIN_SCALE, MAX_SCALE],
        Scale::Logarithmic,
        "%.2f",
        value,
    );
}

pub(super) fn grass(ui: &Ui, column: f32, look: &mut GrassLook) {
    label(ui, column, "Grass density");
    ui.count(
        "##grass_density",
        [0, MAX_DENSITY_PERCENT],
        "%u%%",
        &mut look.density_percent,
    );
    label(ui, column, "Grass height");
    ui.count(
        "##grass_height",
        [MIN_HEIGHT_PERCENT, MAX_HEIGHT_PERCENT],
        "%u%%",
        &mut look.height_percent,
    );
    label(ui, column, "Grass color");
    ui.color("##grass_color", &mut look.color);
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
        let _same = ui.disabled(same);
        ui.wide_button("Use on the map##biome")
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
        let _same = ui.disabled(same);
        ui.wide_button("Edit the biome of the map")
    };
    tooltip(
        ui,
        "Copies the biome of the map over this one, which keeps its name.",
    );
    if taken {
        let name = std::mem::take(&mut state.biomes.edited.name);
        state.biomes.edited = Biome {
            name,
            ..state.map.biome.clone()
        };
        state.biomes.selected = 0;
    }
}
