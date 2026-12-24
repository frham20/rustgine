//! The tools of the roads in the view. Edit moves the points, raises and lowers the
//! selected one, and adds one where the curve of the selected road is clicked. Draw adds
//! roads point by point. Both connect to what is under the mouse: a point or the curve of
//! a road.
//!
//! The mouse is followed on the relief without roads, which stays the same while the ground
//! under a road that is dragged changes. A drag starts every frame from the roads as they
//! were when it began, so that what it passes over is left as it was.

use super::{pick::pick_on, transform_gizmo::unit_at, transform_tool::nearest_on_line};
use crate::{
    editor::{EditorState, ViewState},
    interface::{MouseButton, Sketch, VK_ESCAPE},
    renderer::{DeckPoint, RoadMark, Stroke},
    roads::{
        network::{Height, Place, PointId, RoadId, RoadNetwork, Style, HEIGHT_M},
        shape::{curve, nearest, Line, Shape, Station},
    },
    terrain::map::TerrainMap,
};
use glam::{Vec2, Vec3};
use std::{collections::BTreeMap, sync::Arc};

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
const PLAIN: [f32; 4] = [0.92, 0.92, 0.92, 0.9];
const SELECTED: [f32; 4] = [1.0, 0.78, 0.25, 1.0];
const HOVERED: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const CONNECT: [f32; 4] = [0.35, 0.95, 0.5, 1.0];
const FAULT: [f32; 4] = [1.0, 0.25, 0.2, 1.0];
const UP: [f32; 4] = [0.45, 0.85, 0.35, 1.0];

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Mode {
    #[default]
    Off,
    Edit,
    Draw,
}

/// The road that is being drawn.
enum Chain {
    /// Its first point, which is no road yet, over these roads.
    From { place: Place, shape: Arc<Shape> },
    /// The road, and which end grows.
    On { road: RoadId, from_start: bool },
}

struct Drag {
    /// The point, among the roads from before.
    id: PointId,
    before: RoadNetwork,
    shape: Arc<Shape>,
    held: Held,
}

enum Held {
    /// The point itself: where the mouse took it, and how far that was from its middle.
    Point { press: Vec2, off: Vec2, moved: bool },
    /// The handle of its height: how high it was, and where on the handle the mouse is.
    Height { y: f32, grab: f32 },
}

#[derive(Default)]
pub struct RoadTool {
    mode: Mode,
    /// What is selected. The road can be gone: ask `EditorState::selected_road`.
    pub road: Option<RoadId>,
    pub point: Option<PointId>,
    /// What the next road that is drawn is like.
    pub style: Style,
    chain: Option<Chain>,
    drag: Option<Drag>,
}

impl RoadTool {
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

    /// Selects a road, or none, and no point.
    pub fn select(&mut self, road: Option<RoadId>) {
        self.road = road;
        self.point = None;
    }

    /// Ends the road that is being drawn, or lets go of the selected point. Returns whether
    /// there was one.
    pub fn step_back(&mut self) -> bool {
        self.chain.take().is_some() || self.is_active() && self.point.take().is_some()
    }
}

