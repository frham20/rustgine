//! The generation panel: parameters, progress and cancellation.
//!
//! Only the basic settings so far. The full panel (chantier F) is not written
//! yet: erosion, for one, keeps its default values.

use super::{
    panels::{label, value_column},
    EditorState,
};
use crate::terrain::{
    generator::{generate, Preset, Progress},
    map::{grid_for, TerrainMap, MAX_SIDE_M, MAX_STEP_M, MIN_SIDE_M, MIN_STEP_M},
};
use dear_imgui_rs::{Key, NumericFormat, SliderFlags, Ui, WindowFlags, WindowKey};
use std::{
    sync::Arc,
    thread::{self, JoinHandle},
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

/// Draws the panel window and the progress popup, once per frame.
pub fn draw(ui: &Ui, key: &WindowKey, open: &mut bool, state: &mut EditorState) {
    if *open {
        ui.window(key)
            .opened(open)
            .flags(WindowFlags::NO_COLLAPSE)
            .build(|| settings(ui, state));
    }
    running_popup(ui, state);
}

fn settings(ui: &Ui, state: &mut EditorState) {
    let params = &mut state.generator;
    let column = value_column(ui, &["Water level"]);

    ui.separator_with_text("Landscape");
    for (preset, name) in PRESETS {
        if ui.radio_button(name, params.preset == preset) {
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
}

/// Blocks the editor while a map is being generated, then installs it.
fn running_popup(ui: &Ui, state: &mut EditorState) {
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
            Ok(Some(map)) => {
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

fn slider(ui: &Ui, id: &str, min: f32, max: f32, unit: &'static str, value: &mut f32) {
    ui.set_next_item_width(-1.0);
    ui.slider_config(id, min, max)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(NumericFormat::new(unit).expect("valid slider format"))
        .build(value);
}
