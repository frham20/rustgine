//! The HDR group of the Settings panel, and the window with the patterns that
//! calibrate it.

use super::form::{Panel, Ui};
use super::panels::{label, logarithmic, slider, tooltip, value_column};
use crate::{
    display::{
        HdrLevels, HdrSettings, MAX_PEAK_NITS, MAX_WHITE_NITS, MIN_PEAK_NITS, MIN_WHITE_NITS,
    },
    renderer::{CalibrationPatch, Renderer},
};

/// The luminances of the steps, in nits. 203 is the reference white of HDR video.
const STEPS: [f32; 6] = [100.0, 203.0, 400.0, 600.0, 1000.0, 4000.0];
/// Far above any display, so that the screen clips it to its own peak.
const CLIPPED_NITS: f32 = 10_000.0;
const RAMP_STEPS: usize = 32;
const SWATCH: [f32; 2] = [64.0, 48.0];

/// The group of settings, drawn inside the Settings panel. `calibrating` tells
/// whether the calibration window is open.
pub fn settings(ui: &Ui, renderer: &mut Renderer, calibrating: &mut bool) {
    let output = renderer.output();
    let (levels, display) = renderer.hdr_levels();
    let column = value_column(ui, &["Interface white", "Peak luminance", "Scene white"]);
    label(ui, column, "Output");
    ui.text(if output.hdr { "HDR scRGB" } else { "SDR sRGB" });
    tooltip(
        ui,
        "How the window reaches the screen. It follows the screen that the window is on and the HDR setting of Windows, within a second.",
    );
    if !output.hdr {
        ui.text_wrapped(
            "The screen of this window is not in HDR. Turn on \"Use HDR\" for it in the display settings of Windows and these settings apply, without a restart.",
        );
    }
    let _disabled = ui.disabled(!output.hdr);
    let mut set = HdrSettings::default();
    let mut changed = false;
    let white = |ui: &Ui, name: &str, id: &str, value: f32, tip: &str| -> Option<f32> {
        label(ui, column, name);
        let mut nits = value;
        slider(
            ui,
            id,
            MIN_WHITE_NITS,
            MAX_WHITE_NITS,
            "%.0f nits",
            &mut nits,
        );
        tooltip(ui, tip);
        (nits != value).then_some(nits)
    };
    if let Some(nits) = white(
        ui,
        "Interface white",
        "##hdr_interface_white",
        levels.interface_white,
        "The luminance of the white of the tools and the names over the view. Windows sets that of the panels. Windows' own SDR content brightness is the start value.",
    ) {
        set.interface_white = Some(nits);
        changed = true;
    }
    if let Some(nits) = white(
        ui,
        "Scene white",
        "##hdr_scene_white",
        levels.scene_white,
        "The luminance that the scene gives to a white surface lit like paper. Everything of the scene scales with it.",
    ) {
        set.scene_white = Some(nits);
        changed = true;
    }
    label(ui, column, "Peak luminance");
    // A screen that is not in HDR has no peak to show.
    let shown = levels.peak.max(MIN_PEAK_NITS);
    let mut peak = shown;
    logarithmic(
        ui,
        "##hdr_peak",
        MIN_PEAK_NITS,
        MAX_PEAK_NITS,
        "%.0f nits",
        &mut peak,
    );
    tooltip(
        ui,
        "The brightest luminance that the scene reaches. The screen reports it, and highlights ease toward it above 55% of it. Use the calibration to check it.",
    );
    if peak != shown {
        set.peak = Some(peak);
        changed = true;
    }
    if changed {
        let current = renderer.hdr_settings();
        current.interface_white = set.interface_white.or(current.interface_white);
        current.scene_white = set.scene_white.or(current.scene_white);
        current.peak = set.peak.or(current.peak);
    }
    label(ui, column, "Calibration");
    ui.checkbox("##hdr_calibrate", calibrating);
    tooltip(ui, "Opens the patterns that show the luminances.");
    if output.hdr {
        ui.text_wrapped(format!(
            "Windows gives {:.0} nits to white and the screen reports a peak of {:.0} nits. Reset HDR goes back to them.",
            display.interface_white, display.peak
        ));
    }
    if ui.wide_button("Reset HDR") {
        *renderer.hdr_settings() = HdrSettings::default();
    }
}

/// Adds `nits` over `rect`, which is in pixels, unless the interface has not placed it
/// yet.
fn fill(patches: &mut Vec<CalibrationPatch>, rect: Option<[f32; 4]>, nits: f32) {
    if let Some(rect) = rect {
        patches.push(CalibrationPatch {
            rect: rect.map(|edge| edge.round() as i32),
            nits,
        });
    }
}

/// The patterns, in a panel of their own over the view. The luminances are asked of the
/// renderer, because the interface cannot draw above the white of the paper: it leaves
/// room for them.
pub fn calibration(ui: &Ui, renderer: &mut Renderer, open: &mut bool) {
    if !*open {
        return;
    }
    let output = renderer.output();
    let (levels, _) = renderer.hdr_levels();
    let mut patches = Vec::new();
    ui.panel(Panel::Calibration, || {
        if !output.hdr {
            ui.text_wrapped("The screen of the editor is not in HDR.");
        } else {
            patterns(ui, &levels, &mut patches);
        }
        if ui.button("Close") {
            *open = false;
        }
    });
    renderer.show_calibration(patches);
}

fn patterns(ui: &Ui, levels: &HdrLevels, patches: &mut Vec<CalibrationPatch>) {
    let names = STEPS.map(|nits| format!("{nits:.0}")).join(", ");
    ui.text_dim(format!("Luminance steps: {names} nits"));
    for (index, nits) in STEPS.into_iter().enumerate() {
        if index > 0 {
            ui.same_line();
        }
        fill(patches, ui.patch(&format!("step{index}"), SWATCH), nits);
    }
    ui.text_wrapped(
        "Each step should be brighter than the one before it. The brightest ones merge where the screen reaches its peak.",
    );
    ui.separator("");
    ui.text_dim("Interface white, scene white");
    fill(
        patches,
        ui.patch("interface_white", SWATCH),
        levels.interface_white,
    );
    ui.same_line();
    fill(patches, ui.patch("scene_white", SWATCH), levels.scene_white);
    ui.text_wrapped("The two squares match when the two whites are set to the same level.");
    ui.separator("");
    ui.text_dim("Peak luminance");
    let outer = ui.patch("peak", [SWATCH[0] * 3.0, SWATCH[1] * 2.0]);
    let inner = outer.map(|[left, top, right, bottom]| {
        let (x, y) = ((right - left) * 0.25, (bottom - top) * 0.25);
        [left + x, top + y, right - x, bottom - y]
    });
    fill(patches, outer, CLIPPED_NITS);
    fill(patches, inner, levels.peak);
    ui.text_wrapped(
        "Raise the peak luminance until the inner square disappears into the one around it, and no further.",
    );
    ui.separator("");
    ui.text_dim("Ramp up to the peak");
    if let Some([left, top, right, bottom]) = ui.patch("ramp", [SWATCH[0] * 6.0, SWATCH[1] * 0.75])
    {
        let edge = |step: usize| left + (right - left) * step as f32 / RAMP_STEPS as f32;
        for step in 0..RAMP_STEPS {
            let x = (step + 1) as f32 / RAMP_STEPS as f32;
            let rect = [edge(step), top, edge(step + 1), bottom];
            fill(patches, Some(rect), levels.peak * x * x);
        }
    }
    ui.text_wrapped(
        "Every step is brighter than the last. If the end merges, the peak is too high.",
    );
}
