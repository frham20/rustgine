//! The tools of the roads and of the rivers in the view. Edit moves the points, raises and
//! lowers the selected one, and adds one where the curve of the selected path is clicked.
//! Draw adds paths point by point. Both connect to what is under the mouse: a point or the
//! curve of a path of the same kind.
//!
//! The mouse is followed on the natural relief, which stays the same while the ground
//! under a path that is dragged changes. A drag starts every frame from the paths as they
//! were when it began, so that what it passes over is left as it was.

use super::{pick::pick_on, transform_gizmo::unit_at, transform_tool::nearest_on_line};
use crate::{
    editor::{EditorState, ViewState},
    interface::{MouseButton, Sketch, VK_ESCAPE},
    renderer::{DeckPoint, RoadMark, Stroke},
    rivers, roads,
    splines::{
        curve::{nearest, trace},
        network::{Height, Network, PathId, Place, PointId, Style, HEIGHT_M},
    },
    terrain::map::TerrainMap,
};
use glam::{Vec2, Vec3};
use std::{collections::BTreeMap, ops::Range, sync::Arc};

/// How near the mouse has to be to a point and to a curve to take it, in interface units.
const PICK_POINT: f32 = 12.0;
const PICK_CURVE: f32 = 9.0;
/// How far the mouse goes before a press on a point moves it.
const HOLD: f32 = 3.0;
/// Two points that follow each other are at least this far apart, in metres.
const APART_M: f32 = 1.0;
/// The step of Ctrl on the handle of the height.
const SNAP_M: f32 = 1.0;
/// The lines are drawn in pieces about this long, in interface units.
const PIECE: f32 = 8.0;

const SHADOW: [f32; 4] = [0.0, 0.0, 0.0, 0.6];
/// Behind the numbers beside the mouse.
const PLATE: [f32; 4] = [0.06, 0.06, 0.07, 0.82];
const SELECTED: [f32; 4] = [1.0, 0.78, 0.25, 1.0];
const HOVERED: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const CONNECT: [f32; 4] = [0.35, 0.95, 0.5, 1.0];
const FAULT: [f32; 4] = [1.0, 0.25, 0.2, 1.0];
const UP: [f32; 4] = [0.45, 0.85, 0.35, 1.0];

/// The height, the direction and the width of a path at one of its stations.
#[derive(Clone, Copy)]
pub struct Spot {
    pub at: Vec2,
    pub y: f32,
    /// Of length 1.
    pub direction: Vec2,
    /// Half the width.
    pub half: f32,
    /// How far it is from the first point.
    pub s: f32,
}

/// A path in space, as the tools see it.
pub trait Course {
    fn id(&self) -> PathId;
    fn count(&self) -> usize;
    fn spot(&self, at: usize) -> Spot;
    /// The station of each point of the path.
    fn knots(&self) -> &[usize];
}

macro_rules! course {
    ($course:ty, |$station:ident| $half:expr) => {
        impl Course for $course {
            fn id(&self) -> PathId {
                self.id
            }

            fn count(&self) -> usize {
                self.stations.len()
            }

            fn spot(&self, at: usize) -> Spot {
                let $station = &self.stations[at];
                Spot {
                    at: $station.at,
                    y: $station.y,
                    direction: $station.direction,
                    half: $half,
                    s: $station.s,
                }
            }

            fn knots(&self) -> &[usize] {
                &self.knots
            }
        }
    };
}
course!(roads::shape::Line, |station| station.section.half);
course!(rivers::shape::Course, |station| station.half);

/// A kind of path that the tools draw and edit: the roads, or the rivers.
pub trait Splines: Style {
    type Course: Course;
    type Shape;
    /// The colour of a line that is not selected.
    const PLAIN: [f32; 4];

