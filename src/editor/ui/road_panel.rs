//! The roads in the Scene panel and their properties: the tools, what the selected road is
//! like, and the height of the selected point.

use super::{
    form::{is_listed, ContextEntry, ContextMenu, Line, Picture, Scale, Ui},
    panels::{button_grid, label, section, slider, value_column, ToolButton},
    SceneItem, Shell,
};
use crate::{
    editor::{tools::road_tool::Mode, EditorState},
    interface::{Sketch, VK_D, VK_DELETE, VK_F2},
    roads::{
        network::{
            Height, PointId, RoadId, Style, Surface, HEIGHT_M, MAX_NAME_BYTES, SHOULDER_M, SLOPE,
            WIDTH_M,
        },
        shape::Fault,
    },
};
use glam::Vec2;

/// What the rows and the properties of the roads remember between frames.
#[derive(Default)]
pub struct RoadUi {
    /// The road whose name is being typed in the tree.
    rename: Option<RoadId>,
    /// What is being typed as a name in the Properties panel.
    name_edit: Option<String>,
}

impl RoadUi {
    pub fn is_renaming(&self) -> bool {
        self.rename.is_some()
    }
}

const NEW: usize = 0;
const DUPLICATE: usize = 1;
const DELETE: usize = 2;

const TOOL_HEIGHT: f32 = 28.0;
const TOOLS: [(Mode, &str, &str); 2] = [
    (
        Mode::Edit,
        "Edit",
        "Drag a point to move it, and onto another road to connect it. Click the selected road \
         to add a point. Del deletes the selected point.",
    ),
    (
        Mode::Draw,
        "Draw",
        "Click to add the points of a road. Start or pass on another road to connect to it. Esc \
         ends the road.",
    ),
];

/// What was asked of a row, of one road or of the row that holds them all.
pub struct Asked {
    road: Option<RoadId>,
    what: What,
}

enum What {
    Select,
    Rename,
    Renamed(String),
    Cancel,
    Choose(usize),
}

/// The menus of the right button: of the row of all the roads, and of a road.
fn menus(room: bool) -> [ContextMenu; 2] {
    let item = |name, shortcut, enabled, choice| ContextEntry::Item {
        name,
        shortcut,
        enabled,
        choice,
    };
    let new = item("New road", "", room, NEW);
    [
        [new.clone()].into(),
        [
            new,
            ContextEntry::Separator,
            item("Duplicate", "Ctrl+D", room, DUPLICATE),
            item("Delete", "Del", true, DELETE),
        ]
        .into(),
    ]
}

/// The row of the roads and, if it is open, one for each of them.
pub fn rows(
    ui: &Ui,
    state: &EditorState,
    shell: &Shell,
    open: Option<bool>,
    filter: &str,
) -> Vec<Asked> {
    let network = state.map.roads.network();
    let [of_all, of_one] = menus(network.has_room(2));
    let selected = (shell.selection == SceneItem::Roads).then_some(state.roads.road);
    let mut asked = Vec::new();
    let mut row = |road: Option<RoadId>, line: Line| {
        let actions = match road {
            Some(id) => ui.line(("road", id.0), line),
            None => ui.line("Roads", line),
        };
        let mut ask = |what| asked.push(Asked { road, what });
        if actions.clicked {
            ask(What::Select);
        }
        if actions.double_clicked {
            ask(What::Rename);
        }
        if let Some(name) = actions.renamed {
            ask(What::Renamed(name));
        } else if actions.cancelled {
            ask(What::Cancel);
        }
        if let Some(choice) = actions.chosen {
            ask(What::Choose(choice));
        }
    };
    let all = Line {
        depth: 1,
        name: "Roads".to_owned(),
        help: "The roads of the map, and the tools that draw and edit them.".to_owned(),
        selected: selected == Some(None),
        open,
        menu: Some(of_all),
        ..Default::default()
    };
    row(None, all);
    if open == Some(true) {
        let found = network.roads().iter();
        for road in found.filter(|road| is_listed(&road.name, filter)) {
            let line = Line {
                depth: 2,
                name: road.name.clone(),
                detail: format!("{:.1} m", road.style.width_m),
                help: road.name.clone(),
                selected: selected == Some(Some(road.id)),
                renaming: shell.road_ui.rename == Some(road.id),
                menu: Some(of_one.clone()),
                ..Default::default()
            };
            row(Some(road.id), line);
        }
    }
    asked
}

/// Does what was asked of a row, once the tree is drawn.
pub fn answer(ui: &Ui, state: &mut EditorState, shell: &mut Shell, asked: Asked) {
    let Asked { road, what } = asked;
    match what {
        What::Select => select(state, shell, road),
        What::Rename => shell.road_ui.rename = road,
        What::Renamed(name) => {
            shell.road_ui.rename = None;
            if let Some(id) = road {
                rename(state, id, &name);
            }
        }
        What::Cancel => shell.road_ui.rename = None,
        What::Choose(NEW) => {
            select(state, shell, None);
            state.roads.set_mode(Mode::Draw);
            ui.open_line("Roads");
        }
        What::Choose(DUPLICATE) => {
            if let Some(id) = road {
                duplicate(state, shell, id);
            }
        }
        What::Choose(_) => {
            if let Some(id) = road {
                delete(state, id);
            }
        }
    }
}

