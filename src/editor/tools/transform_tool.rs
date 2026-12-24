//! The Select, Move, Rotate and Scale tools of the entities: the choice of tool,
//! the keys, and the drag of a handle of the gizmo (`transform_gizmo.rs` draws the
//! handles).
//!
//! A drag works on the numbers of the frame it began on, not on the last frame's,
//! so that the entity does not drift, and a snap is a multiple of a step from where
//! it began. The mouse ray and the axes are worked in the space that the view
//! draws, lowered by the curve of the Earth, and the result is raised again. The
//! gizmo has the entity's world rotation or the world axes, and the numbers go back
//! to the entity's own space, through its parent, so that a child of a turned or
//! scaled entity follows the handles.

use super::transform_gizmo::{unit_at, Gizmo, Handle, AXIS_NAMES};
use crate::ecs::{id::EntityId, transform::Transform, world::World};
use crate::editor::{EditorState, ViewState};
use crate::interface::{MouseButton, Sketch, VIRTUAL_KEY, VK_E, VK_ESCAPE, VK_Q, VK_R, VK_W};
use glam::{Mat4, Quat, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// The step of Ctrl or the Snap button.
const SNAP_MOVE_M: f32 = 1.0;
const SNAP_ROTATE_DEG: f32 = 15.0;
const SNAP_SCALE: f32 = 0.1;
/// The smallest factor that a drag of a scale handle applies.
const MIN_FACTOR: f32 = 0.01;
/// How far a drag on screen doubles the scale, in interface units.
const UNIFORM_SPAN: f32 = 220.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    /// Takes the entity under the mouse and has no handles.
    Select,
    Move,
    Rotate,
    Scale,
}

impl Tool {
    pub const ALL: [Self; 4] = [Self::Select, Self::Move, Self::Rotate, Self::Scale];

    pub fn name(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Move => "Move",
            Self::Rotate => "Rotate",
            Self::Scale => "Scale",
        }
    }

    /// The letter of its key.
    pub fn letter(self) -> char {
        char::from(self.key().0 as u8)
    }

    fn key(self) -> VIRTUAL_KEY {
        match self {
            Self::Select => VK_Q,
            Self::Move => VK_W,
            Self::Rotate => VK_E,
            Self::Scale => VK_R,
        }
    }
}

/// What the tools keep, Select included. The tool in use is not saved with the settings; the space
/// of the handles and the snap are.
#[derive(Default)]
pub struct TransformTool {
    pub tool: Option<Tool>,
    /// The handles follow the turn of the entity instead of the axes of the world.
    pub local: bool,
    /// Moves, turns and scales go by steps.
    pub snap: bool,
    drag: Option<Drag>,
}

/// Where a drag took hold, in the terms of its handle.
enum Grab {
    /// The parameter along an axis.
    Along(f32),
    /// A point of a plane.
    Across(Vec3),
    /// The angle in a ring and the turn so far.
    Around { last: f32, total: f32 },
    /// The mouse, in the interface.
    Screen(Vec2),
}

/// A handle that is held.
struct Drag {
    id: EntityId,
    handle: Handle,
    tool: Tool,
    /// The entity's transform when the drag began.
    start: Transform,
    /// From the space of the entity's parent to the world, inverted.
    parent_inverse: Mat4,
    /// The turn of the parent, inverted.
    parent_turn_inverse: Quat,
    /// The entity's turn in the world.
    rotation: Quat,
    /// The entity's place in the world.
    origin: Vec3,
    axes: [Vec3; 3],
    /// What a handle's length was, in metres, when the drag began.
    unit: f32,
    grab: Grab,
}

impl EditorState {
    /// Picks the tool of the entities, or none, and puts the brushes down.
    pub fn use_transform_tool(&mut self, tool: Option<Tool>) {
        self.deselect_brushes();
        self.transform.tool = tool;
    }
}

/// The directions of the three handles: the entity's own axes or the world's.
fn axes_of(tool: Tool, local: bool, rotation: Quat) -> [Vec3; 3] {
    // Scales belong to the entity's own axes.
    if local || tool == Tool::Scale {
        [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| rotation * axis)
    } else {
        [Vec3::X, Vec3::Y, Vec3::Z]
    }
}