    fn network(map: &TerrainMap) -> &Network<Self>;
    /// The paths in space, in the order of those of the network.
    fn shape(map: &TerrainMap) -> &Arc<Self::Shape>;
    fn courses(shape: &Self::Shape) -> &[Self::Course];
    /// The stretches that are wrong, by path and stations.
    fn faults(shape: &Self::Shape) -> impl Iterator<Item = (usize, &Range<usize>)>;
    fn tool(state: &EditorState) -> &SplineTool<Self>;
    fn tool_mut(state: &mut EditorState) -> &mut SplineTool<Self>;
    /// Changes the network and the ground that it shapes, as a part of one undo step.
    fn edit<T>(state: &mut EditorState, edit: impl FnOnce(&mut Network<Self>) -> T) -> T;
}

impl Splines for roads::network::Style {
    type Course = roads::shape::Line;
    type Shape = roads::shape::Shape;
    const PLAIN: [f32; 4] = [0.92, 0.92, 0.92, 0.9];

    fn network(map: &TerrainMap) -> &Network<Self> {
        map.roads.network()
    }

    fn shape(map: &TerrainMap) -> &Arc<Self::Shape> {
        map.roads.shape()
    }

    fn courses(shape: &Self::Shape) -> &[Self::Course] {
        &shape.lines
    }

    fn faults(shape: &Self::Shape) -> impl Iterator<Item = (usize, &Range<usize>)> {
        shape.faults.iter().map(|fault| (fault.1, &fault.2))
    }

    fn tool(state: &EditorState) -> &SplineTool<Self> {
        &state.roads
    }

    fn tool_mut(state: &mut EditorState) -> &mut SplineTool<Self> {
        &mut state.roads
    }

    fn edit<T>(state: &mut EditorState, edit: impl FnOnce(&mut Network<Self>) -> T) -> T {
        state.edit_roads(edit)
    }
}

impl Splines for rivers::network::Style {
    type Course = rivers::shape::Course;
    type Shape = rivers::shape::Shape;
    const PLAIN: [f32; 4] = [0.45, 0.75, 1.0, 0.9];

    fn network(map: &TerrainMap) -> &Network<Self> {
        map.courses.network()
    }

    fn shape(map: &TerrainMap) -> &Arc<Self::Shape> {
        map.courses.shape()
    }

    fn courses(shape: &Self::Shape) -> &[Self::Course] {
        &shape.courses
    }

    fn faults(shape: &Self::Shape) -> impl Iterator<Item = (usize, &Range<usize>)> {
        shape.faults.iter().map(|fault| (fault.1, &fault.2))
    }

    fn tool(state: &EditorState) -> &SplineTool<Self> {
        &state.rivers
    }

    fn tool_mut(state: &mut EditorState) -> &mut SplineTool<Self> {
        &mut state.rivers
    }