/// Runs once per frame while the roads are selected in the scene: draws them over the view
/// and lets the mouse edit them. Returns the lines and the dots that the renderer draws.
pub fn update(sketch: &Sketch, state: &mut EditorState) -> Vec<RoadMark> {
    let Some(view) = state.view else {
        state.roads.drag = None;
        return Vec::new();
    };
    forget_missing(state);
    let mouse = sketch.mouse();
    let mut hover = None;
    let mut note = None;
    match state.roads.mode {
        Mode::Off => {}
        _ if state.roads.drag.is_some() => note = drag(sketch, state, &view),
        Mode::Edit => {
            if let Some(ray) = view.ray {
                hover = edit(sketch, state, &view, ray);
            }
        }
        Mode::Draw => {
            if view.ray.is_some() {
                let free = |_: PointId| true;
                hover = target(&view, &state.map, mouse, free, |_, _| true)
                    .or_else(|| under(&view, &state.map, mouse, None).map(Place::Ground));
                if let Some(place) = hover {
                    note = draw_road(sketch, state, place);
                }
            }
        }
    }
    let mut overlay = Overlay {
        sketch,
        view: &view,
        map: &state.map,
        tool: &state.roads,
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
fn forget_missing(state: &mut EditorState) {
    let network = state.map.roads.network();
    let tool = &mut state.roads;
    tool.road = tool.road.filter(|&id| network.road(id).is_some());
    tool.point = tool.point.filter(|id| network.points().contains_key(id));
    let stands = match &tool.chain {
        Some(Chain::From { shape, .. }) => Arc::ptr_eq(shape, state.map.roads.shape()),
        Some(Chain::On { road, .. }) => network.road(*road).is_some(),
        None => true,
    };
    if !stands {
        tool.chain = None;
    }
}

/// Where each point of the roads is in space.
fn spots(network: &RoadNetwork, shape: &Shape) -> BTreeMap<PointId, DeckPoint> {
    (network.roads().iter().zip(&shape.lines))
        .flat_map(|(road, line)| {
            road.points
                .iter()
                .zip(&line.knots)
                .map(|(&id, &knot)| (id, on_deck(&line.stations[knot])))
        })
        .collect()
}

/// Where a point of the picture is on the relief without roads and on the water, or at an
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

/// The point or the curve of a road that is under the mouse: a point that `free` allows, or
/// else the curve of a road between two points, by its place among the roads and that of the
/// first point, if `open` allows it.
fn target(
    view: &ViewState,
    map: &TerrainMap,
    mouse: Vec2,
    free: impl Fn(PointId) -> bool,
    open: impl Fn(usize, usize) -> bool,
) -> Option<Place> {
    let (network, shape) = (map.roads.network(), map.roads.shape());
    target_of(network, shape, view, mouse, free, open)
}

fn target_of(
    network: &RoadNetwork,
    shape: &Shape,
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
    for (index, line) in shape.lines.iter().enumerate() {
        let on_screen = |at: usize| {
            let station = &line.stations[at];
            let point = Vec3::new(station.at.x, station.y, station.at.y);
            view.project(point).map(|(screen, _)| Vec2::from(screen))
        };
        let mut from = on_screen(0);
        for at in 0..line.stations.len() - 1 {
            let to = on_screen(at + 1);
            if let (Some(a), Some(b)) = (from, to) {
                let (t, distance) = nearest(a, b, mouse);
                if distance < best.0 {
                    let span = span_of(line, at);
                    if open(index, span) {
                        best = (distance, Some((index, span, at, t)));
                    }
                }
            }
            from = to;
        }
    }
    let (index, span, at, t) = best.1?;
    let line = &shape.lines[index];
    let (a, b) = (&line.stations[at], &line.stations[at + 1]);
    Some(Place::Curve {
        road: line.id,
        span,
        s: a.s + (b.s - a.s) * t,
        position: a.at.lerp(b.at, t),
        y: a.y + (b.y - a.y) * t,
    })
}

/// The place in the road of the point before the station `at`.
fn span_of(line: &Line, at: usize) -> usize {
    line.knots.partition_point(|&knot| knot <= at) - 1
}

/// The place of an entry of the picture in the world.
fn place_in_space(map: &TerrainMap, place: Place) -> Option<Vec3> {
    let network = map.roads.network();
    match place {
        Place::Ground(at) => {
            let y = map.natural_at(at).max(map.water_level);
            Some(Vec3::new(at.x, y, at.y))
        }
        Place::Point(id) => (spots(network, map.roads.shape()).get(&id)).map(|at| at.middle),
        Place::Curve { position, y, .. } => Some(Vec3::new(position.x, y, position.y)),
    }
}

/// The base and the tip of the handle that raises and lowers the selected point.
fn handle(view: &ViewState, map: &TerrainMap, tool: &RoadTool) -> Option<[Vec3; 2]> {
    let id = tool.point.filter(|_| tool.mode == Mode::Edit)?;
    let base = spots(map.roads.network(), map.roads.shape())
        .get(&id)?
        .middle;
    let length = unit_at(view, base)?;
    Some([base, base + Vec3::Y * length])
}

/// The Edit tool while nothing is held. Returns what is under the mouse.
fn edit(
    sketch: &Sketch,
    state: &mut EditorState,
    view: &ViewState,
    ray: (Vec3, Vec3),
) -> Option<Place> {
    let mouse = sketch.mouse();
    let clicked = sketch.is_mouse_clicked(MouseButton::Left);
    let begin = |state: &mut EditorState, id, held| {
        state.roads.point = Some(id);
        state.roads.drag = Some(Drag {
            id,
            before: state.map.roads.network().clone(),
            shape: state.map.roads.shape().clone(),
            held,
        });
    };
    let handle = handle(view, &state.map, &state.roads);
    if let (Some([base, tip]), Some(id)) = (handle, state.roads.point) {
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
    let hover = target(view, &state.map, mouse, |_| true, |_, _| true);
    if !clicked {
        return hover;
    }
    match hover {
        Some(Place::Point(id)) => {
            let network = state.map.roads.network();
            let holds =
                |road: RoadId| (network.road(road)).is_some_and(|road| road.points.contains(&id));
            if !state.roads.road.is_some_and(holds) {
                let road = network
                    .roads()
                    .iter()
                    .find(|road| road.points.contains(&id));
                state.roads.road = road.map(|road| road.id);
            }
            hold(state, view, mouse, id, begin);
        }
        Some(place @ Place::Curve { road, .. }) => {
            if state.roads.road != Some(road) {
                state.roads.select(Some(road));
            } else if state.map.roads.network().has_room(1) {
                let id = state.edit_roads(|network| network.point_at(place));
                hold(state, view, mouse, id, begin);
            }
        }
        _ => state.roads.point = None,
    }
    hover
}

/// Takes the point `id` under the mouse.
fn hold(
    state: &mut EditorState,
    view: &ViewState,
    mouse: Vec2,
    id: PointId,
    begin: impl Fn(&mut EditorState, PointId, Held),
) {
    let spot = place_in_space(&state.map, Place::Point(id));
    let middle = spot.and_then(|at| view.project(at));
    let held = Held::Point {
        press: mouse,
        off: middle.map_or(Vec2::ZERO, |(at, _)| Vec2::from(at) - mouse),
        moved: false,
    };
    begin(state, id, held);
}

/// Follows the mouse with what is held, until the button is up. Returns the numbers to show.
fn drag(sketch: &Sketch, state: &mut EditorState, view: &ViewState) -> Option<String> {
    let mut drag = state.roads.drag.take()?;
    if !view.pressed {
        return None;
    }
    let id = drag.id;
    if sketch.is_key_pressed(VK_ESCAPE) {
        state.edit_roads(|network| *network = drag.before);
        state.roads.point = Some(id);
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
                let place = target_of(
                    &drag.before,
                    &drag.shape,
                    view,
                    mouse,
                    |other| other != id && !near.points.contains(&other),
                    |road, span| !near.spans.contains(&(road, span)),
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
                    network = state.map.roads.network().clone();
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
    state.edit_roads(|roads| *roads = network);
    state.roads.point = Some(now);
    state.roads.drag = Some(drag);
    note
}

/// What a point cannot be connected to, since the road would turn back on itself.
struct Neighbours {
    points: Vec<PointId>,
    /// Between two points, by road and first point.
    spans: Vec<(usize, usize)>,
}

fn neighbours(network: &RoadNetwork, id: PointId) -> Neighbours {
    let mut near = Neighbours {
        points: Vec::new(),
        spans: Vec::new(),
    };
    for (index, road) in network.roads().iter().enumerate() {
        for at in (0..road.points.len()).filter(|&at| road.points[at] == id) {
            // The curve changes up to two points away from the one that moves.
            near.spans
                .extend((at.saturating_sub(2)..=at + 1).map(|span| (index, span)));
            for next in [at.wrapping_sub(1), at + 1] {
                near.points.extend(road.points.get(next));
            }
        }
    }
    near
}

/// The Draw tool: a click adds a point at `place`. Returns the numbers to show.
fn draw_road(sketch: &Sketch, state: &mut EditorState, place: Place) -> Option<String> {
    let clicked = sketch.is_mouse_clicked(MouseButton::Left);
    let to = place_in_space(&state.map, place)?;
    let from = last_places(&state.map, &state.roads).last().copied();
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
    // A new road can add two points.
    if !clicked || !state.map.roads.network().has_room(2) {
        return None;
    }
    let chain = match state.roads.chain.take() {
        None => {
            let network = state.map.roads.network();
            // From a free end of the selected road, that road goes on.
            let end = state.roads.road.and_then(|id| {
                let road = network.road(id)?;
                let Place::Point(point) = place else {
                    return None;
                };
                let uses = (network.roads().iter().flat_map(|road| &road.points))
                    .filter(|&&other| other == point)
                    .count();
                let from_start = road.points.first() == Some(&point);
                let at_end = from_start || road.points.last() == Some(&point);
                (uses == 1 && at_end).then_some(Chain::On {
                    road: id,
                    from_start,
                })
            });
            end.unwrap_or_else(|| Chain::From {
                place,
                shape: state.map.roads.shape().clone(),
            })
        }
        Some(Chain::From { place: first, .. }) => {
            let style = state.roads.style;
            let road = state.edit_roads(|network| {
                network.add_road(&network.free_name(), style, &[first, place])
            });
            state.roads.select(Some(road));
            Chain::On {
                road,
                from_start: false,
            }
        }
        Some(Chain::On { road, from_start }) => {
            state.edit_roads(|network| network.extend(road, from_start, place));
            Chain::On { road, from_start }
        }
    };
    state.roads.chain = Some(chain);
    None
}

/// The last places of the road that is being drawn, up to three: they shape the curve to
/// the mouse.
fn last_places(map: &TerrainMap, tool: &RoadTool) -> Vec<Vec3> {
    match &tool.chain {
        None => Vec::new(),
        Some(Chain::From { place, .. }) => place_in_space(map, *place).into_iter().collect(),
        Some(Chain::On { road, from_start }) => {
            let roads = map.roads.network().roads();
            let Some(at) = roads.iter().position(|other| other.id == *road) else {
                return Vec::new();
            };
            let line = &map.roads.shape().lines[at];
            let mut knots = line.knots.clone();
            if *from_start {
                knots.reverse();
            }
            knots[knots.len().saturating_sub(3)..]
                .iter()
                .map(|&knot| {
                    let station = &line.stations[knot];
                    Vec3::new(station.at.x, station.y, station.at.y)
                })
                .collect()
        }
    }
}

/// What shows over the view.
struct Overlay<'a> {
    sketch: &'a Sketch<'a>,
    view: &'a ViewState,
    map: &'a TerrainMap,
    tool: &'a RoadTool,
    /// The lines and the dots, which the renderer draws: only the GPU can tell which of
    /// thousands of pieces are behind a hill, at every frame.
    marks: Vec<RoadMark>,
}

fn on_deck(station: &Station) -> DeckPoint {
    DeckPoint {
        middle: Vec3::new(station.at.x, station.y, station.at.y),
        across: station.side() * station.section.half,
    }
}

/// A place that is on no road.
fn off_road(middle: Vec3) -> DeckPoint {
    DeckPoint {
        middle,
        across: Vec2::ZERO,
    }
}

impl<'a> Overlay<'a> {
    /// A line through places of the world, whose colour can change on the way. On a road, it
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
        let (network, shape) = (self.map.roads.network(), self.map.roads.shape());
        for (index, line) in shape.lines.iter().enumerate() {
            let selected = self.tool.road == Some(line.id);
            let mut colors = vec![if selected { SELECTED } else { PLAIN }; line.stations.len()];
            for (_, _, range) in shape.faults.iter().filter(|fault| fault.1 == index) {
                colors[range.start..=range.end].fill(FAULT);
            }
            let points = || (line.stations.iter().map(on_deck)).zip(colors.iter().copied());
            self.line(points(), 0.0, if selected { 2.5 } else { 1.5 });
            if selected {
                self.line(points(), -1.0, 1.0);
                self.line(points(), 1.0, 1.0);
            }
        }
        if !self.tool.is_active() {
            return;
        }
        let own = self.tool.road.and_then(|id| network.road(id));
        for (id, at) in spots(network, shape) {
            let selected = self.tool.point == Some(id);
            let color = match () {
                _ if selected => SELECTED,
                _ if hover == Some(Place::Point(id)) => HOVERED,
                _ => PLAIN,
            };
            let on_road = own.is_some_and(|road| road.points.contains(&id));
            let radius = if selected {
                6.0
            } else if on_road {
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
            Some(place) => place_in_space(self.map, place),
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

    /// Where the road that is being drawn would go with a click on `place`.
    fn next_stretch(&mut self, place: Option<Place>) {
        let mut places = last_places(self.map, self.tool);
        let Some(&from) = places.last() else {
            return;
        };
        self.dot(off_road(from), 5.0, SELECTED);
        let Some(to) = place.and_then(|place| place_in_space(self.map, place)) else {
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
