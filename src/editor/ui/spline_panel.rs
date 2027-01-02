//! The roads and the rivers in the Scene panel and their properties: the tools, what the
//! selected path is like, and the height of the selected point.

use super::{
    form::{is_listed, ContextEntry, ContextMenu, Line, Picture, Scale, Ui},
    panels::{button_grid, label, section, slider, value_column, ToolButton},
    SceneItem, Shell,
};
use crate::{
    editor::{
        tools::spline_tool::{Course, Mode, Splines},
        EditorState,
    },
    interface::{Sketch, VK_D, VK_DELETE, VK_F2},
    rivers, roads,
    splines::network::{Height, PathId, Point, PointId, FACTOR, HEIGHT_M, MAX_NAME_BYTES},
};
use glam::Vec2;

/// What the rows and the properties of the roads, or of the rivers, remember between frames.
#[derive(Default)]
pub struct PathUi {
    /// The path whose name is being typed in the tree.
    rename: Option<PathId>,
    /// What is being typed as a name in the Properties panel.
    name_edit: Option<String>,
}

impl PathUi {
    pub fn is_renaming(&self) -> bool {
        self.rename.is_some()
    }
}

/// What the panels say about a kind of path, and the settings that are its own.
pub trait PathPanel: Splines {
    /// The row that holds all of them in the scene.
    const ITEM: SceneItem;
    const ALL: &'static str;
    const ALL_HELP: &'static str;
    /// One of them, as a title and within a sentence.
    const ONE: &'static str;
    const ONE_LOWER: &'static str;
    const NEW: &'static str;
    const TOOLS: [(Mode, &'static str, &'static str); 2];
    /// The longest name of a setting.
    const WIDEST: &'static str;
    const HEIGHT_HELP: &'static str;

    fn ui(shell: &Shell) -> &PathUi;
    fn ui_mut(shell: &mut Shell) -> &mut PathUi;
    /// The width, as the row of a path shows it.
    fn width(&self) -> f32;
    /// The settings of a path. Returns whether one changed.
    fn settings(ui: &Ui, column: f32, style: &mut Self) -> bool;
    /// How long the path at `index` of the network is, how steep, and what is wrong with it.
    fn facts(ui: &Ui, state: &EditorState, index: usize, column: f32);
    /// The settings that a point has of its own, beside its height.
    fn point_settings(ui: &Ui, column: f32, point: &mut Point);
}

impl PathPanel for roads::network::Style {
    const ITEM: SceneItem = SceneItem::Roads;
    const ALL: &'static str = "Roads";
    const ALL_HELP: &'static str = "The roads of the map, and the tools that draw and edit them.";
    const ONE: &'static str = "Road";
    const ONE_LOWER: &'static str = "road";
    const NEW: &'static str = "New road";
    const TOOLS: [(Mode, &'static str, &'static str); 2] = [
        (
            Mode::Edit,
            "Edit",
            "Drag a point to move it, and onto another road to connect it. Click the selected \
             road to add a point. Del deletes the selected point.",
        ),
        (
            Mode::Draw,
            "Draw",
            "Click to add the points of a road. Start or pass on another road to connect to it. \
             Esc ends the road.",
        ),
    ];
    const WIDEST: &'static str = "Shoulder";
    const HEIGHT_HELP: &'static str =
        "On the ground, the road passes at the height that the ground has without roads. The \
         arrow in the view gives the point a height of its own.";

    fn ui(shell: &Shell) -> &PathUi {
        &shell.road_ui
    }

    fn ui_mut(shell: &mut Shell) -> &mut PathUi {
        &mut shell.road_ui
    }

    fn width(&self) -> f32 {
        self.width_m
    }

