//! The panel of the biome editor: the biome, its trees and models and their shares,
//! the grass, and the button that puts the biome on the map.

use super::form::{Drag, Line, Panel, Scale, Takes, Ui};
use super::panels::{label, section, slider, tooltip, value_column};
use crate::{
    biomes::biome::{
        GrassLook, Plant, PlantShape, Skin, TreeKind, MAX_ATLAS_CELLS, MAX_DENSITY_PERCENT,
        MAX_FOREST_DENSITY, MAX_HEIGHT_PERCENT, MAX_PATCH_M, MAX_PLANT_HEIGHT_M, MAX_PLANT_WIDTH_M,
        MAX_SCALE, MAX_SHARE, MIN_HEIGHT_PERCENT, MIN_PATCH_M, MIN_PLANT_HEIGHT_M,
        MIN_PLANT_WIDTH_M, MIN_SCALE,
    },
    editor::{
        assets::{model_for, tree_for, Asset},
        material_library::Entry as MaterialEntry,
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
        let column = value_column(ui, &["Forest density", "Atlas columns"]);
        if section(ui, "Biome", true) {
            general(ui, column, state);
        }
        if section(ui, "Trees and models", true) {
            added = trees(ui, column, state);
        }
        if section(ui, "Grass", true) {
            let look = &mut state.biomes.edited.grass;
            grass(ui, column, look, state.materials.entries());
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
        Asset::Tree(name) => tree_for(biome, name, state.saved_tree(name)?, share)?,
        Asset::Model(id) => model_for(biome, &state.asset_name(asset), *id, share)?,
        Asset::Biome(_) | Asset::Material(_) | Asset::Texture(_) => return Ok(()),
    };
    let biome = &mut state.biomes.edited;
    biome.trees.push(added);
    state.biomes.selected = biome.trees.len() - 1;
    Ok(())
}

/// Returns what is to be added.
fn trees(ui: &Ui, column: f32, state: &mut EditorState) -> Option<Drag> {
    let names = state.tree_editor.library.names();
    let choices: Vec<_> = names.iter().map(|name| (name.as_str(), "")).collect();
    let picked = {
        let _none = ui.disabled(choices.is_empty());
        ui.menu_button("Add a tree", &choices)
    };
    tooltip(
        ui,
        "Adds a tree of the library, which the biome grows as it is saved there. A tree \
         that is dragged onto the panel does the same.",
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
        let missing = if tree
            .model_id()
            .is_some_and(|id| state.models.name(id).is_none())
        {
            Some("Missing model")
        } else {
            tree.is_missing().then_some("Missing tree")
        };
        let actions = ui.line(
            i,
            Line {
                name: tree.name.clone(),
                detail: match missing {
                    Some(missing) => missing.into(),
                    None => format!("{percent:.0} %"),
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
    let gone = tree.is_missing();
    match &mut tree.kind {
        TreeKind::Conifer {
            height_min_m,
            height_max_m,
            ..
        } => {
            if gone {
                ui.text_wrapped(
                    "The library no longer has this tree: the forest grows nothing of it. \
                     Remove it from the biome, or add another.",
                );
            }
            label(ui, column, "Min height");
            height_slider(ui, "##tree_min", height_min_m);
            label(ui, column, "Max height");
            height_slider(ui, "##tree_max", height_max_m);
            *height_max_m = height_max_m.max(*height_min_m);
            tooltip(ui, "The forest grows the tree at a height between the two.");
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

fn grass(ui: &Ui, column: f32, look: &mut GrassLook, materials: &[MaterialEntry]) {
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
    skin(ui, column, "##grass", &mut look.skin, materials);
    for (place, plant) in look.plants.iter_mut().enumerate() {
        ui.space();
        plant_controls(ui, column, place, plant, materials);
    }
}

/// The material that the blades or a plant wear, and the cells of its atlas.
fn skin(ui: &Ui, column: f32, id: &str, skin: &mut Skin, materials: &[MaterialEntry]) {
    let mut names = vec!["None"];
    names.extend(materials.iter().map(|entry| entry.name.as_str()));
    let mut current = match skin.material {
        None => 0,
        Some(worn) => match materials.iter().position(|entry| entry.id == worn) {
            Some(at) => at + 1,
            None => {
                names.push("Missing material");
                names.len() - 1
            }
        },
    };
    label(ui, column, "Material");
    if ui.combo(&format!("{id}_material"), &mut current, &names) && current <= materials.len() {
        skin.material = current.checked_sub(1).map(|at| materials[at].id);
    }
    tooltip(
        ui,
        "A material of the library: its colour, whose alpha cuts the shape out, its \
         normals and its roughness.",
    );
    if skin.material.is_none() {
        return;
    }
    label(ui, column, "Atlas columns");
    ui.count(
        &format!("{id}_columns"),
        [1, MAX_ATLAS_CELLS],
        "%u",
        &mut skin.columns,
    );
    tooltip(
        ui,
        "The pictures of the material can be a grid of variants: each blade takes one.",
    );
    label(ui, column, "Atlas rows");
    ui.count(
        &format!("{id}_rows"),
        [1, MAX_ATLAS_CELLS],
        "%u",
        &mut skin.rows,
    );
}

/// One of the plants among the grass: none, or a shape and its numbers.
fn plant_controls(
    ui: &Ui,
    column: f32,
    place: usize,
    plant: &mut Option<Plant>,
    materials: &[MaterialEntry],
) {
    let id = format!("##plant{place}");
    let shapes = ["None", "Blade", "Leaf", "Flower"];
    let mut current = plant.map_or(0, |plant| {
        1 + PlantShape::ALL
            .iter()
            .position(|&shape| shape == plant.shape)
            .unwrap_or_default()
    });
    label(ui, column, &format!("Plant {}", place + 1));
    if ui.combo(&format!("{id}_shape"), &mut current, &shapes) {
        *plant = current.checked_sub(1).map(|at| {
            let fresh = Plant::new(PlantShape::ALL[at]);
            // Another shape keeps what the plant wears.
            plant.map_or(fresh, |old| Plant {
                skin: old.skin,
                ..fresh
            })
        });
    }
    tooltip(
        ui,
        "A plant that grows in patches in place of some of the blades of grass.",
    );
    let Some(plant) = plant else {
        return;
    };
    label(ui, column, "Share");
    ui.count(
        &format!("{id}_share"),
        [0, 100],
        "%u%%",
        &mut plant.share_percent,
    );
    tooltip(
        ui,
        "The share of the blades that it takes within its patches.",
    );
    label(ui, column, "Patch cover");
    ui.count(
        &format!("{id}_cover"),
        [0, 100],
        "%u%%",
        &mut plant.cover_percent,
    );
    tooltip(ui, "About how much of the ground its patches cover.");
    label(ui, column, "Patch size");
    slider(
        ui,
        &format!("{id}_patch"),
        MIN_PATCH_M,
        MAX_PATCH_M,
        "%.1f m",
        &mut plant.patch_m,
    );
    label(ui, column, "Height");
    slider(
        ui,
        &format!("{id}_height"),
        MIN_PLANT_HEIGHT_M,
        MAX_PLANT_HEIGHT_M,
        "%.2f m",
        &mut plant.height_m,
    );
    label(ui, column, "Width");
    slider(
        ui,
        &format!("{id}_width"),
        MIN_PLANT_WIDTH_M,
        MAX_PLANT_WIDTH_M,
        "%.3f m",
        &mut plant.width_m,
    );
    tooltip(
        ui,
        "The width of a blade or of a leaf, or the diameter of the head of a flower.",
    );
    label(ui, column, "Color");
    ui.color(&format!("{id}_color"), &mut plant.color);
    tooltip(ui, "The colour of the plant while it wears no material.");
    if plant.shape == PlantShape::Flower {
        label(ui, column, "Heart color");
        ui.color(&format!("{id}_heart"), &mut plant.heart);
    }
    skin(ui, column, &id, &mut plant.skin, materials);
}

/// The biome on the map: the two ways between it and the map's own copy of it, and the
/// layer of the ground that is to grow it.
fn on_the_map(ui: &Ui, state: &mut EditorState) {
    let ground = &state.map.ground;
    let edited = &state.biomes.edited;
    let column = value_column(ui, &["Layer"]);
    if let Some(at) = ground.biome_named(&edited.name) {
        let layers: Vec<&str> = (ground.layers.iter().rev())
            .filter(|layer| layer.biome.as_ref() == Some(&edited.name))
            .map(|layer| layer.name.as_str())
            .collect();
        ui.text_wrapped(match layers.is_empty() {
            true => "No layer of the ground of the map grows this biome.".to_owned(),
            false => format!("Grows on the map on: {}.", layers.join(", ")),
        });
        let same = ground.biomes[at] == *edited;
        let pressed = {
            let _same = ui.disabled(same);
            ui.wide_button("Use on the map##biome")
        };
        tooltip(
            ui,
            "The biome of this name of the map becomes this one, on every layer that grows it, \
             as one step that Undo takes back. Save the map to keep it.",
        );
        let taken = {
            let _same = ui.disabled(same);
            ui.wide_button("Edit the biome of the map")
        };
        tooltip(ui, "Copies the biome of the map over this one.");
        if pressed {
            let mut ground = state.map.ground.clone();
            ground.biomes[at] = state.biomes.edited.clone();
            state.replace_ground(ground);
        } else if taken {
            state.biomes.edited = state.map.ground.biomes[at].clone();
            state.biomes.selected = 0;
        }
    } else {
        ui.text_wrapped("The map does not have this biome.");
    }
    // The layers from the top down, as the Ground lists them.
    let ground = &state.map.ground;
    let slots: Vec<u8> = ground.layers.iter().rev().map(|layer| layer.slot).collect();
    let names: Vec<String> = (ground.layers.iter().rev())
        .map(|layer| layer.name.clone())
        .collect();
    let mut chosen = (slots.iter())
        .position(|&slot| slot == state.biomes.layer)
        .unwrap_or(slots.len().saturating_sub(1));
    label(ui, column, "Layer");
    ui.combo("##biome_layer", &mut chosen, &names);
    tooltip(ui, "A layer of the ground of the map.");
    let Some(&slot) = slots.get(chosen) else {
        return;
    };
    state.biomes.layer = slot;
    let grown = state.map.ground.biome_on(slot);
    let there = grown.is_some_and(|(_, biome)| *biome == state.biomes.edited);
    let pressed = {
        let _there = ui.disabled(there);
        ui.wide_button("Use on this layer##biome")
    };
    tooltip(
        ui,
        "The trees and the grass of this biome grow where that layer lies, as one step that \
         Undo takes back.",
    );
    if pressed {
        let biome = state.biomes.edited.clone();
        let mut ground = state.map.ground.clone();
        match ground.grow(slot, biome, &state.map.trees.placed) {
            Ok(()) => state.replace_ground(ground),
            Err(error) => state.files.report(error),
        }
    }
}
