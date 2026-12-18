//! The handles of the Move, Rotate and Scale tools, drawn by the interface over
//! the view at the origin of the selected entity, always about 110 pixels across
//! whatever the distance. Points are placed as the view draws them, lowered by the
//! curve of the Earth (`ViewState::project`). The geometry here is shared by the
//! drawing and by the test of what the mouse is over; the drag itself is in
//! `transform_tool.rs`.

use super::transform_tool::Tool;
use crate::editor::ViewState;
use dear_imgui_rs::{DrawListMut, Ui};
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

/// How big the handles are on screen, in interface units.
const SIZE: f32 = 110.0;
/// How near the mouse has to be to a handle to be over it.
const PICK: f32 = 8.0;
const RING_SEGMENTS: usize = 72;
/// The square of a plane handle, as fractions of the axis length.
const PLANE: (f32, f32) = (0.3, 0.62);
/// Half the side of the cubes of the Scale tool, in interface units.
const CUBE: f32 = 5.5;
const CENTER: f32 = 7.0;
const DARK: [f32; 4] = [0.0, 0.0, 0.0, 0.65];
const AXIS_COLORS: [[f32; 3]; 3] = [[0.93, 0.27, 0.27], [0.35, 0.78, 0.35], [0.30, 0.52, 0.95]];
const HOT: [f32; 3] = [1.0, 0.86, 0.2];
pub const AXIS_NAMES: [&str; 3] = ["X", "Y", "Z"];

/// A part of the gizmo that the mouse can take.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Handle {
    /// The arrow of an axis (Move), or its cube (Scale).
    Axis(usize),
    /// The square between the two axes other than this one (Move).
    Plane(usize),
    /// The ring around an axis (Rotate).
    Ring(usize),
    /// The cube in the middle (Scale).
    Uniform,
}

pub struct Gizmo<'a> {
    view: &'a ViewState,
    tool: Tool,
    origin: Vec3,
    axes: [Vec3; 3],
    /// The length of an axis, in metres.
    unit: f32,
}

/// The length in metres that `SIZE` interface units cover at `point`.
pub fn unit_at(view: &ViewState, point: Vec3) -> Option<f32> {
    let (_, depth) = view.project(point)?;
    // The second row of the matrix is the camera's up axis scaled by the focal
    // length of the projection.
    let focal = view.view_projection.row(1).truncate().length();
    (focal > 1e-6).then(|| 2.0 * SIZE / view.size[1] * depth / focal)
}

impl<'a> Gizmo<'a> {
    /// `None` if the origin is behind the camera.
    pub fn new(
        view: &'a ViewState,
        tool: Tool,
        origin: Vec3,
        axes: [Vec3; 3],
        unit: f32,
    ) -> Option<Self> {
        view.project(origin)?;
        Some(Self {
            view,
            tool,
            origin,
            axes,
            unit,
        })
    }

    pub fn axes(&self) -> [Vec3; 3] {
        self.axes
    }

    pub fn unit(&self) -> f32 {
        self.unit
    }

    fn at(&self, along: Vec3) -> Vec3 {
        self.origin + along * self.unit
    }

    fn screen(&self, point: Vec3) -> Option<Vec2> {
        self.view
            .project(point)
            .map(|(screen, _)| Vec2::from(screen))
    }

    /// The other two axes, in the order that makes a right-handed turn about this
    /// one.
    pub fn around(axis: usize) -> (usize, usize) {
        ((axis + 1) % 3, (axis + 2) % 3)
    }

    /// The point of the ring about `axis` at `angle`.
    fn ring_point(&self, axis: usize, angle: f32) -> Vec3 {
        let (i, j) = Self::around(axis);
        self.at(self.axes[i] * angle.cos() + self.axes[j] * angle.sin())
    }

    /// Whether a point of a ring is on the near side of the sphere that it bounds.
    fn faces_camera(&self, point: Vec3) -> bool {
        (point - self.origin).dot(self.view.eye - self.origin) >= 0.0
    }