/// Runs once per frame while the Scene workspace shows the view, before the
/// brushes. `moving` says that a button moves the camera. Returns whether a handle has
/// the mouse, so that a click is not also a click on a marker.
pub fn update(
    sketch: &Sketch,
    state: &mut EditorState,
    selected: Option<EntityId>,
    moving: bool,
) -> bool {
    keys(sketch, state, moving);
    let (Some(view), Some(tool), Some(id)) = (state.view, state.transform.tool, selected) else {
        state.transform.drag = None;
        return false;
    };
    // Selecting has no handles: the click is the markers'.
    if tool == Tool::Select {
        state.transform.drag = None;
        return false;
    }
    let world = &state.entities;
    let (Some(matrix), Some(rotation)) = (world.world_matrix(id), world.world_rotation(id)) else {
        state.transform.drag = None;
        return false;
    };
    let origin = matrix.w_axis.truncate();
    let axes = axes_of(tool, state.transform.local, rotation);
    let gizmo = unit_at(&view, origin).and_then(|unit| Gizmo::new(&view, tool, origin, axes, unit));
    let mouse = sketch.mouse();
    let ctrl = sketch.input.ctrl();
    let snap = state.transform.snap || ctrl;

    let mut readout = None;
    if let Some(drag) = state.transform.drag.as_mut() {
        if !sketch.is_mouse_down(MouseButton::Left) || drag.id != id || drag.tool != tool {
            state.transform.drag = None;
        } else if sketch.is_key_pressed(VK_ESCAPE) {
            // Puts the entity back where it was: the edit then changes nothing.
            let (id, start) = (drag.id, drag.start);
            state.transform.drag = None;
            state.edit_entities().set_transform(id, start);
        } else if let Some((transform, text)) = drag.solve(&view, mouse, snap) {
            readout = Some(text);
            if state.entities.transform(id) != Some(transform.sanitized()) {
                state.edit_entities().set_transform(id, transform);
            }
        }
    }
    let held = state.transform.drag.as_ref().map(|drag| drag.handle);
    let hovered = match (&gizmo, held, view.ray) {
        (_, Some(handle), _) => Some(handle),
        (Some(gizmo), None, Some(_)) => gizmo.hit(mouse),
        _ => None,
    };
    if let (Some(gizmo), Some(handle), None) = (&gizmo, hovered, held) {
        if sketch.is_mouse_clicked(MouseButton::Left) {
            let drag = Drag::begin(&state.entities, &view, tool, id, handle, mouse, gizmo);
            state.transform.drag = drag;
        }
    }
    if let Some(gizmo) = &gizmo {
        gizmo.draw(sketch, hovered, readout.as_deref());
    }
    hovered.is_some()
}

fn keys(sketch: &Sketch, state: &mut EditorState, moving: bool) {
    let input = sketch.input;
    // W, E and Q move the camera while flying, and typing is typing.
    if moving || sketch.busy || input.ctrl() || input.alt() || state.transform.drag.is_some() {
        return;
    }
    for tool in Tool::ALL {
        if sketch.is_key_pressed(tool.key()) {
            state.use_transform_tool(Some(tool));
        }
    }
}

/// The parameter along the line `from + along * t` of the point nearest to the ray.
pub(super) fn nearest_on_line(from: Vec3, along: Vec3, ray: (Vec3, Vec3)) -> Option<f32> {
    let (eye, direction) = ray;
    let toward = along.dot(direction);
    let separation = from - eye;
    let (a, b) = (along.dot(separation), direction.dot(separation));
    let denominator = 1.0 - toward * toward;
    // A line that points at the camera cannot be told apart along itself.
    (denominator > 1e-4).then(|| (toward * b - a) / denominator)
}

/// Where the ray meets the plane through `point` with this normal, in front of the
/// eye.
fn meet_plane(point: Vec3, normal: Vec3, ray: (Vec3, Vec3)) -> Option<Vec3> {
    let (eye, direction) = ray;
    let slope = normal.dot(direction);
    if slope.abs() < 1e-4 {
        return None;
    }
    let along = normal.dot(point - eye) / slope;
    (along > 0.0).then(|| eye + direction * along)
}

fn step(value: f32, step: f32) -> f32 {
    (value / step).round() * step
}

/// The angle of a point of a ring, about the axis `k`, from the first of the
/// other two axes toward the second.
fn ring_angle(offset: Vec3, axes: [Vec3; 3], k: usize) -> f32 {
    let (i, j) = Gizmo::around(k);
    offset.dot(axes[j]).atan2(offset.dot(axes[i]))
}