/// Selects a road, or all of them, and takes the Edit tool.
fn select(state: &mut EditorState, shell: &mut Shell, road: Option<RoadId>) {
    if shell.selection != SceneItem::Roads || state.roads.road != road {
        state.deselect_tool();
        state.roads.set_mode(Mode::Edit);
        shell.road_ui = RoadUi::default();
    }
    shell.selection = SceneItem::Roads;
    state.roads.select(road);
}

fn rename(state: &mut EditorState, id: RoadId, name: &str) {
    let name = name.trim();
    let end = (0..=name.len().min(MAX_NAME_BYTES))
        .rev()
        .find(|&end| name.is_char_boundary(end))
        .unwrap_or(0);
    if end == 0 {
        return;
    }
    state.edit_roads(|network| {
        if let Some(road) = network.road_mut(id) {
            road.name = name[..end].to_owned();
        }
    });
}

fn duplicate(state: &mut EditorState, shell: &mut Shell, id: RoadId) {
    let network = state.map.roads.network();
    let at = network.roads().iter().position(|road| road.id == id);
    let Some(at) = at.filter(|&at| network.has_room(network.roads()[at].points.len())) else {
        return;
    };
    // Beside the first one, on the side that has more room.
    let line = &state.map.roads.shape().lines[at];
    let start = &line.stations[0];
    let side = start.side() * (3.0 * (start.section.half + start.section.shoulder) + 5.0);
    let farthest = |offset: Vec2| {
        let stations = line.stations.iter();
        stations.fold(0.0f32, |most, station| {
            most.max((station.at + offset).abs().max_element())
        })
    };
    let offset = if farthest(side) <= farthest(-side) {
        side
    } else {
        -side
    };
    let copy = state.edit_roads(|network| network.duplicate(id, &network.free_name(), offset));
    if copy.is_some() {
        select(state, shell, copy);
    }
}

fn delete(state: &mut EditorState, id: RoadId) {
    state.edit_roads(|network| network.remove_road(id));
    if state.roads.road == Some(id) {
        state.roads.select(None);
    }
}

fn delete_point(state: &mut EditorState, id: PointId) {
    state.edit_roads(|network| network.remove_point(id));
    state.roads.point = None;
}

/// F2 renames, Delete deletes the selected point or else the road, and Ctrl+D copies it.
/// Not while text is being typed, or a field or a point is held.
pub fn shortcuts(sketch: &Sketch, state: &mut EditorState, shell: &mut Shell) {
    let selected = shell.selection == SceneItem::Roads;
    let Some(id) = state.roads.road.filter(|_| selected) else {
        return;
    };
    if sketch.busy || shell.road_ui.rename.is_some() || state.roads.is_dragging() {
        return;
    }
    if sketch.is_key_pressed(VK_F2) {
        shell.road_ui.rename = Some(id);
    } else if sketch.is_key_pressed(VK_DELETE) {
        match state.roads.point {
            Some(point) => delete_point(state, point),
            None => delete(state, id),
        }
    } else if sketch.input.ctrl() && sketch.is_key_pressed(VK_D) {
        duplicate(state, shell, id);
    }
}

pub fn draw(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    if section(ui, "Tools", true) {
        let mode = state.roads.mode();
        let buttons = TOOLS.map(|(tool, name, help)| ToolButton {
            name,
            help,
            active: mode == tool,
            icon: None,
        });
        if let Some(picked) = button_grid(ui, "##roads", buttons, TOOL_HEIGHT) {
            // Clicking the tool in use puts it down.
            let picked = TOOLS[picked].0;
            state.deselect_tool();
            if mode != picked {
                state.roads.set_mode(picked);
            }
        }
        if let Some((_, _, help)) = TOOLS.iter().find(|(tool, ..)| *tool == mode) {
            ui.text_wrapped(*help);
        }
    }
    let network = state.map.roads.network();
    let Some(road) = state.roads.road.and_then(|id| network.road(id)) else {
        if section(ui, "Next road", true) {
            let column = value_column(ui, &["Shoulder"]);
            style(ui, column, &mut state.roads.style);
        }
        return;
    };
    let (id, name, mut own) = (road.id, road.name.clone(), road.style);
    let open = section(ui, "Road", true);
    ui.same_line();
    let removed = ui.icon_button("Delete the road", Picture::Trash);
    ui.tooltip("Delete the road. Del does it too.");
    if removed {
        delete(state, id);
        return;
    }
    if open {
        let column = value_column(ui, &["Shoulder"]);
        label(ui, column, "Name");
        let mut text = shell.road_ui.name_edit.take().unwrap_or(name.clone());
        match ui.field(&format!("##road_name{}", id.0), "", &mut text) {
            Some(true) if text != name => rename(state, id, &text),
            None if text != name => shell.road_ui.name_edit = Some(text),
            _ => {}
        }
        if style(ui, column, &mut own) {
            // The next road is like the last one that was set.
            state.roads.style = own;
            state.edit_roads(|network| {
                if let Some(road) = network.road_mut(id) {
                    road.style = own;
                }
            });
        }
        facts(ui, state, id, column);
    }
    if let Some(point) = state.roads.point {
        point_properties(ui, state, point);
    }
}

