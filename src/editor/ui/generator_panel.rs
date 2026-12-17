//! The generation panel: parameters, progress and cancellation.

use super::panels::{count, label, slider, tooltip, value_column};
use crate::editor::EditorState;
use crate::terrain::{
    generator::{erosion::ErosionParams, generate, hydrology::RiverParams, Preset, Progress},
    map::{grid_for, TerrainMap, MAX_SIDE_M, MAX_STEP_M, MIN_SIDE_M, MIN_STEP_M},
    vista::{VistaKind, VistaParams},
};
use dear_imgui_rs::{Key, TreeNodeFlags, Ui, WindowFlags};
use std::{
    sync::Arc,
    thread::{self, JoinHandle},
    time::{SystemTime, UNIX_EPOCH},
};

const PRESETS: [(Preset, &str); 3] = [
    (Preset::HighMountains, "High mountains"),
    (Preset::Hills, "Hills"),
    (Preset::Plateau, "Plateau"),
];
const RUNNING_POPUP: &str = "Generating";

/// A generation running on its worker thread.
struct Job {
    progress: Arc<Progress>,
    worker: JoinHandle<Option<TerrainMap>>,
}

/// What the panel keeps between frames.
#[derive(Default)]
pub struct Generation {
    job: Option<Job>,
    failed: bool,
}

impl Generation {
    pub fn is_running(&self) -> bool {
        self.job.is_some()
    }
}

/// The generation settings and the button that starts it.
pub fn settings(ui: &Ui, state: &mut EditorState) {
    let params = &mut state.generator;
    let column = value_column(ui, &["Water level"]);

    ui.separator_with_text("Landscape");
    for (preset, name) in PRESETS {
        // The label shows only the name; the part after ## gives the button
        // its own identity, apart from the vista's button of the same name.
        if ui.radio_button(format!("{name}##landscape"), params.preset == preset) {
            params.preset = preset;
            params.relief_m = preset.typical_relief_m();
        }
    }
    label(ui, column, "Seed");
    ui.set_next_item_width(-1.0);
    let mut seed = params.seed as i32;
    if ui.input_int("##seed", &mut seed) {
        params.seed = seed.max(0) as u32;
    }
    label(ui, column, "");
    if ui.button_with_size("Random seed", [-1.0, 0.0]) {
        // Any number that changes from one click to the next.
        let time = SystemTime::now().duration_since(UNIX_EPOCH);
        params.seed = time.map_or(0, |time| time.subsec_nanos() % 1_000_000);
    }

    ui.spacing();
    ui.separator_with_text("Map");
    let mut side_km = params.side_m / 1000.0;
    label(ui, column, "Size");
    slider(
        ui,
        "##size",
        MIN_SIDE_M / 1000.0,
        MAX_SIDE_M / 1000.0,
        "%.1f km",
        &mut side_km,
    );
    params.side_m = side_km * 1000.0;
    label(ui, column, "Spacing");
    slider(
        ui,
        "##spacing",
        MIN_STEP_M,
        MAX_STEP_M,
        "%.2f m",
        &mut params.step_m,
    );
    let (cells, step_m) = grid_for(params.side_m, params.step_m);
    ui.text_disabled(format!(
        "{samples} x {samples} samples, {step_m:.2} m",
        samples = cells + 1
    ));
    label(ui, column, "Relief");
    slider(
        ui,
        "##relief",
        50.0,
        2_000.0,
        "%.0f m",
        &mut params.relief_m,
    );
    label(ui, column, "Water level");
    slider(ui, "##water", 0.0, 500.0, "%.0f m", &mut params.water_level);

    ui.spacing();
    if ui.button_with_size("Generate", [-1.0, 30.0]) {
        let progress = Arc::new(Progress::default());
        let params = params.clone();
        let shared = progress.clone();
        state.generation.failed = false;
        state.generation.job = Some(Job {
            progress,
            worker: thread::spawn(move || generate(&params, &shared)),
        });
    }
    if state.generation.failed {
        ui.text("The generation failed.");
    }

    // Below the button, which must stay in sight.
    ui.spacing();
    if ui.collapsing_header("Erosion", TreeNodeFlags::empty()) {
        erosion(ui, &mut state.generator.erosion);
    }
    if ui.collapsing_header("Rivers", TreeNodeFlags::empty()) {
        rivers(ui, &mut state.generator.rivers);
    }
    if ui.collapsing_header("Vista", TreeNodeFlags::empty()) {
        vista(ui, &mut state.generator.vista);
    }
    // What lies beyond the edge follows the panel at once, without generating
    // the map again. The renderer draws it after a pause.
    if state.generator.vista != state.map.vista && !state.generation.is_running() {
        state.map.vista = state.generator.vista;
        state.unsaved = true;
    }
}

