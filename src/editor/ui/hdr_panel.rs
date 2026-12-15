//! The HDR group of the Settings panel, and the window with the patterns that
//! calibrate it.

use super::panels::{label, logarithmic, slider, tooltip, value_column};
use crate::{
    display::{HdrSettings, MAX_PEAK_NITS, MAX_WHITE_NITS, MIN_PEAK_NITS, MIN_WHITE_NITS},
    renderer::{CalibrationPatch, Renderer},
};
use dear_imgui_rs::{Ui, WindowFlags};

/// The luminances of the steps, in nits. 203 is the reference white of HDR video.
const STEPS: [f32; 6] = [100.0, 203.0, 400.0, 600.0, 1000.0, 4000.0];
/// Far above any display, so that the screen clips it to its own peak.
const CLIPPED_NITS: f32 = 10_000.0;
const RAMP_STEPS: usize = 32;
const SWATCH: [f32; 2] = [64.0, 48.0];

/// The patches of a frame, in the pixels of the window.
struct Patches {
    scale: f32,
    list: Vec<CalibrationPatch>,
}

impl Patches {
    fn rect(&mut self, min: [f32; 2], max: [f32; 2], nits: f32) {
        let pixel = |value: f32| (value * self.scale).round() as i32;
        self.list.push(CalibrationPatch {
            rect: [pixel(min[0]), pixel(min[1]), pixel(max[0]), pixel(max[1])],
            nits,
        });
    }

    /// Takes the room of a patch in the window, which the renderer then fills.
    fn item(&mut self, ui: &Ui, size: [f32; 2], nits: f32) {
        ui.dummy(size);
        self.rect(ui.item_rect_min(), ui.item_rect_max(), nits);
    }
}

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
    let _disabled = ui.begin_disabled_with_cond(!output.hdr);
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
        "The luminance of the white of the panels and the text. Windows' own SDR content brightness is the start value.",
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
    if ui.button_with_size("Reset HDR", [-1.0, 0.0]) {
        *renderer.hdr_settings() = HdrSettings::default();
    }
}

/// The patterns, in a window of their own. The luminances are asked of the
/// renderer, because the interface cannot draw above the white of the paper.
pub fn calibration(ui: &Ui, renderer: &mut Renderer, open: &mut bool) {
    if !*open {
        return;
    }
    let output = renderer.output();
    let (levels, _) = renderer.hdr_levels();
    let mut patches = Patches {
        scale: ui.io().display_framebuffer_scale()[0],
        list: Vec::new(),
    };
    ui.window("HDR calibration")
        .opened(open)
        .flags(WindowFlags::NO_COLLAPSE | WindowFlags::ALWAYS_AUTO_RESIZE)
        .build(|| {
            if !output.hdr {
                ui.text_wrapped("The screen of the editor is not in HDR.");
                return;
            }
            ui.text_disabled("Luminance steps, in nits");
            for (index, nits) in STEPS.into_iter().enumerate() {
                if index > 0 {
                    ui.same_line();
                }
                ui.group(|| {
                    patches.item(ui, SWATCH, nits);
                    ui.text(format!("{nits:.0}"));
                });
            }
            ui.text_wrapped(
                "Each step should be brighter than the one before it. The brightest ones merge where the screen reaches its peak.",
            );
            ui.separator();
            ui.text_disabled("Interface white, scene white");
            ui.dummy(SWATCH);
            let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
            ui.with_window_draw_list(|list| {
                list.add_rect(min, max, [1.0, 1.0, 1.0, 1.0])
                    .filled(true)
                    .build();
            });
            ui.same_line();
            patches.item(ui, SWATCH, levels.scene_white);
            ui.text_wrapped("The two squares match when the two whites are set to the same level.");
            ui.separator();
            ui.text_disabled("Peak luminance");
            let size = [SWATCH[0] * 3.0, SWATCH[1] * 2.0];
            patches.item(ui, size, CLIPPED_NITS);
            let inner = [size[0] * 0.5, size[1] * 0.5];
            let origin = ui.item_rect_min();
            let corner = [
                origin[0] + (size[0] - inner[0]) * 0.5,
                origin[1] + (size[1] - inner[1]) * 0.5,
            ];
            patches.rect(
                corner,
                [corner[0] + inner[0], corner[1] + inner[1]],
                levels.peak,
            );
            ui.text_wrapped(
                "Raise the peak luminance until the inner square disappears into the one around it, and no further.",
            );
            ui.separator();
            ui.text_disabled("Ramp up to the peak");
            for step in 0..RAMP_STEPS {
                if step > 0 {
                    ui.same_line_with_spacing(0.0, 0.0);
                }
                let x = (step + 1) as f32 / RAMP_STEPS as f32;
                patches.item(
                    ui,
                    [SWATCH[0] * 6.0 / RAMP_STEPS as f32, SWATCH[1] * 0.75],
                    levels.peak * x * x,
                );
            }
            ui.text_wrapped("Every step is brighter than the last. If the end merges, the peak is too high.");
        });
    renderer.show_calibration(patches.list);
}
