//! The panel of the tree editor: the parameters of the tree, and its export to `.usdz`.

use super::form::{Candidate, Panel, Picture, Thumbnail, Ui};
use super::{
    file_menu::{choose_path, Dialog},
    panels::{
        button_grid, count, heading, label, section, slider, toggle, tooltip, value_column,
        ToolButton, MAX_SEED,
    },
    thumbnails,
};
use crate::{
    ecs::id::MaterialId,
    editor::{
        material_library::MaterialLibrary, texture_library::TextureLibrary,
        tree_editor::TreeEditor, EditorState,
    },
    trees::params::{
        BroadleafParams, ConiferParams, ShrubParams, TreeParams, FIRST_SHRUB_PRESET, FLOWER_SHAPES,
        FRUIT_SHAPES, LEAF_SHAPES, MAX_BRANCHES, MAX_HEIGHT_M, MAX_LIMBS, MAX_SHRUB_BRANCHES,
        MAX_SHRUB_HEIGHT_M, MAX_SHRUB_STEMS, MAX_SIDE_BRANCHES, MAX_SPRAYS, MAX_STEMS, MAX_TWIGS,
        MAX_WHORLS, MIN_HEIGHT_M, MIN_SHRUB_HEIGHT_M, PRESETS, SHRUB_LEAVES,
    },
};
use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
use windows::Win32::Foundation::HWND;

const BUTTON_HEIGHT: f32 = 26.0;

/// The window of the parameters. Returns the material that it asks to open.
pub fn parameters(
    ui: &Ui,
    editor: &mut TreeEditor,
    materials: &MaterialLibrary,
    textures: &TextureLibrary,
) -> Option<MaterialId> {
    let mut open = None;
    ui.panel(Panel::Tree, || {
        if editor.library.opened().is_none() {
            ui.text_dim("No tree is open.");
            return;
        }
        let column = value_column(
            ui,
            &["Branches per whorl", "Sprays per side", "Bark redness"],
        );
        if section(ui, "Species", true) {
            species(ui, column, editor);
        }
        // The two parts of the bark wear their material whatever the kind of tree.
        let mut worn = editor.params.materials();
        let [trunk_worn, branch_worn] = &mut worn;
        let shrub = matches!(editor.params, TreeParams::Shrub(_));
        if section(ui, if shrub { "Stems" } else { "Trunk" }, true) {
            let asked = bark_material(ui, "trunk", trunk_worn, materials, textures);
            open = open.or(asked);
            match &mut editor.params {
                TreeParams::Conifer(params) => trunk(ui, column, params),
                TreeParams::Broadleaf(params) => broadleaf_trunk(ui, column, params),
                TreeParams::Shrub(params) => shrub_stems(ui, column, params),
            }
        }
        match &mut editor.params {
            TreeParams::Broadleaf(params) if section(ui, "Crown", true) => {
                crown(ui, column, params);
            }
            TreeParams::Shrub(params) if section(ui, "Shape", true) => {
                shrub_shape(ui, column, params);
            }
            _ => {}
        }
        if section(ui, "Branches", true) {
            let asked = bark_material(ui, "branch", branch_worn, materials, textures);
            open = open.or(asked);
            match &mut editor.params {
                TreeParams::Conifer(params) => branches(ui, column, params),
                TreeParams::Broadleaf(params) => limbs(ui, column, params),
                TreeParams::Shrub(params) => shrub_branches(ui, column, params),
            }
        }
        if section(ui, "Foliage", true) {
            match &mut editor.params {
                TreeParams::Conifer(params) => foliage(ui, column, params),
                TreeParams::Broadleaf(params) => leaves(ui, column, params),
                TreeParams::Shrub(params) => shrub_leaves(ui, column, params),
            }
        }
        if let TreeParams::Shrub(params) = &mut editor.params {
            if section(ui, "Flowers and fruits", true) {
                accents(ui, column, params);
            }
        }
        for (place, material) in editor.params.materials_mut().into_iter().zip(worn) {
            *place = material;
        }
        export(ui, editor);
    });
    open
}

