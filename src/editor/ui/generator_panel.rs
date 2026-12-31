//! The generation panel: parameters, progress and cancellation.

use super::form::Ui;
use super::panels::{count, grid, label, slider, spacing, tooltip, value_column, MAX_SEED};
use crate::editor::EditorState;
use crate::profiler::{
    self,
    heap::{self, Tag},
};
use crate::terrain::{
    generator::{erosion::ErosionParams, generate, hydrology::RiverParams, Preset, Progress},
    map::{TerrainMap, MAX_SIDE_M, MIN_SIDE_M},
    vista::{VistaKind, VistaParams},
};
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
    /// How many generated maps have taken the place of one.
    installed: u32,
}

impl Generation {
    pub fn is_running(&self) -> bool {
        self.job.is_some()
    }
}

/// Starts to generate a map with the settings of the panel.
pub fn start(state: &mut EditorState) {
    let progress = Arc::new(Progress::default());
    let params = state.generator.clone();
    let shared = progress.clone();
    state.generation.failed = false;
    state.generation.job = Some(Job {
        progress,
        worker: thread::Builder::new()
            .name("Map generator".into())
            .spawn(move || {
                let _tag = heap::tagged(Tag::Terrain);
                let _zone = profiler::zone("Generate the map");
                generate(&params, &shared)
            })
            .expect("a thread for the generator"),
    });
}

/// How many generated maps have taken the place of one.
pub fn installed(state: &EditorState) -> u32 {
    state.generation.installed
}

/// The generation settings and the button that starts it.
pub fn settings(ui: &Ui, state: &mut EditorState) {
    let params = &mut state.generator;
    let column = value_column(ui, &["Water level"]);

    ui.separator("Landscape");
    let mut choice = PRESETS
        .iter()
        .position(|&(preset, _)| preset == params.preset)
        .unwrap_or(0);
    label(ui, column, "Type");
    if ui.combo("##landscape", &mut choice, &PRESETS.map(|(_, name)| name)) {
        params.preset = PRESETS[choice].0;
        params.relief_m = params.preset.typical_relief_m();
    }
    tooltip(ui, "Choosing one also sets its usual relief.");
    seed(
        ui,
        column,
        "seed",
        "Another landscape of the same type.",
        &mut params.seed,
    );

    ui.space();
    ui.separator("Map");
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
    spacing(ui, "##spacing", &mut params.step_m);
    grid(ui, params.side_m, params.step_m, false);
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

    ui.space();
    if ui.wide_button("Generate") {
        start(state);
    }
    if state.generation.failed {
        ui.text("The generation failed.");
    }

    // Below the button, which must stay in sight.
    ui.space();
    if ui.section("Erosion", false) {
        erosion(ui, &mut state.generator.erosion);
    }
    if ui.section("Rivers", false) {
        rivers(ui, &mut state.generator.rivers);
    }
    if ui.section("Vista", false) {
        vista(ui, &mut state.generator.vista);
    }
    // What lies beyond the edge follows the panel at once, without generating
    // the map again. The renderer draws it after a pause.
    if state.generator.vista != state.map.vista && !state.generation.is_running() {
        state.map.vista = state.generator.vista;
        state.unsaved = true;
    }
}

/// A seed, with the button that draws another one at its right. `id` tells it from the
/// other seeds of the panel.
fn seed(ui: &Ui, column: f32, id: &str, help: &str, value: &mut u32) {
    label(ui, column, "Seed");
    ui.whole_number(&format!("##{id}"), MAX_SEED, value);
    tooltip(ui, help);
    ui.same_line();
    if ui.button(&format!("Random##{id}")) {
        // Any number that changes from one click to the next. 0 is left out: it is the
        // original vista.
        let time = SystemTime::now().duration_since(UNIX_EPOCH);
        *value = time.map_or(1, |time| 1 + time.subsec_nanos() % 1_000_000);
    }
    tooltip(ui, "Draws another seed.");
}

fn vista(ui: &Ui, params: &mut VistaParams) {
    let column = value_column(ui, &["Shore width", "Foot height", "Blend width"]);
    let mut choice = VistaKind::ALL
        .iter()
        .position(|&(kind, _)| kind == params.kind)
        .unwrap_or(0);
    label(ui, column, "Type");
    if ui.combo(
        "##vista",
        &mut choice,
        &VistaKind::ALL.map(|(_, name)| name),
    ) {
        params.kind = VistaKind::ALL[choice].0;
    }
    tooltip(
        ui,
        "What lies beyond the map. Mountains and hills rise from its edge. Flat is an almost level plain. Water is a sea: Generate lets the map fall under it near its edge.",
    );
    let land = params.kind != VistaKind::Water;
    seed(
        ui,
        column,
        "vista_seed",
        "Another landscape of the same type. 0 is the original one.",
        &mut params.seed,
    );
    {
        let _off = ui.disabled(!land);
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
        let _off = ui.disabled(land);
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
    if ui.wide_button("Default vista") {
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
    if ui.wide_button("Default erosion") {
        *params = ErosionParams::default();
    }
}

fn rivers(ui: &Ui, params: &mut RiverParams) {
    let column = value_column(ui, &["Stream source"]);
    label(ui, column, "River size");
    slider(ui, "##river_size", 0.0, 3.0, "%.2f", &mut params.size);
    tooltip(
        ui,
        "Width of the rivers and of their valleys. 0 makes none.",
    );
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

/// Installs the map of a generation that has ended.
pub fn take_in(state: &mut EditorState) {
    let Some(job) = state.generation.job.take_if(|job| job.worker.is_finished()) else {
        return;
    };
    match job.worker.join() {
        Ok(Some(mut map)) => {
            // A new relief keeps the ground, with its biomes.
            map.ground = state.map.ground.clone();
            // The paint stays where it is on a map of the same size.
            if map.side_m() == state.map.side_m() {
                map.paint = state.map.paint.clone();
            }
            // The roads rest on it.
            let mut roads = state.map.roads.network().clone();
            roads.settle_on(map.side_m());
            map.set_roads(roads);
            // One undo step brings the previous map back.
            state.history.replace(&mut state.map, map);
            // Saving must not overwrite the file of the previous map.
            state.path = None;
            state.mark_replaced();
            state.generation.installed += 1;
        }
        Ok(None) => {}
        Err(_) => state.generation.failed = true,
    }
}

/// Blocks the editor while a map is being generated, then installs it.
pub fn running_dialog(ui: &Ui, state: &mut EditorState) {
    take_in(state);
    let Some(job) = &state.generation.job else {
        return;
    };
    ui.dialog("Generating", || {
        ui.progress(job.progress.fraction());
        if job.progress.is_cancelled() {
            ui.text_dim("Cancelling...");
        } else if ui.button("Cancel") || ui.dismissed() {
            job.progress.cancel();
        }
    });
}