fn vista(ui: &Ui, params: &mut VistaParams) {
    let column = value_column(ui, &["Shore width", "Foot height", "Blend width"]);
    ui.text("Beyond the map");
    for (index, (kind, name)) in VistaKind::ALL.into_iter().enumerate() {
        if index % 2 == 1 {
            ui.same_line();
        }
        if ui.radio_button(format!("{name}##vista"), params.kind == kind) {
            params.kind = kind;
        }
    }
    tooltip(
        ui,
        "Mountains and hills rise from the edge of the map. Flat is an almost level plain. Water is a sea: Generate lets the map fall under it near its edge.",
    );
    let land = params.kind != VistaKind::Water;
    label(ui, column, "Seed");
    ui.set_next_item_width(-1.0);
    let mut seed = params.seed as i32;
    if ui.input_int("##vista_seed", &mut seed) {
        params.seed = seed.max(0) as u32;
    }
    tooltip(
        ui,
        "Another landscape of the same kind. 0 is the original one.",
    );
    label(ui, column, "");
    if ui.button_with_size("Random vista", [-1.0, 0.0]) {
        let time = SystemTime::now().duration_since(UNIX_EPOCH);
        params.seed = time.map_or(1, |time| 1 + time.subsec_nanos() % 1_000_000);
    }
    {
        let _off = ui.begin_disabled_with_cond(!land);
        let row =
            |name: &str, id: &str, range: (f32, f32), unit: &str, value: &mut f32, help: &str| {
                label(ui, column, name);
                slider(ui, id, range.0, range.1, unit, value);
                tooltip(ui, help);
            };
        row(
            "Height",
            "##vista_height",
            VistaParams::HEIGHT,
            "%.2f",
            &mut params.height,
            "Relief of the ground beyond the map: 1 is the usual one.",
        );
        row(
            "Foot height",
            "##vista_foot",
            VistaParams::FOOT_M,
            "%.0f m",
            &mut params.foot_m,
            "Elevation of its lowest ground above the water level.",
        );
    }
    let row = |name: &str, id: &str, range: (f32, f32), unit: &str, value: &mut f32, help: &str| {
        label(ui, column, name);
        slider(ui, id, range.0, range.1, unit, value);
        tooltip(ui, help);
    };
    row(
        "Scale",
        "##vista_scale",
        VistaParams::SCALE,
        "%.2f",
        &mut params.scale,
        "Size of its features: larger values give broader ranges.",
    );
    row(
        "Roughness",
        "##vista_roughness",
        VistaParams::ROUGHNESS,
        "%.2f",
        &mut params.roughness,
        "Small irregularities of the ground, or of the sea floor.",
    );
    row(
        "Blend width",
        "##vista_blend",
        VistaParams::BLEND,
        "%.2f",
        &mut params.blend,
        "Distance over which the edge of the map joins it: larger values are gentler.",
    );
    {
        let _off = ui.begin_disabled_with_cond(land);
        row(
            "Water depth",
            "##vista_depth",
            VistaParams::DEPTH_M,
            "%.0f m",
            &mut params.depth_m,
            "Depth of the sea beyond the map, under the water level.",
        );
        row(
            "Shore width",
            "##vista_shore",
            VistaParams::SHORE_M,
            "%.0f m",
            &mut params.shore_m,
            "Width of the band where the map falls under the water. It takes effect when the map is generated.",
        );
    }
    if ui.button_with_size("Default vista", [-1.0, 0.0]) {
        *params = VistaParams::default();
    }
}