/// The material of the library that one part of the bark wears. Returns it when it is
/// asked to be opened.
fn bark_material(
    ui: &Ui,
    part: &str,
    worn: &mut Option<MaterialId>,
    library: &MaterialLibrary,
    textures: &TextureLibrary,
) -> Option<MaterialId> {
    let entries = library.entries();
    let found = worn.and_then(|id| entries.iter().position(|entry| entry.id == id));
    // The bark that the tree grows, which has nothing to show, then the materials.
    let generated = Candidate::thumbnailed("Generated bark", Thumbnail::Empty);
    let candidates: Vec<Candidate> = std::iter::once(generated)
        .chain(thumbnails::materials(library, textures))
        .collect();
    let current = match worn {
        None => Ok(0),
        Some(_) => found.map(|found| found + 1).ok_or("Missing material"),
    };
    heading(ui, "Material");
    let mut open = None;
    if let Some(found) = found {
        ui.same_line();
        if ui.icon_button(&format!("Edit##tree_{part}_material"), Picture::Edit) {
            open = Some(entries[found].id);
        }
        tooltip(ui, "Open the material.");
        ui.same_line();
        if ui.icon_button(&format!("Remove##tree_{part}_material"), Picture::Clear) {
            *worn = None;
        }
        tooltip(
            ui,
            "Take the material off: the tree grows a bark of its own.",
        );
    }
    let id = format!("##tree_{part}_material");
    if let Some(picked) = ui.reference(&id, "Select a material", &candidates, current) {
        *worn = picked.checked_sub(1).map(|at| entries[at].id);
    }
    tooltip(
        ui,
        "The material of the library that this bark wears. Without one, the tree grows a \
         bark of its own.",
    );
    open
}