/// An angle brought into -PI to PI.
fn wrapped(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

impl Drag {
    fn begin(
        world: &World,
        view: &ViewState,
        tool: Tool,
        id: EntityId,
        handle: Handle,
        mouse: Vec2,
        gizmo: &Gizmo,
    ) -> Option<Self> {
        let start = world.transform(id)?;
        let parent = world.parent_matrix(id)?;
        let rotation = world.world_rotation(id)?;
        let origin = world.world_matrix(id)?.w_axis.truncate();
        let axes = gizmo.axes();
        let mut drag = Self {
            id,
            handle,
            tool,
            start,
            parent_inverse: parent.inverse(),
            parent_turn_inverse: start.rotation * rotation.inverse(),
            rotation,
            origin,
            axes,
            unit: gizmo.unit(),
            grab: Grab::Screen(mouse),
        };
        let ray = view.ray_through(mouse);
        let from = view.lowered(origin);
        drag.grab = match handle {
            Handle::Axis(i) => Grab::Along(nearest_on_line(from, axes[i], ray)?),
            Handle::Plane(k) => Grab::Across(meet_plane(from, axes[k], ray)?),
            Handle::Ring(k) => Grab::Around {
                last: ring_angle(meet_plane(from, axes[k], ray)? - from, axes, k),
                total: 0.0,
            },
            Handle::Uniform => Grab::Screen(mouse),
        };
        Some(drag)
    }

    /// The transform the mouse asks for, and the numbers to show beside it.
    fn solve(&mut self, view: &ViewState, mouse: Vec2, snap: bool) -> Option<(Transform, String)> {
        let ray = view.ray_through(mouse);
        let from = view.lowered(self.origin);
        let mut transform = self.start;
        let text = match (self.tool, self.handle, &mut self.grab) {
            (Tool::Move, Handle::Axis(i), Grab::Along(grab)) => {
                let mut distance = nearest_on_line(from, self.axes[i], ray)? - *grab;
                if snap {
                    distance = step(distance, SNAP_MOVE_M);
                }
                let world = view.raised(from + self.axes[i] * distance);
                transform.position = self.parent_inverse.transform_point3(world);
                format!("{} {:+.2} m", AXIS_NAMES[i], distance)
            }
            (Tool::Move, Handle::Plane(k), Grab::Across(grab)) => {
                let (i, j) = Gizmo::around(k);
                let mut offset = meet_plane(from, self.axes[k], ray)? - *grab;
                if snap {
                    offset = self.axes[i] * step(offset.dot(self.axes[i]), SNAP_MOVE_M)
                        + self.axes[j] * step(offset.dot(self.axes[j]), SNAP_MOVE_M);
                }
                let world = view.raised(from + offset);
                transform.position = self.parent_inverse.transform_point3(world);
                format!(
                    "{}{} {:+.2}, {:+.2} m",
                    AXIS_NAMES[i],
                    AXIS_NAMES[j],
                    offset.dot(self.axes[i]),
                    offset.dot(self.axes[j])
                )
            }
            (Tool::Rotate, Handle::Ring(k), Grab::Around { last, total }) => {
                let angle = ring_angle(meet_plane(from, self.axes[k], ray)? - from, self.axes, k);
                *total += wrapped(angle - *last);
                *last = angle;
                let mut turn = *total;
                if snap {
                    turn = step(turn.to_degrees(), SNAP_ROTATE_DEG).to_radians();
                }
                let world = Quat::from_axis_angle(self.axes[k], turn) * self.rotation;
                transform.rotation = (self.parent_turn_inverse * world).normalize();
                format!("{} {:+.1}°", AXIS_NAMES[k], turn.to_degrees())
            }
            (Tool::Scale, Handle::Axis(i), Grab::Along(grab)) => {
                let moved = nearest_on_line(from, self.axes[i], ray)? - *grab;
                let mut factor = (1.0 + moved / self.unit).max(MIN_FACTOR);
                if snap {
                    factor = step(factor, SNAP_SCALE).max(SNAP_SCALE);
                }
                transform.scale[i] = self.start.scale[i] * factor;
                format!("{} ×{:.2}", AXIS_NAMES[i], factor)
            }
            (Tool::Scale, Handle::Uniform, Grab::Screen(grab)) => {
                let moved = mouse - *grab;
                let mut factor = (1.0 + (moved.x - moved.y) / UNIFORM_SPAN).max(MIN_FACTOR);
                if snap {
                    factor = step(factor, SNAP_SCALE).max(SNAP_SCALE);
                }
                transform.scale = self.start.scale * factor;
                format!("×{factor:.2}")
            }
            _ => return None,
        };
        Some((transform, text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> ViewState {
        let eye = Vec3::new(0.0, 5.0, 10.0);
        let projection = Mat4::perspective_infinite_reverse_rh(1.0, 1.5, 0.1)
            * Mat4::look_at_rh(eye, Vec3::new(8.0, 0.0, -20.0), Vec3::Y);
        ViewState {
            view_projection: projection,
            eye,
            curve: 0.0,
            position: [0.0, 0.0],
            size: [900.0, 600.0],
            ray: None,
            pressed: false,
        }
    }

    /// An entity under a parent that is turned and scaled, the way a drag meets it.
    fn scene() -> (World, EntityId) {
        let mut world = World::default();
        let turn = Quat::from_rotation_y(0.5);
        let parent = world
            .spawn(
                "Parent",
                Transform {
                    position: Vec3::new(8.0, 0.0, -20.0),
                    rotation: turn,
                    scale: Vec3::splat(2.0),
                },
                None,
            )
            .unwrap();
        let child = Transform {
            position: Vec3::new(1.0, 2.0, 0.5),
            rotation: Quat::from_euler(glam::EulerRot::YXZ, 0.3, -0.2, 0.1),
            scale: Vec3::new(1.0, 2.0, 3.0),
        };
        let id = world.spawn("Child", child, Some(parent)).unwrap();
        (world, id)
    }

    /// Drags a handle of `tool` from the point `from` to the point `to`, both given
    /// in the frame of the gizmo (in metres along its axes), and returns the
    /// entity's world matrix afterwards.
    fn dragged(tool: Tool, local: bool, handle: Handle, from: Vec3, to: Vec3) -> (Mat4, Mat4) {
        let view = view();
        let (mut world, id) = scene();
        let before = world.world_matrix(id).unwrap();
        let origin = before.w_axis.truncate();
        let rotation = world.world_rotation(id).unwrap();
        let axes = axes_of(tool, local, rotation);
        let unit = unit_at(&view, origin).unwrap();
        let gizmo = Gizmo::new(&view, tool, origin, axes, unit).unwrap();
        let at = |p: Vec3| {
            let point = origin + (axes[0] * p.x + axes[1] * p.y + axes[2] * p.z) * unit;
            Vec2::from(view.project(point).unwrap().0)
        };
        let mut drag = Drag::begin(&world, &view, tool, id, handle, at(from), &gizmo).unwrap();
        let (transform, _) = drag.solve(&view, at(to), false).unwrap();
        world.set_transform(id, transform);
        (before, world.world_matrix(id).unwrap())
    }

    fn near(a: Vec3, b: Vec3) {
        assert!((a - b).length() < 1e-2, "{a} is not {b}");
    }

    #[test]
    fn a_move_goes_along_the_axis_it_took_in_the_world() {
        for local in [false, true] {
            let (before, after) = dragged(
                Tool::Move,
                local,
                Handle::Axis(0),
                Vec3::new(0.5, 0.0, 0.0),
                Vec3::new(1.5, 0.0, 0.0),
            );
            let moved = after.w_axis.truncate() - before.w_axis.truncate();
            let view = view();
            let unit = unit_at(&view, before.w_axis.truncate()).unwrap();
            let x = if local {
                Quat::from_rotation_y(0.5)
                    * Quat::from_euler(glam::EulerRot::YXZ, 0.3, -0.2, 0.1)
                    * Vec3::X
            } else {
                Vec3::X
            };
            near(moved, x * unit);
            // Only the place changed.
            near(after.x_axis.truncate(), before.x_axis.truncate());
        }
    }

    #[test]
    fn a_plane_move_stays_in_the_plane() {
        let (before, after) = dragged(
            Tool::Move,
            false,
            Handle::Plane(1),
            Vec3::new(0.4, 0.0, 0.4),
            Vec3::new(1.4, 0.0, -0.6),
        );
        let moved = after.w_axis.truncate() - before.w_axis.truncate();
        assert!(moved.y.abs() < 1e-2);
        assert!(moved.length() > 1.0);
    }

    #[test]
    fn a_turn_is_the_angle_of_the_mouse_in_the_ring() {
        // Z toward X is a right-handed turn about Y.
        let angle = |a: f32| Vec3::new(a.sin(), 0.0, a.cos());
        for local in [false, true] {
            let (before, after) = dragged(
                Tool::Rotate,
                local,
                Handle::Ring(1),
                angle(0.2),
                angle(0.2 + 0.7),
            );
            let rotation = |m: Mat4| m.to_scale_rotation_translation().1;
            let axis = if local {
                rotation(before) * Vec3::Y
            } else {
                Vec3::Y
            };
            let expected = Quat::from_axis_angle(axis, 0.7) * rotation(before);
            assert!(expected.dot(rotation(after)).abs() > 0.99999);
            near(after.w_axis.truncate(), before.w_axis.truncate());
        }
    }

    #[test]
    fn a_scale_changes_the_axis_of_the_entity_only() {
        let (before, after) = dragged(
            Tool::Scale,
            false,
            Handle::Axis(1),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 1.5, 0.0),
        );
        let ratio = |axis: fn(&Mat4) -> glam::Vec4| {
            axis(&after).truncate().length() / axis(&before).truncate().length()
        };
        assert!((ratio(|m| m.y_axis) - 1.5).abs() < 1e-2);
        assert!((ratio(|m| m.x_axis) - 1.0).abs() < 1e-3);
        assert!((ratio(|m| m.z_axis) - 1.0).abs() < 1e-3);
    }
}
