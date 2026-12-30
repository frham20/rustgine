//! The tools and the facts of the Terrain properties, and the buttons that they
//! draw with.

use super::{
    form::{Picture, Scale, Tool, Ui},
    icons::Icon,
};
use crate::editor::{
    tools::{
        brush::BrushTool,
        paint_tool,
        tree_tool::{self, Mode},
    },
    EditorState,
};
use crate::terrain::map::{grid_for, MAX_STEP_M, MIN_STEP_M};

/// The buttons of the sculpting tools. `Lower` has none: it is `Raise` with Shift.
const TOOLS: [(BrushTool, &str, &str); 4] = [
    (
        BrushTool::Raise,
        "Raise / Dig",
        "Lift the ground under the brush. Hold Shift to dig into it.",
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
        state.ground.mode = paint_tool::Mode::Off;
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
        state.ground.mode = paint_tool::Mode::Off;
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

/// The slider of the distance between the samples of a map.
pub(in crate::editor) fn spacing(ui: &Ui, id: &str, step_m: &mut f32) {
    logarithmic(ui, id, MIN_STEP_M, MAX_STEP_M, "%.2f m", step_m);
    tooltip(
        ui,
        "The distance between two height samples. Smaller gives finer ground, which takes more \
         memory. A map has at most 8192 cells per side.",
    );
}

/// The grid that a map of this size and spacing gets, and the memory that it takes, with or
/// without `roads`.
pub(in crate::editor) fn grid(ui: &Ui, side_m: f32, step_m: f32, roads: bool) {
    /// The map and the copy that the renderer compares with, in bytes per sample.
    const MEMORY: f32 = 8.0;
    /// The relief without the roads.
    const NATURAL: f32 = 4.0;
    /// The heights, and the normals with their mips.
    const VIDEO_MEMORY: f32 = 4.0 + 4.0 * 4.0 / 3.0;
    let (cells, step_m) = grid_for(side_m, step_m);
    let samples = cells + 1;
    let megabytes = |bytes: f32| (samples as f32).powi(2) * bytes / 1e6;
    ui.text_dim(format!(
        "{samples} x {samples} samples, {step_m:.2} m spacing"
    ));
    ui.text_dim(format!(
        "About {:.0} MB of memory, {:.0} MB of video memory",
        megabytes(MEMORY + if roads { NATURAL } else { 0.0 }),
        megabytes(VIDEO_MEMORY)
    ));
}

/// Gives the open map another spacing.
pub fn resolution(ui: &Ui, state: &mut EditorState) {
    let column = value_column(ui, &["Spacing"]);
    let mut step_m = state.spacing_m.unwrap_or(state.map.step_m);
    label(ui, column, "Spacing");
    spacing(ui, "##map_spacing", &mut step_m);
    let side_m = state.map.side_m();
    grid(ui, side_m, step_m, state.map.roads.bytes() > 0);
    state.spacing_m = Some(step_m);
    let same = grid_for(side_m, step_m).0 == state.map.cells;
    let disabled = ui.disabled(same);
    if ui.wide_button("Change the spacing") {
        let map = state.map.with_spacing(step_m);
        state.history.replace(&mut state.map, map);
        state.mark_replaced();
    }
    tooltip(
        ui,
        "Gives the whole map this spacing: the ground keeps its shape, and the trees, the roads \
         and the entities their places. A wider spacing loses small relief. One undo step brings \
         the map back.",
    );
    drop(disabled);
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

/// Names on a line of its own an element whose choice needs the width under it, as a
/// reference with a thumbnail does in a narrow panel. The buttons of the element go
/// `same_line`, and stand at the right end.
pub(in crate::editor) fn heading(ui: &Ui, name: &str) {
    ui.text_wrapped(name);
}

/// What the line of a file was asked for.
pub(in crate::editor) enum FileAsked {
    /// Another file is to be chosen in a dialog.
    Choose,
    /// The path was typed over with this one.
    Typed(String),
}

/// The line of a file that an asset refers to: its path from the content folder, which
/// can be typed over, and the button with three dots. `id` names the two controls and
/// `hint` shows while there is no path.
pub(in crate::editor) fn file_row(
    ui: &Ui,
    id: &str,
    path: &str,
    hint: &str,
    help: &str,
) -> Option<FileAsked> {
    let typed = ui.committed_field(&format!("##path_{id}"), hint, path);
    ui.tooltip("The path of the file from the content folder. Enter applies what is typed.");
    ui.same_line();
    let chosen = ui.icon_button(&format!("Choose a file##{id}"), Picture::Browse);
    ui.tooltip(help);
    if chosen {
        Some(FileAsked::Choose)
    } else {
        typed.map(FileAsked::Typed)
    }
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