fn erosion(ui: &Ui, params: &mut ErosionParams) {
    let column = value_column(ui, &["Rock variation"]);
    let setting = |name, id, range: (f32, f32), unit, value: &mut f32, help| {
        label(ui, column, name);
        slider(ui, id, range.0, range.1, unit, value);
        tooltip(ui, help);
    };
    setting(
        "River carving",
        "##carving",
        (0.0, 3.0),
        "%.2f",
        &mut params.carving,
        "How deep rivers cut their valleys.",
    );
    setting(
        "Deposits",
        "##deposition",
        (0.0, 2.0),
        "%.2f",
        &mut params.deposition,
        "How readily rivers drop sediment, which flattens valley floors.",
    );
    setting(
        "Rain",
        "##rain",
        (0.0, 2.0),
        "%.2f",
        &mut params.rain,
        "Raindrops per sample: gullies and fans.",
    );
    setting(
        "Scree angle",
        "##talus",
        (25.0, 60.0),
        "%.0f deg",
        &mut params.talus_deg,
        "Steepest slope that loose rock keeps.",
    );
    label(ui, column, "Scree passes");
    count(ui, "##passes", 0, 100, &mut params.talus_passes);
    tooltip(ui, "How long loose rock slides down at the end.");
    setting(
        "Cliffs",
        "##cliffs",
        (0.0, 1.0),
        "%.2f",
        &mut params.cliffs,
        "1 keeps rock faces standing, 0 lets them crumble.",
    );
    setting(
        "Rock variation",
        "##rock",
        (0.0, 1.0),
        "%.2f",
        &mut params.rock_variation,
        "Hard and soft rock, which breaks up even slopes.",
    );
    setting(
        "Lake depth",
        "##lake",
        (0.5, 20.0),
        "%.1f m",
        &mut params.lake_depth_m,
        "Shallower hollows are filled.",
    );
    if ui.button_with_size("Default erosion", [-1.0, 0.0]) {
        *params = ErosionParams::default();
    }
}

fn rivers(ui: &Ui, params: &mut RiverParams) {
    let column = value_column(ui, &["Stream source"]);
    label(ui, column, "River size");
    slider(ui, "##river_size", 0.0, 3.0, "%.2f", &mut params.size);
    tooltip(ui, "Width of the beds and valley floors. 0 carves none.");
    label(ui, column, "Stream source");
    slider(
        ui,
        "##source",
        0.02,
        2.0,
        "%.2f km2",
        &mut params.source_km2,
    );
    tooltip(ui, "Catchment where a stream begins: smaller is denser.");
}

/// Blocks the editor while a map is being generated, then installs it.
pub fn running_popup(ui: &Ui, state: &mut EditorState) {
    if state.generation.job.is_none() {
        return;
    }
    if !ui.is_popup_open(RUNNING_POPUP) {
        ui.open_popup(RUNNING_POPUP);
    }
    let Some(_popup) = ui
        .begin_modal_popup_config(RUNNING_POPUP)
        .flags(WindowFlags::ALWAYS_AUTO_RESIZE)
        .begin()
    else {
        return;
    };
    if let Some(job) = state.generation.job.take_if(|job| job.worker.is_finished()) {
        match job.worker.join() {
            Ok(Some(mut map)) => {
                // A new relief keeps the tree of the forest.
                map.species = state.map.species;
                // One undo step brings the previous map back.
                state.history.replace(&mut state.map, map);
                // Saving must not overwrite the file of the previous map.
                state.path = None;
                state.mark_replaced();
            }
            Ok(None) => {}
            Err(_) => state.generation.failed = true,
        }
        ui.close_current_popup();
        return;
    }
    let Some(job) = &state.generation.job else {
        return;
    };
    ui.progress_bar(job.progress.fraction())
        .size([320.0, 0.0])
        .build();
    if job.progress.is_cancelled() {
        ui.text_disabled("Cancelling...");
    } else if ui.button("Cancel") || ui.is_key_pressed_with_repeat(Key::Escape, false) {
        job.progress.cancel();
    }
}