    fn edit<T>(state: &mut EditorState, edit: impl FnOnce(&mut Network<Self>) -> T) -> T {
        state.edit_rivers(edit)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Mode {
    #[default]
    Off,
    Edit,
    Draw,
}

/// The path that is being drawn.
enum Chain<S: Splines> {
    /// Its first point, which is no path yet, over these paths.
    From { place: Place, shape: Arc<S::Shape> },
    /// The path, and which end grows.
    On { path: PathId, from_start: bool },
}

struct Drag<S: Splines> {
    /// The point, among the paths from before.
    id: PointId,
    before: Network<S>,
    shape: Arc<S::Shape>,
    held: Held,
}

enum Held {
    /// The point itself: where the mouse took it, and how far that was from its middle.
    Point { press: Vec2, off: Vec2, moved: bool },
    /// The handle of its height: how high it was, and where on the handle the mouse is.
    Height { y: f32, grab: f32 },
}

pub struct SplineTool<S: Splines> {
    mode: Mode,
    /// What is selected. It can be gone, until the next frame of the tool.
    pub path: Option<PathId>,
    pub point: Option<PointId>,
    /// What the next path that is drawn is like.
    pub style: S,
    chain: Option<Chain<S>>,
    drag: Option<Drag<S>>,
}

impl<S: Splines> Default for SplineTool<S> {
    fn default() -> Self {
        Self {
            mode: Mode::Off,
            path: None,
            point: None,
            style: S::default(),
            chain: None,
            drag: None,
        }
    }
}

impl<S: Splines> SplineTool<S> {
    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn is_active(&self) -> bool {
        self.mode != Mode::Off
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.chain = None;
        self.drag = None;
    }

    /// Selects a path, or none, and no point.
    pub fn select(&mut self, path: Option<PathId>) {
        self.path = path;
        self.point = None;
    }

    /// Ends the path that is being drawn, or lets go of the selected point. Returns whether
    /// there was one.
    pub fn step_back(&mut self) -> bool {
        self.chain.take().is_some() || self.is_active() && self.point.take().is_some()
    }
}

/// Runs once per frame while the roads or the rivers are selected in the scene: draws them over the view
/// and lets the mouse edit them. Returns the lines and the dots that the renderer draws.
pub fn update<S: Splines>(sketch: &Sketch, state: &mut EditorState) -> Vec<RoadMark> {
    let Some(view) = state.view else {
        S::tool_mut(state).drag = None;
        return Vec::new();
    };
    forget_missing::<S>(state);
    let mouse = sketch.mouse();
    let mut hover = None;
    let mut note = None;
    match S::tool(state).mode {
        Mode::Off => {}
        _ if S::tool(state).drag.is_some() => note = drag::<S>(sketch, state, &view),
        Mode::Edit => {
            if let Some(ray) = view.ray {
                hover = edit::<S>(sketch, state, &view, ray);
            }
        }
        Mode::Draw => {
            if view.ray.is_some() {
                let free = |_: PointId| true;
                hover = target::<S>(&view, &state.map, mouse, free, |_, _| true)
                    .or_else(|| under(&view, &state.map, mouse, None).map(Place::Ground));
                if let Some(place) = hover {
                    note = draw_path::<S>(sketch, state, place);
                }
            }
        }
    }
    let mut overlay = Overlay {
        sketch,
        view: &view,
        map: &state.map,
        tool: S::tool(state),
        marks: Vec::new(),
    };
    let [left, top] = view.position;
    let [width, height] = view.size;
    sketch.clipped([left, top], [left + width, top + height], || {
        overlay.draw(hover);
        if let Some(note) = note {
            let at = mouse + Vec2::new(18.0, 14.0);
            let end = at + sketch.text_size(&note);
            sketch.rect_filled((at - 5.0).to_array(), (end + 5.0).to_array(), PLATE, 4.0);
            sketch.text(at.to_array(), HOVERED, &note);
        }
    });
    overlay.marks
}

/// Lets go of what an undo or a deletion took away.
fn forget_missing<S: Splines>(state: &mut EditorState) {
    // Apart from the state for a moment, so that the tool can change.
    let mut tool = std::mem::take(S::tool_mut(state));
    let network = S::network(&state.map);
    tool.path = tool.path.filter(|&id| network.path(id).is_some());
    tool.point = tool.point.filter(|id| network.points().contains_key(id));
    let stands = match &tool.chain {
        Some(Chain::From { shape, .. }) => Arc::ptr_eq(shape, S::shape(&state.map)),
        Some(Chain::On { path, .. }) => network.path(*path).is_some(),
        None => true,
    };
    if !stands {
        tool.chain = None;
    }
    *S::tool_mut(state) = tool;
}

/// Where each point of the paths is in space.
fn spots<S: Splines>(network: &Network<S>, shape: &S::Shape) -> BTreeMap<PointId, DeckPoint> {
    (network.paths().iter().zip(S::courses(shape)))
        .flat_map(|(path, course)| {
            path.points
                .iter()
                .zip(course.knots())
                .map(|(&id, &knot)| (id, on_deck(course.spot(knot))))
        })
        .collect()
}

/// Where a point of the picture is on the natural relief and on the water, or at an
/// elevation, within the map.
fn under(view: &ViewState, map: &TerrainMap, at: Vec2, level: Option<f32>) -> Option<Vec2> {
    let (eye, direction) = view.ray_through(at);
    let on_level = |y: f32| {
        // The view lowers what is far, so the ray rises over the flat map.
        let mut away = 0.0;
        for _ in 0..4 {
            let flat = Vec2::new(direction.x, direction.z).length() * away;
            away = (y - eye.y - view.curve * flat * flat) / direction.y;
        }
        let hit = eye + direction * away;
        (away > 0.0 && away.is_finite()).then_some(Vec2::new(hit.x, hit.z))
    };
    let half = 0.5 * map.side_m();
    let hit = match level {
        Some(y) => on_level(y)?,
        None => {
            let hit = pick_on(map, map.natural(), eye, direction, view.curve)?;
            if hit.y < map.water_level && eye.y > map.water_level {
                on_level(map.water_level)?
            } else {
                Vec2::new(hit.x, hit.z)
            }
        }
    };
    Some(hit.clamp(Vec2::splat(-half), Vec2::splat(half)))
}

/// The point or the curve of a path that is under the mouse: a point that `free` allows, or
/// else the curve of a path between two points, by its place among the paths and that of the
/// first point, if `open` allows it.
fn target<S: Splines>(
    view: &ViewState,
    map: &TerrainMap,
    mouse: Vec2,
    free: impl Fn(PointId) -> bool,
    open: impl Fn(usize, usize) -> bool,
) -> Option<Place> {
    let (network, shape) = (S::network(map), S::shape(map));
    target_of::<S>(network, shape, view, mouse, free, open)
}

fn target_of<S: Splines>(
    network: &Network<S>,
    shape: &S::Shape,
    view: &ViewState,
    mouse: Vec2,
    free: impl Fn(PointId) -> bool,
    open: impl Fn(usize, usize) -> bool,
) -> Option<Place> {
    let point = spots(network, shape)
        .into_iter()
        .filter(|&(id, _)| free(id))
        .filter_map(|(id, at)| Some((id, mouse.distance(view.project(at.middle)?.0.into()))))
        .filter(|&(_, distance)| distance < PICK_POINT)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((id, _)) = point {
        return Some(Place::Point(id));
    }
    let mut best = (PICK_CURVE, None);
    for (index, course) in S::courses(shape).iter().enumerate() {
        let on_screen = |at: usize| {
            let spot = course.spot(at);
            let point = Vec3::new(spot.at.x, spot.y, spot.at.y);
            view.project(point).map(|(screen, _)| Vec2::from(screen))
        };
        let mut from = on_screen(0);
        for at in 0..course.count() - 1 {
            let to = on_screen(at + 1);
            if let (Some(a), Some(b)) = (from, to) {
                let (t, distance) = nearest(a, b, mouse);
                if distance < best.0 {
                    let span = span_of(course, at);
                    if open(index, span) {
                        best = (distance, Some((index, span, at, t)));
                    }
                }
            }
            from = to;
        }
    }
    let (index, span, at, t) = best.1?;
    let course = &S::courses(shape)[index];
    let (a, b) = (course.spot(at), course.spot(at + 1));
    Some(Place::Curve {
        path: course.id(),
        span,
        s: a.s + (b.s - a.s) * t,
        position: a.at.lerp(b.at, t),
        y: a.y + (b.y - a.y) * t,
    })
}

/// The place in the path of the point before the station `at`.
fn span_of(course: &impl Course, at: usize) -> usize {
    course.knots().partition_point(|&knot| knot <= at) - 1
}

/// The place of an entry of the picture in the world.
fn place_in_space<S: Splines>(map: &TerrainMap, place: Place) -> Option<Vec3> {
    let network = S::network(map);
    match place {
        Place::Ground(at) => {
            let y = map.natural_at(at).max(map.water_level);
            Some(Vec3::new(at.x, y, at.y))
        }
        Place::Point(id) => (spots(network, S::shape(map)).get(&id)).map(|at| at.middle),
        Place::Curve { position, y, .. } => Some(Vec3::new(position.x, y, position.y)),
    }
}

/// The base and the tip of the handle that raises and lowers the selected point.
fn handle<S: Splines>(
    view: &ViewState,
    map: &TerrainMap,
    tool: &SplineTool<S>,
) -> Option<[Vec3; 2]> {
    let id = tool.point.filter(|_| tool.mode == Mode::Edit)?;
    let base = spots(S::network(map), S::shape(map)).get(&id)?.middle;
    let length = unit_at(view, base)?;
    Some([base, base + Vec3::Y * length])
}

/// The Edit tool while nothing is held. Returns what is under the mouse.
fn edit<S: Splines>(
    sketch: &Sketch,
    state: &mut EditorState,
    view: &ViewState,
    ray: (Vec3, Vec3),
) -> Option<Place> {
    let mouse = sketch.mouse();
    let clicked = sketch.is_mouse_clicked(MouseButton::Left);
    let begin = |state: &mut EditorState, id, held| {
        let drag = Drag {
            id,
            before: S::network(&state.map).clone(),
            shape: S::shape(&state.map).clone(),
            held,
        };
        let tool = S::tool_mut(state);
        tool.point = Some(id);
        tool.drag = Some(drag);
    };
    let handle = handle(view, &state.map, S::tool(state));
    if let (Some([base, tip]), Some(id)) = (handle, S::tool(state).point) {
        let ends = [base.lerp(tip, 0.25), tip].map(|at| view.project(at).map(|(at, _)| at.into()));
        if let [Some(a), Some(b)] = ends {
            if nearest(a, b, mouse).1 < PICK_CURVE {
                if clicked {
                    if let Some(grab) = nearest_on_line(view.lowered(base), Vec3::Y, ray) {
                        begin(state, id, Held::Height { y: base.y, grab });
                    }
                }
                return None;
            }
        }
    }
    let hover = target::<S>(view, &state.map, mouse, |_| true, |_, _| true);
    if !clicked {
        return hover;
    }
    match hover {
        Some(Place::Point(id)) => {
            let network = S::network(&state.map);
            let holds =
                |path: PathId| (network.path(path)).is_some_and(|path| path.points.contains(&id));
            if !S::tool(state).path.is_some_and(holds) {
                let path = network
                    .paths()
                    .iter()
                    .find(|path| path.points.contains(&id))
                    .map(|path| path.id);
                S::tool_mut(state).path = path;
            }
            hold::<S>(state, view, mouse, id, begin);
        }
        Some(place @ Place::Curve { path, .. }) => {
            if S::tool(state).path != Some(path) {
                S::tool_mut(state).select(Some(path));
            } else if S::network(&state.map).has_room(1) {
                let id = S::edit(state, |network| network.point_at(place));
                hold::<S>(state, view, mouse, id, begin);
            }
        }
        _ => S::tool_mut(state).point = None,
    }
    hover
}

/// Takes the point `id` under the mouse.
fn hold<S: Splines>(
    state: &mut EditorState,
    view: &ViewState,
    mouse: Vec2,
    id: PointId,
    begin: impl Fn(&mut EditorState, PointId, Held),
) {
    let spot = place_in_space::<S>(&state.map, Place::Point(id));
    let middle = spot.and_then(|at| view.project(at));
    let held = Held::Point {
        press: mouse,
        off: middle.map_or(Vec2::ZERO, |(at, _)| Vec2::from(at) - mouse),
        moved: false,
    };
    begin(state, id, held);
}

/// Follows the mouse with what is held, until the button is up. Returns the numbers to show.
fn drag<S: Splines>(sketch: &Sketch, state: &mut EditorState, view: &ViewState) -> Option<String> {
    let mut drag = S::tool_mut(state).drag.take()?;
    if !view.pressed {
        return None;
    }
    let id = drag.id;
    if sketch.is_key_pressed(VK_ESCAPE) {
        S::edit(state, |network| *network = drag.before);
        S::tool_mut(state).point = Some(id);
        return None;
    }
    let mouse = sketch.mouse();
    let &point = drag.before.points().get(&id)?;
    let mut network = drag.before.clone();
    let mut now = id;
    let mut note = None;
    match &mut drag.held {
        Held::Point { press, off, moved } => {
            *moved |= mouse.distance(*press) > HOLD;
            if *moved {
                let near = neighbours(&drag.before, id);
                let place = target_of::<S>(
                    &drag.before,
                    &drag.shape,
                    view,
                    mouse,
                    |other| other != id && !near.points.contains(&other),
                    |path, span| !near.spans.contains(&(path, span)),
                );
                let level = match point.height {
                    Height::Auto => None,
                    Height::Fixed(y) => Some(y),
                };
                if let Some(place) = place {
                    now = network.connect(id, place);
                    note = Some("Connect".to_owned());
                } else if let Some(at) = under(view, &state.map, mouse + *off, level) {
                    if let Some(point) = network.point_mut(id) {
                        point.position = at;
                    }
                } else {
                    network = S::network(&state.map).clone();
                }
            }
        }
        Held::Height { y, grab } => {
            let base = Vec3::new(point.position.x, *y, point.position.y);
            let ray = view.ray_through(mouse);
            if let Some(along) = nearest_on_line(view.lowered(base), Vec3::Y, ray) {
                let mut height = *y + along - *grab;
                if sketch.input.ctrl() {
                    height = (height / SNAP_M).round() * SNAP_M;
                }
                let height = height.clamp(HEIGHT_M.0, HEIGHT_M.1);
                if let Some(point) = network.point_mut(id) {
                    point.height = Height::Fixed(height);
                }
                note = Some(format!("{height:.1} m ({:+.1} m)", height - *y));
            }
        }
    }
    S::edit(state, |paths| *paths = network);
    let tool = S::tool_mut(state);
    tool.point = Some(now);
    tool.drag = Some(drag);
    note
}

/// What a point cannot be connected to, since the path would turn back on itself.
struct Neighbours {
    points: Vec<PointId>,
    /// Between two points, by path and first point.
    spans: Vec<(usize, usize)>,
}

fn neighbours<S: Splines>(network: &Network<S>, id: PointId) -> Neighbours {
    let mut near = Neighbours {
        points: Vec::new(),
        spans: Vec::new(),
    };
    for (index, path) in network.paths().iter().enumerate() {
        for at in (0..path.points.len()).filter(|&at| path.points[at] == id) {
            // The curve changes up to two points away from the one that moves.
            near.spans
                .extend((at.saturating_sub(2)..=at + 1).map(|span| (index, span)));
            for next in [at.wrapping_sub(1), at + 1] {
                near.points.extend(path.points.get(next));
            }
        }
    }
    near
}

/// The Draw tool: a click adds a point at `place`. Returns the numbers to show.
fn draw_path<S: Splines>(sketch: &Sketch, state: &mut EditorState, place: Place) -> Option<String> {
    let clicked = sketch.is_mouse_clicked(MouseButton::Left);
    let to = place_in_space::<S>(&state.map, place)?;
    let from = last_places(&state.map, S::tool(state)).last().copied();
    if let Some(from) = from {
        let length = Vec2::new(from.x, from.z).distance(Vec2::new(to.x, to.z));
        if length < APART_M {
            return None;
        }
        if !clicked {
            let grade = 100.0 * (to.y - from.y) / length;
            return Some(format!("{length:.0} m   {grade:+.1} %"));
        }
    }
    // A new path can add two points.
    if !clicked || !S::network(&state.map).has_room(2) {
        return None;
    }
    let chain = match S::tool_mut(state).chain.take() {
        None => {
            let network = S::network(&state.map);
            // From a free end of the selected path, that path goes on.
            let end = S::tool(state).path.and_then(|id| {
                let path = network.path(id)?;
                let Place::Point(point) = place else {
                    return None;
                };
                let uses = (network.paths().iter().flat_map(|path| &path.points))
                    .filter(|&&other| other == point)
                    .count();
                let from_start = path.points.first() == Some(&point);
                let at_end = from_start || path.points.last() == Some(&point);
                (uses == 1 && at_end).then_some(Chain::On {
                    path: id,
                    from_start,
                })
            });
            end.unwrap_or_else(|| Chain::From {
                place,
                shape: S::shape(&state.map).clone(),
            })
        }
        Some(Chain::From { place: first, .. }) => {
            let style = S::tool(state).style;
            let path = S::edit(state, |network| {
                network.add(&network.free_name(), style, &[first, place])
            });
            S::tool_mut(state).select(Some(path));
            Chain::On {
                path,
                from_start: false,
            }
        }
        Some(Chain::On { path, from_start }) => {
            S::edit(state, |network| network.extend(path, from_start, place));
            Chain::On { path, from_start }
        }
    };
    S::tool_mut(state).chain = Some(chain);
    None
}

/// The last places of the path that is being drawn, up to three: they shape the curve to
/// the mouse.
fn last_places<S: Splines>(map: &TerrainMap, tool: &SplineTool<S>) -> Vec<Vec3> {
    match &tool.chain {
        None => Vec::new(),
        Some(Chain::From { place, .. }) => place_in_space::<S>(map, *place).into_iter().collect(),
        Some(Chain::On { path, from_start }) => {
            let paths = S::network(map).paths();
            let Some(at) = paths.iter().position(|other| other.id == *path) else {
                return Vec::new();
            };
            let course = &S::courses(S::shape(map))[at];
            let mut knots = course.knots().to_vec();
            if *from_start {
                knots.reverse();
            }
            knots[knots.len().saturating_sub(3)..]
                .iter()
                .map(|&knot| {
                    let spot = course.spot(knot);
                    Vec3::new(spot.at.x, spot.y, spot.at.y)
                })
                .collect()
        }
    }
}

/// The curve that a path through `places` follows, for one that is being drawn.
fn curve(places: &[Vec2]) -> Vec<Vec2> {
    let [first, second, ..] = places[..] else {
        return places.to_vec();
    };
    let last = places.len() - 1;
    let mut around = places.to_vec();
    around.insert(0, 2.0 * first - second);
    around.push(2.0 * places[last] - places[last - 1]);
    trace(&around, 2.0).0.iter().map(|step| step.at).collect()
}

/// What shows over the view.
struct Overlay<'a, S: Splines> {
    sketch: &'a Sketch<'a>,
    view: &'a ViewState,
    map: &'a TerrainMap,
    tool: &'a SplineTool<S>,
    /// The lines and the dots, which the renderer draws: only the GPU can tell which of
    /// thousands of pieces are behind a hill, at every frame.
    marks: Vec<RoadMark>,
}

fn on_deck(spot: Spot) -> DeckPoint {
    DeckPoint {
        middle: Vec3::new(spot.at.x, spot.y, spot.at.y),
        across: spot.direction.perp() * spot.half,
    }
}

/// A place that is on no path.
fn off_road(middle: Vec3) -> DeckPoint {
    DeckPoint {
        middle,
        across: Vec2::ZERO,
    }
}

impl<'a, S: Splines> Overlay<'a, S> {
    /// A line through places of the world, whose colour can change on the way. On a path, it
    /// runs `side` times as far from the middle as the edge of the deck.
    fn line(&mut self, points: impl Iterator<Item = (DeckPoint, [f32; 4])>, side: f32, width: f32) {
        let [left, top] = self.view.position;
        let low = Vec2::new(left, top) - PIECE;
        let high = low + Vec2::from(self.view.size) + 2.0 * PIECE;
        let scale = self.sketch.scale;
        let mut from: Option<(DeckPoint, Vec2, [f32; 4])> = None;
        let mut points = points.peekable();
        while let Some((point, color)) = points.next() {
            let Some((at, _)) = self.view.project(point.at(side)) else {
                from = None;
                continue;
            };
            let at = Vec2::from(at);
            let Some((start, last, shade)) = from else {
                from = Some((point, at, color));
                continue;
            };
            if last.distance(at) < PIECE && shade == color && points.peek().is_some() {
                continue;
            }
            from = Some((point, at, color));
            if last.max(at).cmplt(low).any() || last.min(at).cmpgt(high).any() {
                continue;
            }
            let stroke = Stroke {
                color: shade,
                width: (width * scale).max(1.0),
                outline: scale,
            };
            self.marks
                .push(RoadMark::line([start, point], side, stroke));
        }
    }

