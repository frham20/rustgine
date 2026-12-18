//! The tools and the facts of the Terrain properties, and the buttons that they
//! draw with.

use super::icons::Icon;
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
    if let Some(picked) = tool_buttons(ui, &buttons) {
        // Clicking the tool in use puts it down.
        brush.tool = TOOLS[picked].0;
        brush.enabled = !buttons[picked].active;
        trees.mode = Mode::Off;
        state.transform.tool = None;
    }
    ui.spacing();
    ui.separator_with_text("Brush");
    let _unused = ui.begin_disabled_with_cond(!state.brush.enabled);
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
    ui.set_next_item_width(-1.0);
    ui.slider_config("##falloff", 0.0, 1.0)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(format("%.2f"))
        .build(&mut brush.falloff);
    if ui.is_item_hovered() {
        ui.tooltip_text("0 gives a hard edge, 1 fades out from the centre.");
    }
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
    if let Some(picked) = tool_buttons(ui, &buttons) {
        // Clicking the tool in use puts it down.
        state.brush.enabled = false;
        state.transform.tool = None;
        trees.mode = if buttons[picked].active {
            Mode::Off
        } else {
            tree_tool::TOOLS[picked].0
        };
    }
    ui.spacing();
    ui.separator_with_text("Brush");
    // Without a tool the settings of the brush stay, out of reach.
    let _unused = ui.begin_disabled_with_cond(!state.trees.is_active());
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

/// The side of the square button of an icon in a panel, and the margin that the
/// icon leaves around it.
const ICON_BUTTON: f32 = 40.0;
const ICON_MARGIN: f32 = 3.0;
const MIN_ICON_BUTTON: f32 = 28.0;

/// Tool buttons side by side, in as many equal columns as their labels allow, wrapping
/// onto further rows in a narrow panel. Returns the index of the one clicked.
pub(in crate::editor) fn tool_buttons(ui: &Ui, buttons: &[ToolButton]) -> Option<usize> {
    button_grid(ui, buttons, ui.content_region_avail()[0], ICON_BUTTON)
}

/// The same, in a row of the given width and height at most. The button that is
/// active stands out; each has a tooltip. If every button has an icon they are
/// squares that show it alone, else each shows its name.
pub(in crate::editor) fn button_grid(
    ui: &Ui,
    buttons: &[ToolButton],
    available: f32,
    height: f32,
) -> Option<usize> {
    let spacing = ui.clone_style().item_spacing()[0];
    let padding = 2.0 * ui.clone_style().frame_padding()[0];
    let icons = buttons.iter().all(|button| button.icon.is_some());
    // Icons shrink to share one row, down to a size that stays easy to hit.
    let side = if icons {
        let fit = (available - spacing * (buttons.len() - 1) as f32) / buttons.len() as f32;
        if fit >= MIN_ICON_BUTTON {
            fit.min(height)
        } else {
            height
        }
    } else {
        height
    };
    let widest = if icons {
        side
    } else {
        buttons
            .iter()
            .map(|button| ui.calc_text_size(button.name)[0] + padding)
            .fold(0.0, f32::max)
    };
    let columns = (((available + spacing) / (widest + spacing)) as usize).clamp(1, buttons.len());
    let width = if icons {
        side
    } else {
        (available - spacing * (columns - 1) as f32) / columns as f32
    };
    let height = side;
    let mut picked = None;
    for (index, button) in buttons.iter().enumerate() {
        let ToolButton {
            name, help, active, ..
        } = *button;
        if index % columns != 0 {
            ui.same_line();
        }
        let icon = button.icon.filter(|_| icons);
        let accent = ui.style_color(StyleColor::ButtonActive);
        // The colours of an icon show on a dark ground and not on the accent, whose
        // blue is theirs, so the tool in use is a darker tint with an outline.
        let ground = match icon {
            Some(_) => [accent[0] * 0.4, accent[1] * 0.4, accent[2] * 0.4, 1.0],
            None => accent,
        };
        let highlight = |slot| active.then(|| ui.push_style_color(slot, ground));
        // Locals are dropped in reverse order, as the style stack needs.
        let _button = highlight(StyleColor::Button);
        let _hovered = highlight(StyleColor::ButtonHovered);
        let corner = ui.cursor_screen_pos();
        let label = match icon {
            // The name only gives the button its identity.
            Some(_) => format!("##{name}"),
            None => name.to_string(),
        };
        if ui.button_with_size(&label, [width, height]) {
            picked = Some(index);
        }
        if let Some(icon) = icon {
            let inset = [ICON_MARGIN; 2];
            let far = [corner[0] + width, corner[1] + height];
            if active {
                ui.with_window_draw_list(|list| {
                    list.add_rect(corner, far, accent)
                        .rounding(ui.clone_style().frame_rounding())
                        .thickness(2.0)
                        .build();
                });
            }
            icon.draw(
                ui,
                [corner[0] + inset[0], corner[1] + inset[1]],
                [far[0] - inset[0], far[1] - inset[1]],
            );
        }
        if ui.is_item_hovered() {
            if icon.is_some() {
                // An icon alone does not tell what the tool is called.
                ui.tooltip(|| {
                    ui.text(name);
                    ui.text_disabled(help);
                });
            } else {
                ui.tooltip_text(help);
            }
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
