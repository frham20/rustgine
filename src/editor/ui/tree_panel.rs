//! The panel of the tree editor: the parameters of the tree.

use super::panels::{
    button_grid, count, format, label, section, slider, tooltip, value_column, ToolButton,
};
use crate::{
    biomes::biome::{Biome, BiomeTree},
    editor::tree_editor::TreeEditor,
    trees::{
        lod::{LodDistances, LEVEL_NAMES},
        params::{
            ConiferParams, MAX_BRANCHES, MAX_HEIGHT_M, MAX_SPRAYS, MAX_WHORLS, MIN_HEIGHT_M,
            PRESETS,
        },
    },
};
use dear_imgui_rs::{SliderFlags, Ui, WindowFlags, WindowKey};
use std::time::{SystemTime, UNIX_EPOCH};

const BUTTON_HEIGHT: f32 = 26.0;

/// The window of the parameters. `on_map` is the biome of the map, whose tree
/// the panel can replace; the result says whether it did.
pub fn parameters(
    ui: &Ui,
    key: &WindowKey,
    open: &mut bool,
    editor: &mut TreeEditor,
    on_map: &mut Biome,
) -> bool {
    let mut replaced = false;
    if !*open {
        return replaced;
    }
    ui.window(key)
        .opened(open)
        .flags(WindowFlags::NO_COLLAPSE)
        .build(|| {
            let column = value_column(ui, &["Branches per whorl", "Sprays per side"]);
            if section(ui, "Species", true) {
                species(ui, column, editor);
            }
            if section(ui, "On the map", true) {
                replaced = use_on_map(ui, editor, on_map);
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

/// The tree of the forest, and the button that makes it the one being edited.
/// The biome keeps the rest of what it has: the grass, the heights and the share.
fn use_on_map(ui: &Ui, editor: &TreeEditor, on_map: &mut Biome) -> bool {
    let edited = editor.tree();
    let current = on_map.first_tree();
    match current {
        Some(tree) => ui.text_wrapped(format!("The forest of the map grows: {}.", tree.name)),
        None => ui.text_wrapped("The map has no tree, so no forest."),
    }
    let _same = ui.begin_disabled_with_cond(
        current.is_some_and(|tree| (tree.params, tree.lod) == (edited.params, edited.lod)),
    );
    let pressed = ui.button_with_size("Use on the map##tree", [-1.0, 0.0]);
    tooltip(
        ui,
        "Every tree of the map, grown by the forest or planted, takes the shape of this tree. \
         Each keeps its own height. Save the map to keep it.",
    );
    if pressed {
        let name = match editor.library.name.trim() {
            "" => edited.params.preset_name().unwrap_or("Tree"),
            saved => saved,
        };
        let mut tree = current
            .cloned()
            .unwrap_or_else(|| BiomeTree::new(name, edited.params));
        tree.name = name.to_string();
        tree.params = edited.params;
        tree.lod = edited.lod;
        on_map.trees = vec![tree];
    }
    pressed
}

fn species(ui: &Ui, column: f32, editor: &mut TreeEditor) {
    let buttons = PRESETS.map(|(name, params)| ToolButton {
        name,
        help: "Start again from this kind of tree.",
        active: editor.params == params,
        icon: None,
    });
    if let Some(picked) = button_grid(ui, &buttons, ui.content_region_avail()[0], BUTTON_HEIGHT) {
        editor.params = PRESETS[picked].1;
        editor.frame();
    }
    let params = &mut editor.params;
    label(ui, column, "Seed");
    ui.set_next_item_width(-1.0);
    let mut seed = params.seed as i32;
    if ui.input_int("##tree_seed", &mut seed) {
        params.seed = seed.max(0) as u32;
    }
    tooltip(
        ui,
        "Every random choice follows from it: the same seed grows the same tree.",
    );
    label(ui, column, "");
    if ui.button_with_size("Random seed##tree", [-1.0, 0.0]) {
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

/// How far each level of the tree is drawn on the map, in the Scene and in the
/// Biomes workspace. The preview is not affected: its drop-down picks a level.
fn distances(ui: &Ui, column: f32, lod: &mut LodDistances) {
    for (level, name) in LEVEL_NAMES.into_iter().enumerate() {
        let [min, max] = lod.bounds(level);
        let mut end = lod.ends_m[level];
        label(ui, column, &format!("{name} ends"));
        ui.set_next_item_width(-1.0);
        if ui
            .slider_config(format!("##tree_lod_end{level}"), min, max)
            .flags(SliderFlags::ALWAYS_CLAMP)
            .display_format(format("%.0f m"))
            .build(&mut end)
        {
            lod.set(level, end);
        }
        tooltip(
            ui,
            if level + 1 < LEVEL_NAMES.len() {
                "The tree is drawn at this level up to this far from the camera, and at \
                 the next one beyond. It keeps its order with the other distances."
            } else {
                "The crossed cards are drawn up to this far from the camera. Beyond it, the tree is \
                 a single triangle. In shadows they end by 700 m at most."
            },
        );
    }
    label(ui, column, "");
    if ui.button_with_size("Default distances##tree_lod", [-1.0, 0.0]) {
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