    fn dot(&mut self, at: DeckPoint, radius: f32, color: [f32; 4]) {
        let scale = self.sketch.scale;
        let stroke = Stroke {
            color,
            width: 2.0 * radius * scale,
            outline: 1.5 * scale,
        };
        self.marks.push(RoadMark::dot(at, stroke));
    }

    fn draw(&mut self, hover: Option<Place>) {
        let (network, shape) = (S::network(self.map), S::shape(self.map));
        let mut faults: BTreeMap<usize, Vec<&Range<usize>>> = BTreeMap::new();
        for (index, range) in S::faults(shape) {
            faults.entry(index).or_default().push(range);
        }
        for (index, course) in S::courses(shape).iter().enumerate() {
            let selected = self.tool.path == Some(course.id());
            let mut colors = vec![if selected { SELECTED } else { S::PLAIN }; course.count()];
            for range in faults.get(&index).into_iter().flatten() {
                colors[range.start..=range.end].fill(FAULT);
            }
            let points = || {
                (0..course.count())
                    .map(|at| on_deck(course.spot(at)))
                    .zip(colors.iter().copied())
            };
            self.line(points(), 0.0, if selected { 2.5 } else { 1.5 });
            if selected {
                self.line(points(), -1.0, 1.0);
                self.line(points(), 1.0, 1.0);
            }
        }
        if !self.tool.is_active() {
            return;
        }
        let own = self.tool.path.and_then(|id| network.path(id));
        for (id, at) in spots(network, shape) {
            let selected = self.tool.point == Some(id);
            let color = match () {
                _ if selected => SELECTED,
                _ if hover == Some(Place::Point(id)) => HOVERED,
                _ => S::PLAIN,
            };
            let on_path = own.is_some_and(|path| path.points.contains(&id));
            let radius = if selected {
                6.0
            } else if on_path {
                5.0
            } else {
                3.5
            };
            self.dot(at, radius, color);
        }
        if let Some([base, tip]) = handle(self.view, self.map, self.tool) {
            self.arrow(base, tip);
        }
        let connecting = match hover {
            Some(Place::Ground(_)) | None => None,
            Some(place) => place_in_space::<S>(self.map, place),
        };
        if let Some((at, _)) = connecting.and_then(|at| self.view.project(at)) {
            let color = if self.tool.mode == Mode::Draw {
                CONNECT
            } else {
                HOVERED
            };
            self.sketch.circle(at, 10.0, SHADOW, 4.0);
            self.sketch.circle(at, 10.0, color, 2.0);
        }
        if self.tool.mode == Mode::Draw {
            self.next_stretch(hover);
        }
    }