    /// The handle that the mouse is over, if it is over one: the nearest.
    pub fn hit(&self, mouse: Vec2) -> Option<Handle> {
        let origin = self.screen(self.origin)?;
        let mut best: Option<(f32, Handle)> = None;
        let mut offer = |distance: f32, handle: Handle| {
            if distance < PICK && best.is_none_or(|(nearest, _)| distance < nearest) {
                best = Some((distance, handle));
            }
        };
        match self.tool {
            Tool::Move | Tool::Scale => {
                if self.tool == Tool::Scale && (mouse - origin).abs().max_element() < CENTER {
                    return Some(Handle::Uniform);
                }
                for i in 0..3 {
                    if let Some(tip) = self.screen(self.at(self.axes[i])) {
                        offer(segment_distance(mouse, origin, tip), Handle::Axis(i));
                    }
                }
                if self.tool == Tool::Move {
                    for k in 0..3 {
                        let quad = self.plane_quad(k);
                        if quad.iter().all(Option::is_some) {
                            let quad = quad.map(Option::unwrap_or_default);
                            // Inside the square, a little worse than an axis that is
                            // right under the mouse.
                            if inside(mouse, &quad) {
                                offer(PICK - 0.5, Handle::Plane(k));
                            }
                        }
                    }
                }
            }
            Tool::Select => {}
            Tool::Rotate => {
                for k in 0..3 {
                    let points = self.ring(k);
                    for pair in points.windows(2) {
                        if let [Some((a, near_a)), Some((b, near_b))] = pair {
                            if *near_a && *near_b {
                                offer(segment_distance(mouse, *a, *b), Handle::Ring(k));
                            }
                        }
                    }
                }
            }
        }
        best.map(|(_, handle)| handle)
    }

    /// The corners of the square of the plane handle whose normal is axis `k`.
    fn plane_quad(&self, k: usize) -> [Option<Vec2>; 4] {
        let (i, j) = Self::around(k);
        let (near, far) = PLANE;
        [(near, near), (far, near), (far, far), (near, far)]
            .map(|(a, b)| self.screen(self.at(self.axes[i] * a + self.axes[j] * b)))
    }

    /// The points of the ring about axis `k` on screen, each with whether it is on
    /// the near side.
    fn ring(&self, k: usize) -> Vec<Option<(Vec2, bool)>> {
        (0..=RING_SEGMENTS)
            .map(|step| {
                let point = self.ring_point(k, TAU * step as f32 / RING_SEGMENTS as f32);
                Some((self.screen(point)?, self.faces_camera(point)))
            })
            .collect()
    }

    fn color(handle: Handle, hovered: Option<Handle>) -> [f32; 3] {
        if hovered == Some(handle) {
            return HOT;
        }
        match handle {
            Handle::Axis(i) | Handle::Plane(i) | Handle::Ring(i) => AXIS_COLORS[i],
            Handle::Uniform => [0.92, 0.92, 0.92],
        }
    }

    /// Draws the handles, the one under the mouse in yellow, and `readout` beside
    /// the mouse.
    pub fn draw(&self, ui: &Ui, hovered: Option<Handle>, readout: Option<&str>) {
        let list = ui.get_foreground_draw_list();
        let [left, top] = self.view.position;
        let [width, height] = self.view.size;
        list.with_clip_rect([left, top], [left + width, top + height], || {
            let Some(origin) = self.screen(self.origin) else {
                return;
            };
            match self.tool {
                Tool::Select => {}
                Tool::Move => self.draw_move(&list, origin, hovered),
                Tool::Rotate => self.draw_rotate(&list, hovered),
                Tool::Scale => self.draw_scale(&list, origin, hovered),
            }
        });
        if let Some(text) = readout {
            self.readout(ui, &list, text);
        }
    }

    fn draw_move(&self, list: &DrawListMut<'_>, origin: Vec2, hovered: Option<Handle>) {
        for k in 0..3 {
            let quad = self.plane_quad(k);
            if quad.iter().all(Option::is_some) {
                let [a, b, c, d] = quad.map(|corner| corner.unwrap_or_default().to_array());
                let handle = Handle::Plane(k);
                let [r, g, bl] = Self::color(handle, hovered);
                let alpha = if hovered == Some(handle) { 0.55 } else { 0.28 };
                list.add_quad_filled(a, b, c, d, [r, g, bl, alpha]);
                list.add_polyline(vec![a, b, c, d], [r, g, bl, 0.9])
                    .flags(dear_imgui_rs::DrawFlags::CLOSED)
                    .build();
            }
        }
        for i in 0..3 {
            let color = Self::color(Handle::Axis(i), hovered);
            let (Some(base), Some(tip)) = (
                self.screen(self.at(self.axes[i] * 0.78)),
                self.screen(self.at(self.axes[i])),
            ) else {
                continue;
            };
            outlined(list, origin, base, color, 2.5);
            arrow_head(list, base, tip, color);
        }
    }

