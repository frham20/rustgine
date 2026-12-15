//! The Tools and Properties panels.

use super::{
    view_panel::{MAX_CAMERA_SPEED_KMH, MIN_CAMERA_SPEED_KMH},
    Shell,
};
use crate::editor::{
    tools::{
        brush::BrushTool,
        tree_tool::{self, Mode},
    },
    EditorState,
};
use dear_imgui_rs::{NumericFormat, SliderFlags, StyleColor, StyleVar, Ui, WindowFlags, WindowKey};

const TOOLS: [(BrushTool, &str, &str); 5] = [
    (
        BrushTool::Raise,
        "Raise",
        "Lift the ground under the brush.",
    ),
    (
        BrushTool::Lower,
        "Lower",
        "Dig into the ground under the brush.",
    ),
    (
        BrushTool::Smooth,
        "Smooth",
        "Even out bumps and sharp edges.",
    ),
    (
        BrushTool::Flatten,
        "Flatten",
        "Level toward the height where the stroke starts.",
    ),
    (BrushTool::Noise, "Noise", "Roughen the ground."),
];

const MIN_RADIUS_M: f32 = 5.0;
const MAX_RADIUS_M: f32 = 2_000.0;
const MIN_STRENGTH: f32 = 0.1;
const MAX_STRENGTH: f32 = 200.0;

pub fn tools(ui: &Ui, key: &WindowKey, state: &mut EditorState, shell: &mut Shell) {
    let mut open = shell.panels.tools;
    if !open {
        return;
    }
    ui.window(key)
        .opened(&mut open)
        .flags(WindowFlags::NO_COLLAPSE)
        .build(|| {
            ui.separator_with_text("Sculpt");
            let brush = &mut state.brush;
            let column = value_column(ui, &["Strength"]);
            let trees = &mut state.trees.settings;
            for (tool, name, help) in TOOLS {
                if tool_button(ui, name, help, brush.tool == tool && !trees.mode.is_tree()) {
                    brush.tool = tool;
                    trees.mode = Mode::Off;
                }
            }
            tree_tool::buttons(ui, state);
            ui.spacing();
            ui.separator_with_text("Brush");
            if state.trees.is_active() {
                tree_tool::settings(ui, state);
                return;
            }
            let brush = &mut state.brush;
            label(ui, column, "Radius");
            logarithmic(
                ui,
                "##radius",
                MIN_RADIUS_M,
                MAX_RADIUS_M,
                "%.0f m",
                &mut brush.radius_m,
            );
            label(ui, column, "Strength");
            // Smooth and Flatten blend toward their goal; the others move ground.
            let unit = match brush.tool {
                BrushTool::Smooth | BrushTool::Flatten => "%.1f /s",
                _ => "%.1f m/s",
            };
            logarithmic(
                ui,
                "##strength",
                MIN_STRENGTH,
                MAX_STRENGTH,
                unit,
                &mut brush.strength,
            );
            label(ui, column, "Falloff");
            ui.set_next_item_width(-1.0);
            ui.slider_config("##falloff", 0.0, 1.0)
                .flags(SliderFlags::ALWAYS_CLAMP)
                .display_format(format("%.2f"))
                .build(&mut brush.falloff);
            if ui.is_item_hovered() {
                ui.tooltip_text("0 gives a hard edge, 1 fades out from the centre.");
            }
        });
    shell.panels.tools = open;
}

/// A full-width button that stands out while its tool is the active one.
pub(in crate::editor) fn tool_button(ui: &Ui, name: &str, help: &str, active: bool) -> bool {
    let highlight =
        |slot| active.then(|| ui.push_style_color(slot, ui.style_color(StyleColor::ButtonActive)));
    // Locals are dropped in reverse order, as the style stack needs.
    let _button = highlight(StyleColor::Button);
    let _hovered = highlight(StyleColor::ButtonHovered);
    let _align = ui.push_style_var(StyleVar::ButtonTextAlign([0.0, 0.5]));
    let clicked = ui.button_with_size(name, [-1.0, 30.0]);
    if ui.is_item_hovered() {
        ui.tooltip_text(help);
    }
    clicked
}

