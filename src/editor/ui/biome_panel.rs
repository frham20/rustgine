//! The panel of the biome editor: the biome, its models and their densities, its
//! undergrowth and the grass.

use super::form::{Candidate, Drag, Line, LineButton, Panel, Picture, Scale, Takes, Thumbnail, Ui};
use super::panels::{heading, label, section, slider, tooltip, value_column};
use super::{entity_panel::effect_reference, thumbnails};
use crate::{
    biomes::biome::{
        GrassLook, Plant, PlantShape, Skin, DEFAULT_TREE_DENSITY, MAX_ATLAS_CELLS,
        MAX_DENSITY_PERCENT, MAX_FOREST_DENSITY, MAX_HEIGHT_PERCENT, MAX_PATCH_M,
        MAX_PLANT_HEIGHT_M, MAX_PLANT_WIDTH_M, MAX_SCALE, MAX_TREE_DENSITY,
        MAX_UNDERGROWTH_DENSITY, MIN_HEIGHT_PERCENT, MIN_PATCH_M, MIN_PLANT_HEIGHT_M,
        MIN_PLANT_WIDTH_M, MIN_SCALE,
    },
    ecs::id::ModelId,
    editor::{
        assets::{bush_for, model_for, Asset},
        material_library::MaterialLibrary,
        texture_library::TextureLibrary,
        EditorState,
    },
};