    /// The handle of the height.
    fn arrow(&self, base: Vec3, tip: Vec3) {
        let ends = [base, tip].map(|at| self.view.project(at).map(|(at, _)| Vec2::from(at)));
        let [Some(from), Some(to)] = ends else {
            return;
        };
        let along = (to - from).normalize_or_zero();
        let side = along.perp() * 6.0;
        let head = to + along * 12.0;
        self.sketch
            .line(from.to_array(), to.to_array(), SHADOW, 5.0);
        self.sketch.line(from.to_array(), to.to_array(), UP, 3.0);
        let corners = [head, to - side, to + side].map(|at| at.to_array());
        self.sketch.triangle_filled(corners, UP);
    }

    /// Where the path that is being drawn would go with a click on `place`.
    fn next_stretch(&mut self, place: Option<Place>) {
        let mut places = last_places(self.map, self.tool);
        let Some(&from) = places.last() else {
            return;
        };
        self.dot(off_road(from), 5.0, SELECTED);
        let Some(to) = place.and_then(|place| place_in_space::<S>(self.map, place)) else {
            return;
        };
        places.push(to);
        let flat: Vec<Vec2> = places.iter().map(|at| Vec2::new(at.x, at.z)).collect();
        let whole = curve(&flat);
        // Only from the last point on: what is before it is there already.
        let start = (whole.iter().rposition(|&at| at == flat[flat.len() - 2])).unwrap_or(0);
        let points = whole[start..].iter().map(|&at| {
            let y = self.map.natural_at(at).max(self.map.water_level);
            (off_road(Vec3::new(at.x, y, at.y)), CONNECT)
        });
        self.line(points, 0.0, 2.0);
    }
}