    fn settings(ui: &Ui, column: f32, style: &mut Self) -> bool {
        use roads::network::{Surface, SHOULDER_M, SLOPE, WIDTH_M};
        let before = *style;
        setting(ui, column, "Width", WIDTH_M, "%.1f m", &mut style.width_m);
        ui.tooltip("Of the deck, without the shoulders.");
        setting(
            ui,
            column,
            "Shoulder",
            SHOULDER_M,
            "%.1f m",
            &mut style.shoulder_m,
        );
        ui.tooltip("The strip on each side of the deck, which goes down into the ground.");
        percent(ui, column, "Slope", SLOPE, &mut style.slope);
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

    fn facts(ui: &Ui, state: &EditorState, index: usize, column: f32) {
        let shape = state.map.roads.shape();
        let line = &shape.lines[index];
        label(ui, column, "Length");
        ui.text(format!("{:.0} m", line.length()));
        label(ui, column, "Steepest");
        let steepest = (line.stations.windows(2))
            .map(|pair| (pair[1].y - pair[0].y).abs() / (pair[1].s - pair[0].s))
            .fold(0.0, f32::max);
        ui.text(format!("{:.1} %", 100.0 * steepest));
        let mut faults: Vec<roads::shape::Fault> = (shape.faults.iter())
            .filter(|fault| fault.1 == index)
            .map(|fault| fault.0)
            .collect();
        faults.sort();
        faults.dedup();
        for fault in faults {
            ui.text_warning(fault.what());
        }
    }

    fn point_settings(_: &Ui, _: f32, _: &mut Point) {}
}

impl PathPanel for rivers::network::Style {
    const ITEM: SceneItem = SceneItem::Rivers;
    const ALL: &'static str = "Rivers";
    const ALL_HELP: &'static str = "The rivers of the map, and the tools that draw and edit them.";
    const ONE: &'static str = "River";
    const ONE_LOWER: &'static str = "river";
    const NEW: &'static str = "New river";
    const TOOLS: [(Mode, &'static str, &'static str); 2] = [
        (
            Mode::Edit,
            "Edit",
            "Drag a point to move it, and onto another river to connect it. Click the selected \
             river to add a point. Del deletes the selected point.",
        ),
        (
            Mode::Draw,
            "Draw",
            "Click to add the points of a river. Start or pass on another river to connect to \
             it. Esc ends the river. The water flows from the higher end to the lower one.",
        ),
    ];
    const WIDEST: &'static str = "Bank height";
    const HEIGHT_HELP: &'static str =
        "The level of the water. On the ground, it is a little under the ground as it is \
         without rivers, and never higher than upstream. The arrow in the view gives the point \
         a level of its own.";

    fn ui(shell: &Shell) -> &PathUi {
        &shell.river_ui
    }

    fn ui_mut(shell: &mut Shell) -> &mut PathUi {
        &mut shell.river_ui
    }

    fn width(&self) -> f32 {
        self.width_m
    }

    fn settings(ui: &Ui, column: f32, style: &mut Self) -> bool {
        use rivers::network::{BANK_M, DEPTH_M, SHORE_M, SLOPE, WIDTH_M};
        let before = *style;
        setting(ui, column, "Width", WIDTH_M, "%.1f m", &mut style.width_m);
        ui.tooltip("Of the water.");
        setting(ui, column, "Depth", DEPTH_M, "%.1f m", &mut style.depth_m);
        ui.tooltip("Of the water in the middle of the channel.");
        setting(
            ui,
            column,
            "Bank height",
            BANK_M,
            "%.1f m",
            &mut style.bank_m,
        );
        ui.tooltip("How high the banks stand above the water.");
        percent(ui, column, "Bank slope", SLOPE, &mut style.slope);
        ui.tooltip("How steep the ground is where it is dug or filled beyond the banks.");
        setting(ui, column, "Shore", SHORE_M, "%.1f m", &mut style.shore_m);
        ui.tooltip("The strip of gravel on each side of the water.");
        *style = style.clamped();
        *style != before
    }

    fn facts(ui: &Ui, state: &EditorState, index: usize, column: f32) {
        let shape = state.map.courses.shape();
        let course = &shape.courses[index];
        label(ui, column, "Length");
        ui.text(format!("{:.0} m", course.length()));
        label(ui, column, "Fall");
        let ends = [course.stations.first(), course.stations.last()].map(|end| end.map(|s| s.y));
        if let [Some(first), Some(last)] = ends {
            ui.text(format!("{:.1} m", (first - last).abs()));
        }
        let mut faults: Vec<rivers::shape::Fault> = (shape.faults.iter())
            .filter(|fault| fault.1 == index)
            .map(|fault| fault.0)
            .collect();
        faults.sort();
        faults.dedup();
        for fault in faults {
            ui.text_warning(fault.what());
        }
    }

