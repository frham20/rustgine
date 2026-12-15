//! The Tools and Infos groups of the Terrain panel, and what they draw with.

use crate::editor::{
    tools::{
        brush::BrushTool,
        tree_tool::{self, Mode},
    },
    EditorState,
};
use dear_imgui_rs::{NumericFormat, SliderFlags, StyleColor, TreeNodeFlags, Ui};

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

pub(in crate::editor) const MIN_RADIUS_M: f32 = 5.0;
pub(in crate::editor) const MAX_RADIUS_M: f32 = 2_000.0;
const MIN_STRENGTH: f32 = 0.1;
const MAX_STRENGTH: f32 = 200.0;

/// The sculpting and tree tools, and the settings of the active one.
pub fn tools(ui: &Ui, state: &mut EditorState) {
    ui.separator_with_text("Sculpt");
    let brush = &mut state.brush;
    let column = value_column(ui, &["Strength"]);
    let trees = &mut state.trees.settings;
    let buttons =
        TOOLS.map(|(tool, name, help)| (name, help, brush.tool == tool && !trees.mode.is_tree()));
    if let Some(picked) = tool_buttons(ui, &buttons) {
        brush.tool = TOOLS[picked].0;
        trees.mode = Mode::Off;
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
}

/// Tool buttons side by side, in as many equal columns as their labels allow, wrapping
/// onto further rows in a narrow panel. Returns the index of the one clicked.
pub(in crate::editor) fn tool_buttons(ui: &Ui, buttons: &[(&str, &str, bool)]) -> Option<usize> {
    button_grid(ui, buttons, ui.content_region_avail()[0], 30.0)
}

/// The same, in a row of the given width and height at most. The button that is
/// active stands out; each has a tooltip.
pub(in crate::editor) fn button_grid(
    ui: &Ui,
    buttons: &[(&str, &str, bool)],
    available: f32,
    height: f32,
) -> Option<usize> {
    let spacing = ui.clone_style().item_spacing()[0];
    let padding = 2.0 * ui.clone_style().frame_padding()[0];
    let widest = buttons
        .iter()
        .map(|(name, ..)| ui.calc_text_size(name)[0] + padding)
        .fold(0.0, f32::max);
    let columns = (((available + spacing) / (widest + spacing)) as usize).clamp(1, buttons.len());
    let width = (available - spacing * (columns - 1) as f32) / columns as f32;
    let mut picked = None;
    for (index, &(name, help, active)) in buttons.iter().enumerate() {
        if index % columns != 0 {
            ui.same_line();
        }
        let highlight = |slot| {
            active.then(|| ui.push_style_color(slot, ui.style_color(StyleColor::ButtonActive)))
        };
        // Locals are dropped in reverse order, as the style stack needs.
        let _button = highlight(StyleColor::Button);
        let _hovered = highlight(StyleColor::ButtonHovered);
        if ui.button_with_size(name, [width, height]) {
            picked = Some(index);
        }
        if ui.is_item_hovered() {
            ui.tooltip_text(help);
        }
    }
    picked
}

/// What the map is made of, as plain facts.
pub fn infos(ui: &Ui, state: &EditorState) {
    let map = &state.map;
    let column = value_column(ui, &["Water level"]);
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
}

/// Where the values of a panel start, to the right of its widest names, but
/// never past three fifths of a narrow panel, which would squeeze the controls.
pub(in crate::editor) fn value_column(ui: &Ui, names: &[&str]) -> f32 {
    let widest = names
        .iter()
        .map(|name| ui.calc_text_size(name)[0])
        .fold(0.0, f32::max);
    (widest + 24.0).min(ui.content_region_avail()[0] * 0.6)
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

/// A slider that fills the rest of the line, after its [`label`].
pub(in crate::editor) fn slider(
    ui: &Ui,
    id: &str,
    min: f32,
    max: f32,
    unit: &str,
    value: &mut f32,
) {
    ui.set_next_item_width(-1.0);
    ui.slider_config(id, min, max)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(format(unit))
        .build(value);
}

/// A whole-number slider that fills the rest of the line, after its [`label`].
pub(in crate::editor) fn count(ui: &Ui, id: &str, min: u32, max: u32, value: &mut u32) {
    ui.set_next_item_width(-1.0);
    ui.slider_config(id, min, max)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .build(value);
}

/// A check box with its name on the left, like every other setting.
pub(in crate::editor) fn toggle(ui: &Ui, column: f32, name: &str, id: &str, value: &mut bool) {
    label(ui, column, name);
    ui.checkbox(id, value);
}

/// The help of the control that was just drawn.
pub(in crate::editor) fn tooltip(ui: &Ui, text: &str) {
    if ui.is_item_hovered() {
        ui.tooltip_text(text);
    }
}

/// A collapsible group. Dear ImGui remembers which groups the user opened, so
/// `open_first` only decides how the very first frame looks.
pub(in crate::editor) fn section(ui: &Ui, label: &str, open_first: bool) -> bool {
    let flags = if open_first {
        TreeNodeFlags::DEFAULT_OPEN
    } else {
        TreeNodeFlags::empty()
    };
    ui.collapsing_header(label, flags)
}
