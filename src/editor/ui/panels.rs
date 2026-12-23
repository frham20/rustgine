//! The tools and the facts of the Terrain properties, and the buttons that they
//! draw with.

use super::{
    form::{Scale, Tool, Ui},
    icons::Icon,
};
use crate::editor::{
    tools::{
        brush::BrushTool,
        tree_tool::{self, Mode},
    },
    EditorState,
};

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
pub(in crate::editor) const MIN_STRENGTH: f32 = 0.1;
pub(in crate::editor) const MAX_STRENGTH: f32 = 200.0;

/// The sculpting tools in one grid, and the settings of the brush.
pub fn sculpt_tools(ui: &Ui, state: &mut EditorState) {
    let brush = &mut state.brush;
    let column = value_column(ui, &["Strength"]);
    let trees = &mut state.trees.settings;
    let buttons = TOOLS.map(|(tool, name, help)| ToolButton {
        name,
        help,
        active: brush.enabled && brush.tool == tool && !trees.mode.is_tree(),
        icon: Some(Icon::from(tool)),
    });
    if let Some(picked) = button_grid(ui, "##sculpt", buttons, TOOL_HEIGHT) {
        // Clicking the tool in use puts it down.
        let used = brush.enabled && brush.tool == TOOLS[picked].0 && !trees.mode.is_tree();
        brush.tool = TOOLS[picked].0;
        brush.enabled = !used;
        trees.mode = Mode::Off;
        state.transform.tool = None;
    }
    ui.space();
    ui.separator("Brush");
    let _unused = ui.disabled(!state.brush.enabled);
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
    let unit = format!("%.1f {}", brush.tool.strength_unit());
    logarithmic(
        ui,
        "##strength",
        MIN_STRENGTH,
        MAX_STRENGTH,
        &unit,
        &mut brush.strength,
    );
    label(ui, column, "Falloff");
    ui.slider(
        "##falloff",
        [0.0, 1.0],
        Scale::Linear,
        "%.2f",
        &mut brush.falloff,
    );
    ui.tooltip("0 gives a hard edge, 1 fades out from the centre.");
}

/// The tools that plant and erase trees in one grid, and the settings of the
/// active one.
pub fn planting_tools(ui: &Ui, state: &mut EditorState) {
    let trees = &mut state.trees.settings;
    let buttons = tree_tool::TOOLS.map(|(mode, icon, name, help)| ToolButton {
        name,
        help,
        active: trees.mode == mode,
        icon: Some(icon),
    });
    if let Some(picked) = button_grid(ui, "##plant", buttons, TOOL_HEIGHT) {
        // Clicking the tool in use puts it down.
        state.brush.enabled = false;
        state.transform.tool = None;
        let mode = tree_tool::TOOLS[picked].0;
        trees.mode = if trees.mode == mode { Mode::Off } else { mode };
    }
    ui.space();
    ui.separator("Brush");
    // Without a tool the settings of the brush stay, out of reach.
    let _unused = ui.disabled(!state.trees.is_active());
    tree_tool::settings(ui, state);
}

/// A button of a row of tools: its name, which is also its tooltip's title, what it
/// does, whether it is the tool in use, and the icon that stands for it.
pub(in crate::editor) struct ToolButton<'a> {
    pub name: &'a str,
    pub help: &'a str,
    pub active: bool,
    pub icon: Option<Icon>,
}

/// The height of a button of a panel's tools, in interface units.
const TOOL_HEIGHT: f32 = 40.0;
/// The greatest seed that can be typed.
pub(in crate::editor) const MAX_SEED: u32 = i32::MAX as u32;

/// Buttons side by side, wrapping onto further rows in a narrow panel. The one that is
/// active stands out; each has a tooltip. In a bar, those with an icon show it alone.
/// Returns the index of the one clicked.
pub(in crate::editor) fn button_grid<const N: usize>(
    ui: &Ui,
    id: &str,
    buttons: [ToolButton; N],
    height: f32,
) -> Option<usize> {
    let tools = buttons.map(|button| Tool {
        name: button.name.to_owned(),
        help: button.help.to_owned(),
        active: button.active,
        icon: button.icon,
    });
    ui.tools(id, tools.into(), height)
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
            ui.tooltip(path.display().to_string());
        }
        None => row(ui, column, "File", "Not saved"),
    }
}

/// Where the values of a panel start, to the right of its widest names, in interface
/// units. A narrow panel gives them less.
pub(in crate::editor) fn value_column(_: &Ui, names: &[&str]) -> f32 {
    /// Of an average letter.
    const LETTER: f32 = 6.6;
    let longest = names.iter().map(|name| name.len()).max().unwrap_or(0);
    longest as f32 * LETTER + 24.0
}

/// Starts a line with the name of what follows it.
pub(in crate::editor) fn label(ui: &Ui, column: f32, name: &str) {
    ui.label(column, name);
}

fn row(ui: &Ui, column: f32, name: &str, value: &str) {
    ui.label(column, name);
    ui.text(value);
}

pub(in crate::editor) fn logarithmic(
    ui: &Ui,
    id: &str,
    min: f32,
    max: f32,
    unit: &str,
    value: &mut f32,
) {
    ui.slider(id, [min, max], Scale::Logarithmic, unit, value);
}

pub(in crate::editor) fn slider(
    ui: &Ui,
    id: &str,
    min: f32,
    max: f32,
    unit: &str,
    value: &mut f32,
) {
    ui.slider(id, [min, max], Scale::Linear, unit, value);
}

/// A slider over whole numbers.
pub(in crate::editor) fn count(ui: &Ui, id: &str, min: u32, max: u32, value: &mut u32) {
    ui.count(id, [min, max], "%u", value);
}

/// A check box with its name on the left, like every other setting.
pub(in crate::editor) fn toggle(ui: &Ui, column: f32, name: &str, id: &str, value: &mut bool) {
    label(ui, column, name);
    ui.checkbox(id, value);
}

/// The help of the control that was just named.
pub(in crate::editor) fn tooltip(ui: &Ui, text: &str) {
    ui.tooltip(text);
}

/// A group that opens and closes. `open_first` is how it starts.
pub(in crate::editor) fn section(ui: &Ui, label: &str, open_first: bool) -> bool {
    ui.section(label, open_first)
}