fn species(ui: &Ui, column: f32, editor: &mut TreeEditor) {
    let [trees, shrubs] = [0, FIRST_SHRUB_PRESET]
        .map(|first| -> [_; FIRST_SHRUB_PRESET] { std::array::from_fn(|i| PRESETS[first + i]) });
    for (title, id, presets) in [
        ("Trees", "##species_trees", trees),
        ("Shrubs", "##species_shrubs", shrubs),
    ] {
        heading(ui, title);
        let buttons = presets.map(|(name, params)| ToolButton {
            name,
            help: "Start again from this kind of tree or shrub.",
            active: editor.params == params.wearing(&editor.params),
            icon: None,
        });
        if let Some(picked) = button_grid(ui, id, buttons, BUTTON_HEIGHT) {
            editor.params = presets[picked].1.wearing(&editor.params);
            editor.frame();
        }
    }
    let seed = editor.params.seed_mut();
    label(ui, column, "Seed");
    ui.whole_number("##tree_seed", MAX_SEED, seed);
    tooltip(
        ui,
        "Every random choice follows from it: the same seed grows the same tree.",
    );
    ui.same_line();
    let random = ui.icon_button("Random seed##tree", Picture::Dice);
    tooltip(ui, "Draw another seed.");
    if random {
        // Any number that changes from one click to the next.
        let time = SystemTime::now().duration_since(UNIX_EPOCH);
        *seed = time.map_or(0, |time| time.subsec_nanos() % 1_000_000);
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

/// A slider of a fraction, with its name and what it does.
fn fraction(ui: &Ui, column: f32, name: &str, id: &str, value: &mut f32, help: &str) {
    label(ui, column, name);
    slider(ui, id, 0.0, 1.0, "%.2f", value);
    tooltip(ui, help);
}

fn broadleaf_trunk(ui: &Ui, column: f32, params: &mut BroadleafParams) {
    label(ui, column, "Height");
    let height = &mut params.height_m;
    slider(
        ui,
        "##tree_height",
        MIN_HEIGHT_M,
        MAX_HEIGHT_M,
        "%.1f m",
        height,
    );
    tooltip(ui, "Height of the tree, in metres.");
    label(ui, column, "Base radius");
    let radius = &mut params.base_radius_m;
    slider(ui, "##tree_radius", 0.03, 2.0, "%.2f m", radius);
    tooltip(ui, "Radius of the trunk above the roots.");
    label(ui, column, "Taper");
    slider(ui, "##tree_taper", 0.0, 0.95, "%.2f", &mut params.taper);
    tooltip(ui, "How much of its radius the trunk loses on the way up.");
    fraction(
        ui,
        column,
        "Root flare",
        "##tree_flare",
        &mut params.flare,
        "How much the trunk widens at its foot.",
    );
    label(ui, column, "Lean");
    slider(ui, "##tree_lean", 0.0, 0.4, "%.2f", &mut params.lean);
    tooltip(
        ui,
        "How far the top leans away from the foot, as a fraction of the height.",
    );
    fraction(
        ui,
        column,
        "Winding",
        "##tree_sinuosity",
        &mut params.sinuosity,
        "How much the trunk winds on its way up.",
    );
    fraction(
        ui,
        column,
        "Leader",
        "##tree_leader",
        &mut params.leader,
        "How far up the crown the trunk carries on as one: at 0 it forks into limbs where \
         the crown starts.",
    );
    label(ui, column, "Trunks");
    count(ui, "##tree_stems", 1, MAX_STEMS, &mut params.stems);
    tooltip(ui, "The trunks that rise from one foot.");
    // The bark that the tree grows: not seen under two materials of the library.
    let worn = params.trunk_material.is_some() && params.branch_material.is_some();
    let _greyed = ui.disabled(worn);
    fraction(
        ui,
        column,
        "Bark whiteness",
        "##tree_bark_white",
        &mut params.bark_white,
        "Of the generated bark: from grey to the white of a birch, marked with black.",
    );
    fraction(
        ui,
        column,
        "Bark furrows",
        "##tree_bark_furrows",
        &mut params.bark_furrows,
        "How deep the furrows of the generated bark are.",
    );
}

fn crown(ui: &Ui, column: f32, params: &mut BroadleafParams) {
    label(ui, column, "Bare trunk");
    let start = &mut params.crown_start;
    slider(ui, "##tree_crown_start", 0.05, 0.8, "%.2f", start);
    tooltip(ui, "The fraction of the height under the first limb.");
    label(ui, column, "Width");
    let width = &mut params.crown_width;
    slider(ui, "##tree_crown_width", 0.2, 1.3, "%.2f", width);
    tooltip(
        ui,
        "The diameter of the crown, as a fraction of the height.",
    );
    label(ui, column, "Widest at");
    let widest = &mut params.crown_widest;
    slider(ui, "##tree_crown_widest", 0.1, 0.9, "%.2f", widest);
    tooltip(
        ui,
        "How high in the crown it is widest: low for an egg shape, high for a vase.",
    );
}

fn limbs(ui: &Ui, column: f32, params: &mut BroadleafParams) {
    label(ui, column, "Limbs");
    count(ui, "##tree_limbs", 3, MAX_LIMBS, &mut params.limbs);
    tooltip(ui, "The big branches that leave the trunk.");
    label(ui, column, "Angle");
    let angle = &mut params.limb_angle_deg;
    slider(ui, "##tree_limb_angle", 15.0, 100.0, "%.0f deg", angle);
    tooltip(
        ui,
        "Between a low limb and the trunk: 90 is level. High limbs rise more steeply.",
    );
    fraction(
        ui,
        column,
        "Upturn",
        "##tree_upward",
        &mut params.upward,
        "How much the limbs turn upward as they grow.",
    );
    let mut opposite = params.opposite == 1;
    toggle(ui, column, "Opposite", "##tree_opposite", &mut opposite);
    tooltip(
        ui,
        "Branches and leaves in opposite pairs, as on a maple, or one after the other, as \
         on a birch.",
    );
    params.opposite = u32::from(opposite);
    label(ui, column, "Side branches");
    let side = &mut params.side_branches;
    count(ui, "##tree_side_branches", 2, MAX_SIDE_BRANCHES, side);
    tooltip(ui, "The branches along one limb.");
    label(ui, column, "Twigs");
    count(ui, "##tree_twigs", 1, MAX_TWIGS, &mut params.twigs);
    tooltip(ui, "The twigs along one branch.");
    fraction(
        ui,
        column,
        "Droop",
        "##tree_droop",
        &mut params.droop,
        "How much the twigs hang.",
    );
    fraction(
        ui,
        column,
        "Gnarl",
        "##tree_gnarl",
        &mut params.gnarl,
        "How irregular the branches are.",
    );
}

fn leaves(ui: &Ui, column: f32, params: &mut BroadleafParams) {
    label(ui, column, "Leaf");
    let mut shape = params.leaf_shape as usize;
    ui.combo("##tree_leaf_shape", &mut shape, &LEAF_SHAPES);
    tooltip(ui, "The shape of the leaves.");
    params.leaf_shape = shape as u32;
    label(ui, column, "Leaf size");
    let size = &mut params.leaf_size_cm;
    slider(ui, "##tree_leaf_size", 3.0, 25.0, "%.1f cm", size);
    tooltip(ui, "The length of a leaf. It sizes the bunches of leaves.");
    label(ui, column, "Density");
    slider(ui, "##tree_density", 0.1, 1.0, "%.2f", &mut params.density);
    tooltip(
        ui,
        "How full the foliage is. Lower values leave fewer bunches.",
    );
    fraction(
        ui,
        column,
        "Hanging",
        "##tree_leaf_hang",
        &mut params.leaf_hang,
        "From leaves spread flat to leaves that hang.",
    );
    fraction(
        ui,
        column,
        "Tone",
        "##tree_tone",
        &mut params.tone,
        "The green of the leaves, from dark to light yellow-green.",
    );
    fraction(
        ui,
        column,
        "Autumn",
        "##tree_autumn",
        &mut params.autumn,
        "How far the leaves have turned: yellow for a birch, orange and red for a maple.",
    );
}

fn shrub_stems(ui: &Ui, column: f32, params: &mut ShrubParams) {
    label(ui, column, "Stems");
    let stems = &mut params.stems;
    count(ui, "##shrub_stems", 1, MAX_SHRUB_STEMS, stems);
    tooltip(ui, "The stems that rise from the foot of the shrub.");
    label(ui, column, "Foot radius");
    let foot = &mut params.foot_radius_m;
    slider(ui, "##shrub_foot", 0.0, 2.0, "%.2f m", foot);
    tooltip(ui, "The patch of ground that the stems rise from.");
    label(ui, column, "Thickness");
    let radius = &mut params.stem_radius_m;
    slider(ui, "##shrub_radius", 0.003, 0.2, "%.3f m", radius);
    tooltip(ui, "Radius of a stem at its foot.");
    label(ui, column, "Opening");
    let angle = &mut params.stem_angle_deg;
    slider(ui, "##shrub_angle", 0.0, 85.0, "%.0f deg", angle);
    tooltip(
        ui,
        "Between an outer stem and the vertical where it leaves the ground.",
    );
    fraction(
        ui,
        column,
        "Arching",
        "##shrub_arch",
        &mut params.arch,
        "How much the stems bend over under their weight.",
    );
    fraction(
        ui,
        column,
        "Gnarl",
        "##shrub_gnarl",
        &mut params.gnarl,
        "How irregular the stems and branches are.",
    );
    // The bark that the shrub grows: not seen under two materials of the library.
    let worn = params.trunk_material.is_some() && params.branch_material.is_some();
    let _greyed = ui.disabled(worn);
    fraction(
        ui,
        column,
        "Bark redness",
        "##shrub_bark_tone",
        &mut params.bark_tone,
        "Of the generated bark: from grey brown to the red of a dogwood.",
    );
    fraction(
        ui,
        column,
        "Bark furrows",
        "##shrub_bark_furrows",
        &mut params.bark_furrows,
        "How deep the furrows of the generated bark are.",
    );
}

fn shrub_shape(ui: &Ui, column: f32, params: &mut ShrubParams) {
    label(ui, column, "Height");
    let height = &mut params.height_m;
    slider(
        ui,
        "##tree_height",
        MIN_SHRUB_HEIGHT_M,
        MAX_SHRUB_HEIGHT_M,
        "%.2f m",
        height,
    );
    tooltip(ui, "Height of the shrub, in metres.");
    label(ui, column, "Width");
    let spread = &mut params.spread;
    slider(ui, "##shrub_spread", 0.4, 5.0, "%.2f", spread);
    tooltip(
        ui,
        "The diameter of the shrub, as a multiple of its height.",
    );
    label(ui, column, "Widest at");
    let widest = &mut params.widest;
    slider(ui, "##shrub_widest", 0.1, 0.9, "%.2f", widest);
    tooltip(ui, "How high the shrub is widest.");
}

fn shrub_branches(ui: &Ui, column: f32, params: &mut ShrubParams) {
    label(ui, column, "Side branches");
    let side = &mut params.side_branches;
    count(ui, "##shrub_branches", 0, MAX_SHRUB_BRANCHES, side);
    tooltip(ui, "The branches along one stem.");
    label(ui, column, "Twigs");
    count(ui, "##shrub_twigs", 1, MAX_TWIGS, &mut params.twigs);
    tooltip(ui, "The twigs along one branch.");
}

fn shrub_leaves(ui: &Ui, column: f32, params: &mut ShrubParams) {
    label(ui, column, "Leaf");
    let mut shape = params.leaf_shape as usize;
    ui.combo("##shrub_leaf_shape", &mut shape, &SHRUB_LEAVES);
    tooltip(ui, "The shape of the leaves.");
    params.leaf_shape = shape as u32;
    label(ui, column, "Leaf size");
    let size = &mut params.leaf_size_cm;
    slider(ui, "##shrub_leaf_size", 0.5, 60.0, "%.1f cm", size);
    tooltip(
        ui,
        "The length of a needle, of a leaf or of a whole compound leaf. It sizes the cards \
         of foliage.",
    );
    label(ui, column, "Density");
    slider(ui, "##tree_density", 0.1, 1.0, "%.2f", &mut params.density);
    tooltip(
        ui,
        "How full the foliage is. Lower values leave fewer cards.",
    );
    fraction(
        ui,
        column,
        "Hanging",
        "##shrub_leaf_hang",
        &mut params.leaf_hang,
        "From leaves spread toward the light to leaves and twigs that hang.",
    );
    fraction(
        ui,
        column,
        "Tone",
        "##tree_tone",
        &mut params.tone,
        "The green of the leaves, from dark to light.",
    );
    fraction(
        ui,
        column,
        "Autumn",
        "##tree_autumn",
        &mut params.autumn,
        "How far the leaves have turned to their colour of autumn.",
    );
}

fn accents(ui: &Ui, column: f32, params: &mut ShrubParams) {
    label(ui, column, "Flower");
    let mut flower = params.flower_shape as usize;
    ui.combo("##shrub_flower_shape", &mut flower, &FLOWER_SHAPES);
    tooltip(ui, "What the flowers look like.");
    params.flower_shape = flower as u32;
    fraction(
        ui,
        column,
        "Flowers",
        "##shrub_flowers",
        &mut params.flowers,
        "The share of the outer twigs that end in a flower.",
    );
    label(ui, column, "Fruit");
    let mut fruit = params.fruit_shape as usize;
    ui.combo("##shrub_fruit_shape", &mut fruit, &FRUIT_SHAPES);
    tooltip(ui, "What the fruits look like.");
    params.fruit_shape = fruit as u32;
    fraction(
        ui,
        column,
        "Fruits",
        "##shrub_fruits",
        &mut params.fruits,
        "The share of the other outer twigs that end in fruits.",
    );
}

fn export(ui: &Ui, editor: &mut TreeEditor) {
    if ui.wide_button("Export .usdz...") {
        editor.export_asked = true;
    }
    tooltip(
        ui,
        "The three levels of detail of the tree, its materials and their pictures in one \
         file, with y up and in metres.",
    );
    if let Some(report) = &editor.export_report {
        ui.text_wrapped(report);
    }
}

/// Asks for the file of an export and writes it. Call it between frames, as the
/// file dialog runs a message loop of its own.
pub fn perform(hwnd: HWND, state: &mut EditorState) -> Result<(), String> {
    if !std::mem::take(&mut state.tree_editor.export_asked) {
        return Ok(());
    }
    let editor = &mut state.tree_editor;
    let suggested = editor.exported.clone().unwrap_or_else(|| {
        let name = editor.library.opened().unwrap_or("tree");
        PathBuf::from(format!("{name}.usdz"))
    });
    let kind = ("USD package", ["usdz"].as_slice());
    choose_path(hwnd, Dialog::Save, Some(&suggested), kind).and_then(|path| {
        path.map_or(Ok(()), |path| {
            editor
                .export_to(&path)
                .map_err(|error| format!("Could not export {}\n\n{error}", path.display()))
        })
    })
}