/// The settings of a road. Returns whether one changed.
fn style(ui: &Ui, column: f32, style: &mut Style) -> bool {
    let before = *style;
    label(ui, column, "Width");
    let (min, max) = WIDTH_M;
    slider(ui, "##width", min, max, "%.1f m", &mut style.width_m);
    ui.tooltip("Of the deck, without the shoulders.");
    label(ui, column, "Shoulder");
    let (min, max) = SHOULDER_M;
    slider(ui, "##shoulder", min, max, "%.1f m", &mut style.shoulder_m);
    ui.tooltip("The strip on each side of the deck, which goes down into the ground.");
    label(ui, column, "Slope");
    let (min, max) = SLOPE;
    let mut percent = 100.0 * style.slope;
    slider(
        ui,
        "##slope",
        100.0 * min,
        100.0 * max,
        "%.0f %%",
        &mut percent,
    );
    if percent != 100.0 * before.slope {
        style.slope = percent / 100.0;
    }
    ui.tooltip("How steep the ground is where it is dug or filled beside the road.");
    label(ui, column, "Surface");
    let mut surface = style.surface as usize;
    if ui.combo(
        "##surface",
        &mut surface,
        &Surface::ALL.map(|(_, name)| name),
    ) {
        style.surface = Surface::ALL[surface].0;
    }
    *style = style.clamped();
    *style != before
}

/// How long the road is, how steep, and what is wrong with it.
fn facts(ui: &Ui, state: &EditorState, id: RoadId, column: f32) {
    let shape = state.map.roads.shape();
    let Some(index) = shape.lines.iter().position(|line| line.id == id) else {
        return;
    };
    let line = &shape.lines[index];
    label(ui, column, "Length");
    ui.text(format!("{:.0} m", line.length()));
    label(ui, column, "Steepest");
    let steepest = (line.stations.windows(2))
        .map(|pair| (pair[1].y - pair[0].y).abs() / (pair[1].s - pair[0].s))
        .fold(0.0, f32::max);
    ui.text(format!("{:.1} %", 100.0 * steepest));
    let mut faults: Vec<Fault> = (shape.faults.iter())
        .filter(|fault| fault.1 == index)
        .map(|fault| fault.0)
        .collect();
    faults.sort();
    faults.dedup();
    for fault in faults {
        ui.text_warning(fault.what());
    }
}

/// The height of a point, and what is connected there.
fn point_properties(ui: &Ui, state: &mut EditorState, id: PointId) {
    let network = state.map.roads.network();
    let Some(&point) = network.points().get(&id) else {
        return;
    };
    let uses = network.uses().get(&id).map_or(0, Vec::len);
    let open = section(ui, "Point", true);
    if uses > 1 {
        ui.same_line();
        let disconnected = ui.icon_button("Disconnect", Picture::Unlink);
        ui.tooltip("Disconnect: gives each road that meets here an end of its own.");
        if disconnected {
            state.edit_roads(|network| network.disconnect(id));
            return;
        }
    }
    ui.same_line();
    let removed = ui.icon_button("Delete the point", Picture::Trash);
    ui.tooltip("Delete the point. Del does it too.");
    if removed {
        delete_point(state, id);
        return;
    }
    if !open {
        return;
    }
    let y = (network.roads().iter().zip(&state.map.roads.shape().lines))
        .find_map(|(road, line)| {
            let at = road.points.iter().position(|&other| other == id)?;
            Some(line.stations[line.knots[at]].y)
        })
        .unwrap_or_default();
    let column = value_column(ui, &["Elevation"]);
    let mut height = point.height;
    label(ui, column, "Height");
    let mut fixed = usize::from(height != Height::Auto);
    if ui.combo("##height", &mut fixed, &["On the ground", "Fixed"]) {
        height = if fixed == 1 {
            Height::Fixed(y)
        } else {
            Height::Auto
        };
    }
    ui.tooltip(
        "On the ground, the road passes at the height that the ground has without roads. The \
         arrow in the view gives the point a height of its own.",
    );
    label(ui, column, "Elevation");
    let mut elevation = y;
    let [min, max] = [HEIGHT_M.0, HEIGHT_M.1];
    let scale = Scale::Drag(0.1);
    if ui.slider("##elevation", [min, max], scale, "%.1f m", &mut elevation) {
        height = Height::Fixed(elevation.clamp(min, max));
    }
    if height != point.height {
        state.edit_roads(|network| {
            if let Some(point) = network.point_mut(id) {
                point.height = height;
            }
        });
    }
}