pub fn properties(ui: &Ui, key: &WindowKey, state: &EditorState, shell: &mut Shell) {
    let mut open = shell.panels.properties;
    if !open {
        return;
    }
    ui.window(key)
        .opened(&mut open)
        .flags(WindowFlags::NO_COLLAPSE)
        .build(|| {
            let map = &state.map;
            let column = value_column(ui, &["Water level", "Time of day"]);
            ui.separator_with_text("Terrain");
            let side_km = map.side_m() / 1000.0;
            row(
                ui,
                column,
                "Map size",
                &format!("{side_km:.2} x {side_km:.2} km"),
            );
            let samples = map.samples();
            row(ui, column, "Samples", &format!("{samples} x {samples}"));
            row(ui, column, "Spacing", &format!("{:.2} m", map.step_m));
            let water = format!("{:.1} m", map.water_level);
            row(ui, column, "Water level", &water);
            match &state.path {
                Some(path) => {
                    let name = path.file_name().unwrap_or(path.as_os_str());
                    row(ui, column, "File", &name.to_string_lossy());
                    if ui.is_item_hovered() {
                        ui.tooltip_text(path.display().to_string());
                    }
                }
                None => row(ui, column, "File", "Not saved"),
            }

            ui.spacing();
            ui.separator_with_text("Camera");
            label(ui, column, "Speed");
            logarithmic(
                ui,
                "##speed",
                MIN_CAMERA_SPEED_KMH,
                MAX_CAMERA_SPEED_KMH,
                "%.0f km/h",
                &mut shell.camera.speed_kmh,
            );

            ui.spacing();
            ui.separator_with_text("Sky");
            label(ui, column, "Time of day");
            let mut minutes = shell.animation.day_minutes() as i32;
            let time = format!("{:02}:{:02}", minutes / 60, minutes % 60);
            ui.set_next_item_width(-1.0);
            if ui
                .slider_config("##time", 0, 1439)
                .flags(SliderFlags::NO_INPUT)
                .display_format(format(time))
                .build(&mut minutes)
            {
                shell.animation.set_day_minutes(f64::from(minutes));
            }
            ui.checkbox("Animate", shell.animation.time_of_day_running());
        });
    shell.panels.properties = open;
}

/// Where the values of a panel start, to the right of its widest names.
pub(in crate::editor) fn value_column(ui: &Ui, names: &[&str]) -> f32 {
    let widest = names
        .iter()
        .map(|name| ui.calc_text_size(name)[0])
        .fold(0.0, f32::max);
    widest + 24.0
}

/// Starts a line with the name of what follows it.
pub(in crate::editor) fn label(ui: &Ui, column: f32, name: &str) {
    ui.align_text_to_frame_padding();
    ui.text_disabled(name);
    ui.same_line_with_pos(column);
}

fn row(ui: &Ui, column: f32, name: &str, value: &str) {
    ui.text_disabled(name);
    ui.same_line_with_pos(column);
    ui.text(value);
}

// Every format here is a literal or a plain clock reading.
pub(in crate::editor) fn format<'a, T: dear_imgui_rs::internal::DataTypeKind>(
    text: impl Into<std::borrow::Cow<'a, str>>,
) -> NumericFormat<'a, T> {
    NumericFormat::new(text).expect("valid slider format")
}

pub(in crate::editor) fn logarithmic(
    ui: &Ui,
    id: &str,
    min: f32,
    max: f32,
    unit: &str,
    value: &mut f32,
) {
    ui.set_next_item_width(-1.0);
    ui.slider_config(id, min, max)
        .flags(SliderFlags::ALWAYS_CLAMP | SliderFlags::LOGARITHMIC)
        .display_format(format(unit))
        .build(value);
}
