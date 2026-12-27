//! The panel of the tree editor: the parameters of the tree.

use super::form::{Panel, Scale, Ui};
use super::panels::{
    button_grid, count, label, section, slider, tooltip, value_column, ToolButton, MAX_SEED,
};
use crate::{
    biomes::biome::{Biome, BiomeTree, Source, TreeKind, MAX_TREES},
    ecs::id::TreeId,
    editor::tree_editor::TreeEditor,
    terrain::{ground::Ground, trees::PlacedTree},
    trees::{
        lod::{LodDistances, LEVEL_NAMES},
        params::{
            ConiferParams, MAX_BRANCHES, MAX_HEIGHT_M, MAX_SPRAYS, MAX_WHORLS, MIN_HEIGHT_M,
            PRESETS,
        },
    },
};
use std::time::{SystemTime, UNIX_EPOCH};

const BUTTON_HEIGHT: f32 = 26.0;

/// The window of the parameters. `on_map` is the ground of the map, whose trees the
/// panel can replace; the result says whether it did. `planted` are the trees placed by
/// hand on the map.
pub fn parameters(
    ui: &Ui,
    editor: &mut TreeEditor,
    on_map: &mut Ground,
    planted: &[PlacedTree],
) -> bool {
    let mut replaced = false;
    ui.panel(Panel::Tree, || {
        if editor.library.opened().is_none() {
            ui.text_dim("No tree is open.");
            return;
        }
        let column = value_column(ui, &["Branches per whorl", "Sprays per side"]);
        if section(ui, "Species", true) {
            species(ui, column, editor);
        }
        if section(ui, "On the map", true) {
            replaced = use_on_map(ui, editor, on_map, planted);
        }
        if section(ui, "Trunk", true) {
            trunk(ui, column, &mut editor.params);
        }
        if section(ui, "Branches", true) {
            branches(ui, column, &mut editor.params);
        }
        if section(ui, "Foliage", true) {
            foliage(ui, column, &mut editor.params);
        }
        if section(ui, "Bark", true) {
            bark(ui, column, &mut editor.params);
        }
        if section(ui, "Level of detail", true) {
            distances(ui, column, &mut editor.lod);
        }
    });
    replaced
}