/// `error` receives what went wrong with a model of the library.
pub fn draw(ui: &Ui, state: &mut EditorState, error: &mut Option<String>) {
    ui.panel(Panel::Biome, || {
        if state.biomes.library.opened().is_none() {
            ui.text_dim("No biome is open.");
            return;
        }
        let mut added = None;
        let column = value_column(ui, &["Undergrowth density", "Atlas columns"]);
        if section(ui, "Biome", true) {
            general(ui, column, state);
        }
        if section(ui, "Models", true) {
            added = models(ui, column, state);
        }
        if section(ui, "Undergrowth", true) {
            if let Some(id) = undergrowth(ui, column, state) {
                *error = add_bush(state, &Asset::Model(id)).err();
            }
        }
        if section(ui, "Grass", true) {
            let look = &mut state.biomes.edited.grass;
            let libraries = (&state.materials, &state.textures);
            grass(ui, column, look, libraries);
        }
        added = added.or(ui.drop_room("a model", Takes::Flora, None).dropped);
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
        "Multiplies the densities of all the models: 1 leaves them as they are, 0 grows \
         none.",
    );
    let trees: f32 = biome.trees.iter().map(|tree| tree.density).sum();
    if biome.forest_density * trees > 1.0 {
        ui.text_dim("The forest is full: more density only changes the proportions.");
    }
    label(ui, column, "Undergrowth density");
    slider(
        ui,
        "##undergrowth_density",
        0.0,
        MAX_UNDERGROWTH_DENSITY,
        "%.2f",
        &mut biome.undergrowth_density,
    );
    tooltip(
        ui,
        "Multiplies the covers of all the bushes of the undergrowth: 1 leaves them as \
         they are, 0 grows none. The forest density does not change them.",
    );
    if biome.undergrowth_density * biome.bush_covers() > 1.0 {
        ui.text_dim("The undergrowth covers all the ground: more density changes nothing.");
    }
    label(ui, column, "Ambiance");
    effect_reference(ui, "##biome_ambiance", &state.effects, &mut biome.ambiance);
    tooltip(
        ui,
        "An effect that plays around the camera while it is over this biome, such as the \
         Fireflies or the Snow template. The scene shows it, not this preview.",
    );
}

/// Puts a model of the library in the biome.
fn add(state: &mut EditorState, asset: &Asset) -> Result<(), String> {
    let biome = &state.biomes.edited;
    let density = DEFAULT_TREE_DENSITY;
    let Asset::Model(id) = asset else {
        return Ok(());
    };
    let added = model_for(biome, &state.asset_name(asset), *id, density)?;
    let biome = &mut state.biomes.edited;
    biome.trees.push(added);
    state.biomes.selected = biome.trees.len() - 1;
    Ok(())
}

/// Puts a model of the library in the undergrowth of the biome.
fn add_bush(state: &mut EditorState, asset: &Asset) -> Result<(), String> {
    let Asset::Model(id) = asset else {
        return Ok(());
    };
    let added = bush_for(&state.biomes.edited, &state.asset_name(asset), *id)?;
    let biome = &mut state.biomes.edited;
    biome.undergrowth.push(added);
    state.biomes.selected_bush = biome.undergrowth.len() - 1;
    Ok(())
}

/// Returns the model that is to be added.
fn undergrowth(ui: &Ui, column: f32, state: &mut EditorState) -> Option<ModelId> {
    let models = state.models.entries();
    let candidates: Vec<Candidate> = (models.iter())
        .map(|model| Candidate::pictured(&*model.name, Picture::Model))
        .collect();
    let picked = {
        let _none = ui.disabled(candidates.is_empty());
        ui.reference_button("Add a bush", "Add a model", &candidates)
    };
    tooltip(
        ui,
        "Has a model of the library grow as low plants: in colonies, about 2 m apart, \
         drawn near the camera only.",
    );
    let added = picked.map(|index| models[index].id);
    let editor = &mut state.biomes;
    editor.clamp_selection();
    if editor.edited.undergrowth.is_empty() {
        ui.text_wrapped("No undergrowth.");
        return added;
    }
    let (mut picked, mut removed) = (None, None);
    for (i, bush) in editor.edited.undergrowth.iter().enumerate() {
        let missing = state.models.name(bush.model).is_none();
        let actions = ui.line(
            ("bush", i),
            Line {
                name: bush.name.clone(),
                detail: if missing {
                    "Missing model".into()
                } else {
                    format!("{:.0} %", bush.density * 100.0)
                },
                selected: i == editor.selected_bush,
                buttons: vec![LineButton {
                    picture: Picture::Trash,
                    help: "Remove from the biome".into(),
                    active: false,
                    enabled: true,
                    choice: 0,
                }],
                ..Default::default()
            },
        );
        if actions.clicked {
            picked = Some(i);
        }
        if actions.chosen.is_some() {
            removed = Some(i);
        }
    }
    if let Some(removed) = removed {
        editor.edited.undergrowth.remove(removed);
        // The one that is picked stays picked.
        if removed < editor.selected_bush {
            editor.selected_bush -= 1;
        }
        editor.clamp_selection();
        // The list is drawn again without it.
        return added;
    }
    if let Some(i) = picked {
        editor.selected_bush = i;
    }
    let selected = editor.selected_bush;
    let bush = &mut editor.edited.undergrowth[selected];
    ui.space();
    label(ui, column, "Name");
    ui.field("##bush_name", "", &mut bush.name);
    label(ui, column, "Cover");
    slider(ui, "##bush_cover", 0.0, 1.0, "%.2f", &mut bush.density);
    tooltip(
        ui,
        "About how much of the ground its colonies cover: 1 is all of it. Those of all \
         the models add up.",
    );
    label(ui, column, "Model");
    ui.text(state.models.name(bush.model).unwrap_or("Missing model"));
    label(ui, column, "Min scale");
    scale_slider(ui, "##bush_min", &mut bush.scale_min);
    label(ui, column, "Max scale");
    scale_slider(ui, "##bush_max", &mut bush.scale_max);
    bush.scale_max = bush.scale_max.max(bush.scale_min);
    added
}

/// Returns what is to be added.
fn models(ui: &Ui, column: f32, state: &mut EditorState) -> Option<Drag> {
    let models = state.models.entries();
    let candidates: Vec<Candidate> = (models.iter())
        .map(|model| Candidate::pictured(&*model.name, Picture::Model))
        .collect();
    let picked = {
        let _none = ui.disabled(candidates.is_empty());
        ui.reference_button("Add a model", "Add a model", &candidates)
    };
    tooltip(
        ui,
        "Has the forest grow a model of the library. A model that is dragged onto the panel \
         does the same.",
    );
    let mut added = picked.map(|index| Drag::Asset(Asset::Model(models[index].id)));
    let editor = &mut state.biomes;
    editor.clamp_selection();
    if editor.edited.trees.is_empty() {
        ui.text_wrapped("No models: the forest grows nothing.");
        return added;
    }
    let (mut picked, mut removed) = (None, None);
    for (i, tree) in editor.edited.trees.iter().enumerate() {
        let missing = state.models.name(tree.model).is_none();
        let actions = ui.line(
            i,
            Line {
                name: tree.name.clone(),
                detail: if missing {
                    "Missing model".into()
                } else {
                    format!("{:.2}", tree.density)
                },
                selected: i == editor.selected,
                takes: Takes::Flora,
                buttons: vec![LineButton {
                    picture: Picture::Trash,
                    help: "Remove from the biome".into(),
                    active: false,
                    enabled: true,
                    choice: 0,
                }],
                ..Default::default()
            },
        );
        if actions.clicked {
            picked = Some(i);
        }
        if actions.chosen.is_some() {
            removed = Some(i);
        }
        added = added.or(actions.dropped);
    }
    if let Some(removed) = removed {
        editor.edited.trees.remove(removed);
        // The one that is picked stays picked.
        if removed < editor.selected {
            editor.selected -= 1;
        }
        editor.clamp_selection();
        // The list is drawn again without it.
        return added;
    }
    if let Some(i) = picked {
        editor.selected = i;
    }
    let selected = editor.selected;
    let tree = &mut editor.edited.trees[selected];
    ui.space();
    label(ui, column, "Name");
    ui.field("##tree_name", "", &mut tree.name);
    label(ui, column, "Density");
    slider(
        ui,
        "##tree_density",
        0.0,
        MAX_TREE_DENSITY,
        "%.2f",
        &mut tree.density,
    );
    tooltip(
        ui,
        "How many of it the forest grows: 1 is one about every 8 m, 0.25 one about every \
         16 m, 0 none. Those of all the models add up.",
    );
    label(ui, column, "Model");
    ui.text(state.models.name(tree.model).unwrap_or("Missing model"));
    tooltip(
        ui,
        "The biome shows the model of the library as it is, with its levels of detail and \
         the distances set for it.",
    );
    label(ui, column, "Min scale");
    scale_slider(ui, "##model_min", &mut tree.scale_min);
    label(ui, column, "Max scale");
    scale_slider(ui, "##model_max", &mut tree.scale_max);
    tree.scale_max = tree.scale_max.max(tree.scale_min);
    tooltip(
        ui,
        "The forest grows the model at a scale between the two. 1 is the size that it has.",
    );
    added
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

/// Where the materials and their pictures are.
type Libraries<'a> = (&'a MaterialLibrary, &'a TextureLibrary);

fn grass(ui: &Ui, column: f32, look: &mut GrassLook, libraries: Libraries) {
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
    skin(ui, column, "##grass", &mut look.skin, libraries);
    for (place, plant) in look.plants.iter_mut().enumerate() {
        ui.space();
        plant_controls(ui, column, place, plant, libraries);
    }
}

/// The material that the blades or a plant wear, and the cells of its atlas.
fn skin(ui: &Ui, column: f32, id: &str, skin: &mut Skin, (library, textures): Libraries) {
    let materials = library.entries();
    let none = Candidate::thumbnailed("None", Thumbnail::Empty);
    let candidates: Vec<Candidate> = std::iter::once(none)
        .chain(thumbnails::materials(library, textures))
        .collect();
    let current = match skin.material {
        None => Ok(0),
        Some(worn) => materials
            .iter()
            .position(|entry| entry.id == worn)
            .map(|at| at + 1)
            .ok_or("Missing material"),
    };
    heading(ui, "Material");
    ui.same_line();
    {
        let _none = ui.disabled(skin.material.is_none());
        if ui.icon_button(&format!("Remove{id}_material"), Picture::Clear) {
            skin.material = None;
        }
    }
    tooltip(ui, "Take the material off.");
    let chooser = format!("{id}_material");
    if let Some(picked) = ui.reference(&chooser, "Select a material", &candidates, current) {
        skin.material = picked.checked_sub(1).map(|at| materials[at].id);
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
    libraries: Libraries,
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
    ui.same_line();
    {
        let _none = ui.disabled(plant.is_none());
        if ui.icon_button(&format!("Remove{id}"), Picture::Trash) {
            *plant = None;
        }
    }
    tooltip(ui, "Remove the plant.");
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
    skin(ui, column, &id, &mut plant.skin, libraries);
}