    fn draw_rotate(&self, list: &DrawListMut<'_>, hovered: Option<Handle>) {
        for k in 0..3 {
            let color = Self::color(Handle::Ring(k), hovered);
            let width = if hovered == Some(Handle::Ring(k)) {
                3.5
            } else {
                2.5
            };
            let points = self.ring(k);
            for pair in points.windows(2) {
                if let [Some((a, near_a)), Some((b, near_b))] = pair {
                    if *near_a && *near_b {
                        outlined(list, *a, *b, color, width);
                    } else {
                        list.add_line(a.to_array(), b.to_array(), alpha(color, 0.25))
                            .thickness(1.2)
                            .build();
                    }
                }
            }
        }
    }

    fn draw_scale(&self, list: &DrawListMut<'_>, origin: Vec2, hovered: Option<Handle>) {
        for i in 0..3 {
            let color = Self::color(Handle::Axis(i), hovered);
            let Some(tip) = self.screen(self.at(self.axes[i])) else {
                continue;
            };
            outlined(list, origin, tip, color, 2.5);
            cube(list, tip, CUBE, color);
        }
        cube(list, origin, CENTER, Self::color(Handle::Uniform, hovered));
    }

    /// The numbers of the drag, in a box beside the mouse.
    fn readout(&self, ui: &Ui, list: &DrawListMut<'_>, text: &str) {
        let mouse = Vec2::from(ui.mouse_pos());
        let size = Vec2::from(ui.calc_text_size(text)) + Vec2::splat(16.0);
        let [left, top] = self.view.position;
        let [width, height] = self.view.size;
        let mut at = mouse + Vec2::new(24.0, 24.0);
        if at.x + size.x > left + width {
            at.x = mouse.x - 24.0 - size.x;
        }
        if at.y + size.y > top + height {
            at.y = mouse.y - 24.0 - size.y;
        }
        list.add_rect(
            at.to_array(),
            (at + size).to_array(),
            [0.06, 0.06, 0.07, 0.85],
        )
        .filled(true)
        .rounding(4.0)
        .build();
        list.add_text(
            (at + Vec2::splat(8.0)).to_array(),
            [0.95, 0.95, 0.95, 1.0],
            text,
        );
    }
}

fn alpha([r, g, b]: [f32; 3], a: f32) -> [f32; 4] {
    [r, g, b, a]
}

/// A dark line under a bright one, so that it shows on snow as well as on grass.
fn outlined(list: &DrawListMut<'_>, a: Vec2, b: Vec2, color: [f32; 3], width: f32) {
    list.add_line(a.to_array(), b.to_array(), DARK)
        .thickness(width + 2.0)
        .build();
    list.add_line(a.to_array(), b.to_array(), alpha(color, 1.0))
        .thickness(width)
        .build();
}

/// A triangle at `tip`, pointing away from `base`.
fn arrow_head(list: &DrawListMut<'_>, base: Vec2, tip: Vec2, color: [f32; 3]) {
    let along = (tip - base).normalize_or_zero();
    let side = Vec2::new(-along.y, along.x) * 5.5;
    let (a, b) = ((base + side).to_array(), (base - side).to_array());
    list.add_triangle(a, b, tip.to_array(), DARK)
        .filled(true)
        .thickness(2.0)
        .build();
    list.add_triangle(a, b, tip.to_array(), alpha(color, 1.0))
        .filled(true)
        .build();
}

fn cube(list: &DrawListMut<'_>, center: Vec2, half: f32, color: [f32; 3]) {
    let (min, max) = (
        (center - Vec2::splat(half)).to_array(),
        (center + Vec2::splat(half)).to_array(),
    );
    list.add_rect(min, max, DARK)
        .filled(true)
        .thickness(2.0)
        .build();
    list.add_rect(min, max, alpha(color, 1.0))
        .filled(true)
        .build();
}

/// How far `p` is from the segment `a` to `b`.
fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let along = b - a;
    let length = along.length_squared();
    let t = if length > 1e-6 {
        ((p - a).dot(along) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + along * t)
}

/// Whether `p` is inside the convex quadrilateral with these corners in order.
fn inside(p: Vec2, corners: &[Vec2; 4]) -> bool {
    let sides: Vec<f32> = (0..4)
        .map(|i| {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            (b - a).perp_dot(p - a)
        })
        .collect();
    sides.iter().all(|&side| side >= 0.0) || sides.iter().all(|&side| side <= 0.0)
}