/// The trees of the forest, and the button that makes them the one being edited. Each
/// biome keeps the rest of what it has: the grass, the models, the heights and the
/// shares. It names a tree of the library, so only a saved tree can go on the map.
fn use_on_map(ui: &Ui, editor: &TreeEditor, on_map: &mut Ground, planted: &[PlacedTree]) -> bool {
    let edited = editor.tree();
    let library = &editor.library;
    let opened = library.opened().and_then(|name| {
        let (id, _) = library.saved(name)?;
        Some((name, TreeId::from_bits(id)?))
    });
    let unsaved = library.is_unsaved(&edited);
    fn conifer(biome: &Biome) -> Option<&BiomeTree> {
        biome.trees.iter().find(|tree| tree.model_id().is_none())
    }
    let current: Vec<&BiomeTree> = on_map.biomes.iter().filter_map(conifer).collect();
    let mut names: Vec<&str> = current.iter().map(|tree| tree.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    if names.is_empty() {
        ui.text_wrapped("The map has no tree of the tree editor.");
    } else {
        ui.text_wrapped(format!(
            "The forest of the map grows: {}.",
            names.join(", ")
        ));
    }
    if unsaved {
        ui.text_dim("Save the tree to use it on the map.");
    }
    let same = |tree: &&BiomeTree| {
        matches!(
            tree.kind,
            TreeKind::Conifer { source, .. }
                if opened.is_some_and(|(_, id)| source == Source::Library(id))
        )
    };
    let used = !current.is_empty() && current.iter().all(same);
    // A map without a tree of the tree editor takes it on the bottom layer, which covers
    // what the others leave, or else in the first biome that grows.
    let bottom = on_map.layers.first().map(|layer| layer.slot);
    let taker = bottom
        .and_then(|slot| on_map.biome_on(slot))
        .or_else(|| on_map.grown().next())
        .map(|(at, _)| at);
    let full =
        current.is_empty() && taker.is_some_and(|at| on_map.biomes[at].trees.len() >= MAX_TREES);
    let _same = ui.disabled(unsaved || opened.is_none() || used || full);
    let pressed = ui.wide_button("Use on the map##tree");
    tooltip(
        ui,
        "The trees of the tree editor on the map, grown by the forest or planted, become this \
         tree of the library, and follow it when it is saved again. Each keeps its own \
         height, and the models stay. Save the map to keep it.",
    );
    let Some((name, id)) = opened.filter(|_| pressed) else {
        return false;
    };
    let follow = |tree: &mut BiomeTree| {
        if let TreeKind::Conifer {
            source,
            params,
            lod,
            ..
        } = &mut tree.kind
        {
            *source = Source::Library(id);
            *params = edited.params;
            *lod = edited.lod;
            tree.name = name.to_owned();
        }
    };
    let mut new = BiomeTree::new(name, edited.params);
    follow(&mut new);
    if current.is_empty() {
        match (taker, bottom) {
            (Some(at), _) => on_map.biomes[at].trees.push(new),
            (None, Some(slot)) => {
                let mut biome = on_map.bare_biome();
                biome.trees.push(new);
                return on_map.grow(slot, biome, planted).is_ok();
            }
            (None, None) => return false,
        }
        return true;
    }
    for biome in &mut on_map.biomes {
        let Some(tree) = conifer(biome) else {
            continue;
        };
        if biome.models().next().is_none() {
            let mut tree = tree.clone();
            follow(&mut tree);
            biome.trees = vec![tree];
        } else {
            // In their places, which the planted trees and models are known by.
            biome.trees.iter_mut().for_each(follow);
        }
    }
    true
}

fn species(ui: &Ui, column: f32, editor: &mut TreeEditor) {
    let buttons = PRESETS.map(|(name, params)| ToolButton {
        name,
        help: "Start again from this kind of tree.",
        active: editor.params == params,
        icon: None,
    });
    if let Some(picked) = button_grid(ui, "##species", buttons, BUTTON_HEIGHT) {
        editor.params = PRESETS[picked].1;
        editor.frame();
    }
    let params = &mut editor.params;
    label(ui, column, "Seed");
    ui.whole_number("##tree_seed", MAX_SEED, &mut params.seed);
    tooltip(
        ui,
        "Every random choice follows from it: the same seed grows the same tree.",
    );
    label(ui, column, "");
    if ui.wide_button("Random seed##tree") {
        // Any number that changes from one click to the next.
        let time = SystemTime::now().duration_since(UNIX_EPOCH);
        params.seed = time.map_or(0, |time| time.subsec_nanos() % 1_000_000);
    }
}

fn trunk(ui: &Ui, column: f32, params: &mut ConiferParams) {
    label(ui, column, "Height");
    slider(
        ui,
        "##tree_height",
        MIN_HEIGHT_M,
        MAX_HEIGHT_M,
        "%.1f m",
        &mut params.height_m,
    );
    tooltip(ui, "Height of the tree, in metres.");
    label(ui, column, "Base radius");
    slider(
        ui,
        "##tree_radius",
        0.03,
        2.0,
        "%.2f m",
        &mut params.base_radius_m,
    );
    tooltip(ui, "Radius of the trunk above the roots.");
    label(ui, column, "Taper");
    slider(ui, "##tree_taper", 0.0, 0.95, "%.2f", &mut params.taper);
    tooltip(ui, "How much of its radius the trunk loses on the way up.");
    label(ui, column, "Root flare");
    slider(ui, "##tree_flare", 0.0, 1.0, "%.2f", &mut params.flare);
    tooltip(ui, "How much the trunk widens at its foot.");
    label(ui, column, "Lean");
    slider(ui, "##tree_lean", 0.0, 0.4, "%.2f", &mut params.lean);
    tooltip(
        ui,
        "How far the top leans away from the foot, as a fraction of the height.",
    );
}

fn branches(ui: &Ui, column: f32, params: &mut ConiferParams) {
    label(ui, column, "Bare trunk");
    slider(
        ui,
        "##tree_crown_start",
        0.0,
        0.8,
        "%.2f",
        &mut params.crown_start,
    );
    tooltip(ui, "The fraction of the height under the first branches.");
    label(ui, column, "Whorls");
    count(ui, "##tree_whorls", 3, MAX_WHORLS, &mut params.whorls);
    tooltip(ui, "The levels of branches along the trunk.");
    label(ui, column, "Branches per whorl");
    count(
        ui,
        "##tree_per_whorl",
        2,
        MAX_BRANCHES,
        &mut params.branches_per_whorl,
    );
    label(ui, column, "Angle");
    slider(
        ui,
        "##tree_angle",
        20.0,
        100.0,
        "%.0f deg",
        &mut params.branch_angle_deg,
    );
    tooltip(
        ui,
        "Between a branch and the trunk: 90 is level, less points up.",
    );
    label(ui, column, "Length");
    slider(
        ui,
        "##tree_length",
        0.05,
        0.6,
        "%.2f",
        &mut params.branch_length,
    );
    tooltip(ui, "The longest branch, as a fraction of the height.");
    label(ui, column, "Crown shape");
    slider(
        ui,
        "##tree_shape",
        0.3,
        3.0,
        "%.2f",
        &mut params.crown_shape,
    );
    tooltip(
        ui,
        "1 gives a cone, less a rounder crown, more a narrow spire.",
    );
    label(ui, column, "Droop");
    slider(ui, "##tree_droop", 0.0, 1.0, "%.2f", &mut params.droop);
    tooltip(ui, "How much the branches bend down.");
    label(ui, column, "Gnarl");
    slider(ui, "##tree_gnarl", 0.0, 1.0, "%.2f", &mut params.gnarl);
    tooltip(ui, "How irregular the branches are.");
}

fn foliage(ui: &Ui, column: f32, params: &mut ConiferParams) {
    label(ui, column, "Sprays per side");
    count(ui, "##tree_sprays", 1, MAX_SPRAYS, &mut params.sprays);
    tooltip(ui, "The sprays of needles along each side of a branch.");
    label(ui, column, "Spray width");
    slider(
        ui,
        "##tree_spray_width",
        0.3,
        2.5,
        "%.2f",
        &mut params.spray_width,
    );
    tooltip(
        ui,
        "The width of a spray, as a multiple of its natural width.",
    );
    label(ui, column, "Density");
    slider(ui, "##tree_density", 0.1, 1.0, "%.2f", &mut params.density);
    tooltip(
        ui,
        "How full the foliage is. Lower values leave fewer sprays.",
    );
    label(ui, column, "Tone");
    slider(ui, "##tree_tone", 0.0, 1.0, "%.2f", &mut params.tone);
    tooltip(
        ui,
        "The colour of the needles, from dark blue-green to light yellow-green.",
    );
}

/// How far each level of the tree is drawn on the map, in the scene and on the
/// test patch of a biome. The preview is not affected: its drop-down picks a level.
fn distances(ui: &Ui, column: f32, lod: &mut LodDistances) {
    for (level, name) in LEVEL_NAMES.into_iter().enumerate() {
        let [min, max] = lod.bounds(level);
        let mut end = lod.ends_m[level];
        label(ui, column, &format!("{name} ends"));
        if ui.slider(
            &format!("##tree_lod_end{level}"),
            [min, max],
            Scale::Linear,
            "%.0f m",
            &mut end,
        ) {
            lod.set(level, end);
        }
        tooltip(
            ui,
            if level + 1 < LEVEL_NAMES.len() {
                "The tree is drawn at this level up to this far from the camera, and at \
                 the next one beyond. It keeps its order with the other distances."
            } else {
                "The billboard is drawn up to this far from the camera. Beyond it, the tree is \
                 a single triangle. In shadows it ends by 700 m at most."
            },
        );
    }
    label(ui, column, "");
    if ui.wide_button("Default distances##tree_lod") {
        *lod = LodDistances::DEFAULT;
    }
    tooltip(
        ui,
        "The distances that every tree had before they could be set.",
    );
}

fn bark(ui: &Ui, column: f32, params: &mut ConiferParams) {
    label(ui, column, "Colour");
    slider(
        ui,
        "##tree_bark_tone",
        0.0,
        1.0,
        "%.2f",
        &mut params.bark_tone,
    );
    tooltip(ui, "The colour of the bark, from grey to reddish brown.");
    label(ui, column, "Furrows");
    slider(
        ui,
        "##tree_bark_furrows",
        0.0,
        1.0,
        "%.2f",
        &mut params.bark_furrows,
    );
    tooltip(ui, "How deep the furrows of the bark are.");
}
