//! The panels of the tree editor: the parameters of the tree, and the settings
//! of its preview with the facts of the mesh.

use super::panels::{
    button_grid, count, label, section, slider, toggle, tooltip, value_column, ToolButton,
};
use crate::{
    editor::tree_editor::{Shown, TreeEditor},
    trees::{
        params::{
            ConiferParams, MAX_BRANCHES, MAX_HEIGHT_M, MAX_SPRAYS, MAX_WHORLS, MIN_HEIGHT_M,
            PRESETS,
        },
        view::ViewMode,
    },
};
use dear_imgui_rs::{Ui, WindowFlags, WindowKey};
use std::time::{SystemTime, UNIX_EPOCH};

const BUTTON_HEIGHT: f32 = 26.0;
const LEVELS: [(Shown, &str, &str); 4] = [
    (Shown::Lod0, "LOD 0", "The full tree."),
    (Shown::Lod1, "LOD 1", "A lighter mesh of the same tree."),
    (
        Shown::Lod2,
        "LOD 2",
        "A much lighter mesh of the same tree.",
    ),
    (
        Shown::Billboard,
        "Billboard",
        "Two crossed cards with pictures of the tree.",
    ),
];
const VIEW_MODES: [(ViewMode, &str, &str); 3] = [
    (ViewMode::Lit, "Lit", "The tree as it is lit."),
    (
        ViewMode::Wireframe,
        "Wireframe",
        "The lit tree, dimmed, under the edges of its triangles.",
    ),
    (
        ViewMode::Skeleton,
        "Skeleton",
        "The trunk and the branches as lines.",
    ),
];

/// The window of the parameters. `on_map` is the tree that the forest of the map
/// grows; the result says whether the panel replaced it.
pub fn parameters(
    ui: &Ui,
    key: &WindowKey,
    open: &mut bool,
    editor: &mut TreeEditor,
    on_map: &mut ConiferParams,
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
                replaced = use_on_map(ui, &editor.params, on_map);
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
        });
    replaced
}

/// The tree of the forest, and the button that makes it the one being edited.
fn use_on_map(ui: &Ui, edited: &ConiferParams, on_map: &mut ConiferParams) -> bool {
    let name = on_map.preset_name().unwrap_or("A tree of its own");
    ui.text_wrapped(format!("The forest of the map grows: {name}."));
    let edited = edited.clamped();
    let _same = ui.begin_disabled_with_cond(edited == *on_map);
    let pressed = ui.button_with_size("Use on the map##tree", [-1.0, 0.0]);
    tooltip(
        ui,
        "Every tree of the map, grown by the forest or planted, takes the shape of this tree. \
         Each keeps its own height. Save the map to keep it.",
    );
    if pressed {
        *on_map = edited;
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

/// The window of the preview's settings and of the facts of the mesh.
pub fn view_settings(ui: &Ui, key: &WindowKey, open: &mut bool, editor: &mut TreeEditor) {
    if !*open {
        return;
    }
    ui.window(key)
        .opened(open)
        .flags(WindowFlags::NO_COLLAPSE)
        .build(|| {
            let column = value_column(ui, &["Sun elevation", "Needle cards"]);
            if section(ui, "View", true) {
                view(ui, column, editor);
            }
            if section(ui, "Infos", true) {
                infos(ui, column, editor);
            }
        });
}

fn view(ui: &Ui, column: f32, editor: &mut TreeEditor) {
    let buttons = VIEW_MODES.map(|(mode, name, help)| ToolButton {
        name,
        help,
        active: editor.view.mode == mode,
        icon: None,
    });
    if let Some(picked) = button_grid(ui, &buttons, ui.content_region_avail()[0], BUTTON_HEIGHT) {
        editor.view.mode = VIEW_MODES[picked].0;
    }
    ui.spacing();
    ui.text_disabled("Level of detail");
    let buttons = LEVELS.map(|(shown, name, help)| ToolButton {
        name,
        help,
        active: editor.shown == shown,
        icon: None,
    });
    if let Some(picked) = button_grid(ui, &buttons, ui.content_region_avail()[0], BUTTON_HEIGHT) {
        editor.shown = LEVELS[picked].0;
    }
    ui.spacing();
    label(ui, column, "Sun azimuth");
    slider(
        ui,
        "##tree_sun_azimuth",
        0.0,
        360.0,
        "%.0f deg",
        &mut editor.view.sun_azimuth_deg,
    );
    label(ui, column, "Sun elevation");
    slider(
        ui,
        "##tree_sun_elevation",
        5.0,
        85.0,
        "%.0f deg",
        &mut editor.view.sun_elevation_deg,
    );
    toggle(
        ui,
        column,
        "Ground",
        "##tree_ground",
        &mut editor.view.ground,
    );
    tooltip(ui, "The ground and the shadow under the tree.");
    toggle(
        ui,
        column,
        "Turntable",
        "##tree_turntable",
        &mut editor.turntable,
    );
    tooltip(ui, "The tree turns on its own.");
    label(ui, column, "");
    if ui.button_with_size("Frame the tree", [-1.0, 0.0]) {
        editor.frame();
    }
    tooltip(
        ui,
        "Back to a view of the whole tree. F does the same over the preview.",
    );
}

fn infos(ui: &Ui, column: f32, editor: &TreeEditor) {
    let mesh = editor.mesh();
    let info = |name: &str, value: String| {
        ui.text_disabled(name);
        ui.same_line_with_pos(column);
        ui.text(value);
    };
    info("Height", format!("{:.1} m", mesh.max.y));
    info("Crown width", format!("{:.1} m", mesh.crown_diameter()));
    info("Triangles", mesh.triangle_count().to_string());
    info("Needle cards", mesh.card_count().to_string());
    info("Vertices", mesh.vertices.len().to_string());
}