    fn point_settings(ui: &Ui, column: f32, point: &mut Point) {
        percent(ui, column, "Width here", FACTOR, &mut point.width);
        ui.tooltip("How wide the river is here, as a share of its width.");
        percent(ui, column, "Depth here", FACTOR, &mut point.depth);
        ui.tooltip("How deep the river is here, as a share of its depth.");
    }
}

/// A named slider between the two ends of `range`.
fn setting(ui: &Ui, column: f32, name: &str, range: (f32, f32), format: &str, value: &mut f32) {
    label(ui, column, name);
    slider(ui, &format!("##{name}"), range.0, range.1, format, value);
}

/// The same for a share that is shown in percent.
fn percent(ui: &Ui, column: f32, name: &str, range: (f32, f32), value: &mut f32) {
    let mut percent = 100.0 * *value;
    let range = (100.0 * range.0, 100.0 * range.1);
    setting(ui, column, name, range, "%.0f %%", &mut percent);
    // Only then, so that rounding does not count as a change.
    if percent != 100.0 * *value {
        *value = percent / 100.0;
    }
}

const NEW: usize = 0;
const DUPLICATE: usize = 1;
const DELETE: usize = 2;

const TOOL_HEIGHT: f32 = 28.0;

/// What was asked of a row, of one path or of the row that holds them all.
pub struct Asked {
    path: Option<PathId>,
    what: What,
}

enum What {
    Select,
    Rename,
    Renamed(String),
    Cancel,
    Choose(usize),
}

/// The menus of the right button: of the row of all the paths, and of a path.
fn menus<S: PathPanel>(room: bool) -> [ContextMenu; 2] {
    let item = |name, shortcut, enabled, choice| ContextEntry::Item {
        name,
        shortcut,
        enabled,
        choice,
    };
    let new = item(S::NEW, "", room, NEW);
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

/// The row of the paths and, if it is open, one for each of them.
pub fn rows<S: PathPanel>(
    ui: &Ui,
    state: &EditorState,
    shell: &Shell,
    open: Option<bool>,
    filter: &str,
) -> Vec<Asked> {
    let network = S::network(&state.map);
    let [of_all, of_one] = menus::<S>(network.has_room(2));
    let selected = (shell.selection == S::ITEM).then_some(S::tool(state).path);
    let mut asked = Vec::new();
    let mut row = |path: Option<PathId>, line: Line| {
        let actions = match path {
            Some(id) => ui.line((S::ONE_LOWER, id.0), line),
            None => ui.line(S::ALL, line),
        };
        let mut ask = |what| asked.push(Asked { path, what });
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
        name: S::ALL.to_owned(),
        help: S::ALL_HELP.to_owned(),
        selected: selected == Some(None),
        open,
        menu: Some(of_all),
        ..Default::default()
    };
    row(None, all);
    if open == Some(true) {
        let found = network.paths().iter();
        for path in found.filter(|path| is_listed(&path.name, filter)) {
            let line = Line {
                depth: 2,
                name: path.name.clone(),
                detail: format!("{:.1} m", path.style.width()),
                help: path.name.clone(),
                selected: selected == Some(Some(path.id)),
                renaming: S::ui(shell).rename == Some(path.id),
                menu: Some(of_one.clone()),
                ..Default::default()
            };
            row(Some(path.id), line);
        }
    }
    asked
}

/// Does what was asked of a row, once the tree is drawn.
pub fn answer<S: PathPanel>(ui: &Ui, state: &mut EditorState, shell: &mut Shell, asked: Asked) {
    let Asked { path, what } = asked;
    match what {
        What::Select => select::<S>(state, shell, path),
        What::Rename => S::ui_mut(shell).rename = path,
        What::Renamed(name) => {
            S::ui_mut(shell).rename = None;
            if let Some(id) = path {
                rename::<S>(state, id, &name);
            }
        }
        What::Cancel => S::ui_mut(shell).rename = None,
        What::Choose(NEW) => {
            select::<S>(state, shell, None);
            S::tool_mut(state).set_mode(Mode::Draw);
            ui.open_line(S::ALL);
        }
        What::Choose(DUPLICATE) => {
            if let Some(id) = path {
                duplicate::<S>(state, shell, id);
            }
        }
        What::Choose(_) => {
            if let Some(id) = path {
                delete::<S>(state, id);
            }
        }
    }
}

/// Selects a path, or all of them. It takes no tool: one that is in use stays from one path
/// to another of the same kind, and any other is put down.
fn select<S: PathPanel>(state: &mut EditorState, shell: &mut Shell, path: Option<PathId>) {
    if shell.selection != S::ITEM || S::tool(state).path != path {
        let kept = (shell.selection == S::ITEM).then(|| S::tool(state).mode());
        state.deselect_tool();
        // Taken again, which ends the path that was being drawn.
        S::tool_mut(state).set_mode(kept.unwrap_or(Mode::Off));
        *S::ui_mut(shell) = PathUi::default();
    }
    shell.selection = S::ITEM;
    S::tool_mut(state).select(path);
}

fn rename<S: PathPanel>(state: &mut EditorState, id: PathId, name: &str) {
    let name = name.trim();
    let end = (0..=name.len().min(MAX_NAME_BYTES))
        .rev()
        .find(|&end| name.is_char_boundary(end))
        .unwrap_or(0);
    if end == 0 {
        return;
    }
    S::edit(state, |network| {
        if let Some(path) = network.path_mut(id) {
            path.name = name[..end].to_owned();
        }
    });
}

fn duplicate<S: PathPanel>(state: &mut EditorState, shell: &mut Shell, id: PathId) {
    let network = S::network(&state.map);
    let at = network.paths().iter().position(|path| path.id == id);
    let Some(at) = at.filter(|&at| network.has_room(network.paths()[at].points.len())) else {
        return;
    };
    // Beside the first one, on the side that has more room.
    let course = &S::courses(S::shape(&state.map))[at];
    let side = course.spot(0).direction.perp() * (3.0 * network.paths()[at].style.reach() + 5.0);
    let farthest = |offset: Vec2| {
        (0..course.count()).fold(0.0f32, |most, station| {
            most.max((course.spot(station).at + offset).abs().max_element())
        })
    };
    let offset = if farthest(side) <= farthest(-side) {
        side
    } else {
        -side
    };
    let copy = S::edit(state, |network| {
        network.duplicate(id, &network.free_name(), offset)
    });
    if copy.is_some() {
        select::<S>(state, shell, copy);
    }
}

fn delete<S: PathPanel>(state: &mut EditorState, id: PathId) {
    S::edit(state, |network| network.remove(id));
    if S::tool(state).path == Some(id) {
        S::tool_mut(state).select(None);
    }
}

fn delete_point<S: PathPanel>(state: &mut EditorState, id: PointId) {
    S::edit(state, |network| network.remove_point(id));
    S::tool_mut(state).point = None;
}

/// F2 renames, Delete deletes the selected point or else the path, and Ctrl+D copies it.
/// Not while text is being typed, or a field or a point is held.
pub fn shortcuts<S: PathPanel>(sketch: &Sketch, state: &mut EditorState, shell: &mut Shell) {
    let selected = shell.selection == S::ITEM;
    let Some(id) = S::tool(state).path.filter(|_| selected) else {
        return;
    };
    if sketch.busy || S::ui(shell).rename.is_some() || S::tool(state).is_dragging() {
        return;
    }
    if sketch.is_key_pressed(VK_F2) {
        S::ui_mut(shell).rename = Some(id);
    } else if sketch.is_key_pressed(VK_DELETE) {
        match S::tool(state).point {
            Some(point) => delete_point::<S>(state, point),
            None => delete::<S>(state, id),
        }
    } else if sketch.input.ctrl() && sketch.is_key_pressed(VK_D) {
        duplicate::<S>(state, shell, id);
    }
}

pub fn draw<S: PathPanel>(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    if section(ui, "Tools", true) {
        let mode = S::tool(state).mode();
        let buttons = S::TOOLS.map(|(tool, name, help)| ToolButton {
            name,
            help,
            active: mode == tool,
            icon: None,
        });
        if let Some(picked) = button_grid(ui, "##paths", buttons, TOOL_HEIGHT) {
            // Clicking the tool in use puts it down.
            let picked = S::TOOLS[picked].0;
            state.deselect_tool();
            if mode != picked {
                S::tool_mut(state).set_mode(picked);
            }
        }
        if let Some((_, _, help)) = S::TOOLS.iter().find(|(tool, ..)| *tool == mode) {
            ui.text_wrapped(*help);
        }
    }
    let network = S::network(&state.map);
    let Some(path) = S::tool(state).path.and_then(|id| network.path(id)) else {
        if section(ui, &format!("Next {}", S::ONE_LOWER), true) {
            let column = value_column(ui, &[S::WIDEST]);
            S::settings(ui, column, &mut S::tool_mut(state).style);
        }
        return;
    };
    let (id, name, mut own) = (path.id, path.name.clone(), path.style);
    let open = section(ui, S::ONE, true);
    ui.same_line();
    let removed = ui.icon_button(&format!("Delete the {}", S::ONE_LOWER), Picture::Trash);
    ui.tooltip(format!("Delete the {}. Del does it too.", S::ONE_LOWER));
    if removed {
        delete::<S>(state, id);
        return;
    }
    if open {
        let column = value_column(ui, &[S::WIDEST]);
        label(ui, column, "Name");
        let mut text = (S::ui_mut(shell).name_edit.take()).unwrap_or_else(|| name.clone());
        match ui.field(&format!("##{}_name{}", S::ONE_LOWER, id.0), "", &mut text) {
            Some(true) if text != name => rename::<S>(state, id, &text),
            None if text != name => S::ui_mut(shell).name_edit = Some(text),
            _ => {}
        }
        if S::settings(ui, column, &mut own) {
            // The next path is like the last one that was set.
            S::tool_mut(state).style = own;
            S::edit(state, |network| {
                if let Some(path) = network.path_mut(id) {
                    path.style = own;
                }
            });
        }
        let at = (S::network(&state.map).paths().iter()).position(|path| path.id == id);
        if let Some(at) = at {
            S::facts(ui, state, at, column);
        }
    }
    if let Some(point) = S::tool(state).point {
        point_properties::<S>(ui, state, point);
    }
}

/// The height of a point, and what is connected there.
fn point_properties<S: PathPanel>(ui: &Ui, state: &mut EditorState, id: PointId) {
    let network = S::network(&state.map);
    let Some(&point) = network.points().get(&id) else {
        return;
    };
    let uses = network.uses().get(&id).map_or(0, Vec::len);
    let open = section(ui, "Point", true);
    if uses > 1 {
        ui.same_line();
        let disconnected = ui.icon_button("Disconnect", Picture::Unlink);
        ui.tooltip(format!(
            "Disconnect: gives each {} that meets here an end of its own.",
            S::ONE_LOWER
        ));
        if disconnected {
            S::edit(state, |network| network.disconnect(id));
            return;
        }
    }
    ui.same_line();
    let removed = ui.icon_button("Delete the point", Picture::Trash);
    ui.tooltip("Delete the point. Del does it too.");
    if removed {
        delete_point::<S>(state, id);
        return;
    }
    if !open {
        return;
    }
    let y = (network.paths().iter().zip(S::courses(S::shape(&state.map))))
        .find_map(|(path, course)| {
            let at = path.points.iter().position(|&other| other == id)?;
            Some(course.spot(course.knots()[at]).y)
        })
        .unwrap_or_default();
    let column = value_column(ui, &["Depth here"]);
    let mut new = point;
    label(ui, column, "Height");
    let mut fixed = usize::from(new.height != Height::Auto);
    if ui.combo("##height", &mut fixed, &["On the ground", "Fixed"]) {
        new.height = if fixed == 1 {
            Height::Fixed(y)
        } else {
            Height::Auto
        };
    }
    ui.tooltip(S::HEIGHT_HELP);
    label(ui, column, "Elevation");
    let mut elevation = y;
    let [min, max] = [HEIGHT_M.0, HEIGHT_M.1];
    let scale = Scale::Drag(0.1);
    if ui.slider("##elevation", [min, max], scale, "%.1f m", &mut elevation) {
        new.height = Height::Fixed(elevation.clamp(min, max));
    }
    S::point_settings(ui, column, &mut new);
    if new != point {
        S::edit(state, |network| {
            if let Some(point) = network.point_mut(id) {
                *point = new;
            }
        });
    }
}
