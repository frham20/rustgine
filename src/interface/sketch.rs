//! Lines, shapes, text and pictures over the views, as triangles for the renderer.
//! Every place is in interface units; the triangles are in physical pixels.

use super::{
    glyphs::{Glyphs, ATLAS_SIDE, LINE_HEIGHT},
    Input, MouseButton,
};
use glam::Vec2;
use std::{
    cell::{Cell, RefCell},
    f32::consts::{FRAC_PI_2, TAU},
    ops::Range,
};
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;

/// What a triangle of the picture is filled with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Texture {
    /// A flat colour, or letters.
    Glyphs,
    Icons,
    /// The image of the scene, already in the encoding of the swap chain.
    View,
    /// The image of the test patch of the biome editor, encoded alike.
    Patch,
    /// The picture of the preview of a model, a material or a texture.
    Preview,
    /// The picture of the preview of the tree editor.
    TreePreview,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Vertex {
    pub position: [f32; 2],
    pub uv: [f32; 2],
    pub color: [u8; 4],
}

pub struct DrawCommand {
    pub texture: Texture,
    /// Left, top, right, bottom, in pixels.
    pub clip: [f32; 4],
    pub indices: Range<u32>,
}

/// The triangles of one frame.
#[derive(Default)]
pub struct Picture {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub commands: Vec<DrawCommand>,
}

impl Picture {
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.commands.clear();
    }

    fn command(&mut self, texture: Texture, clip: [f32; 4], count: usize) {
        let end = (self.indices.len() + count) as u32;
        match self.commands.last_mut() {
            Some(last) if last.texture == texture && last.clip == clip => last.indices.end = end,
            _ => self.commands.push(DrawCommand {
                texture,
                clip,
                indices: self.indices.len() as u32..end,
            }),
        }
    }
}

const NO_CLIP: [f32; 4] = [0.0, 0.0, f32::MAX, f32::MAX];
/// The most that a circle has.
const CIRCLE_POINTS: usize = 64;
/// The pieces of a rounded corner, and the points of the four.
const CORNER_STEPS: usize = 4;
const RECT_POINTS: usize = 4 * (CORNER_STEPS + 1);

/// The frame that is being drawn, with the input that it answers to.
pub struct Sketch<'a> {
    pub input: &'a Input,
    /// Physical pixels per interface unit.
    pub scale: f32,
    /// Since the last frame.
    pub seconds: f32,
    /// The keys go to a text field, a menu or a dialog of the interface.
    pub typing: bool,
    /// A control of the interface is held, or its text is being typed.
    pub busy: bool,
    picture: &'a RefCell<Picture>,
    glyphs: &'a RefCell<Glyphs>,
    clip: Cell<[f32; 4]>,
}

fn bytes(color: [f32; 4]) -> [u8; 4] {
    color.map(|channel| (channel.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
}

fn clear([r, g, b, _]: [u8; 4]) -> [u8; 4] {
    [r, g, b, 0]
}

impl<'a> Sketch<'a> {
    pub fn new(
        input: &'a Input,
        scale: f32,
        seconds: f32,
        picture: &'a RefCell<Picture>,
        glyphs: &'a RefCell<Glyphs>,
    ) -> Self {
        picture.borrow_mut().clear();
        glyphs.borrow_mut().begin(scale);
        Self {
            input,
            scale,
            seconds,
            typing: false,
            busy: false,
            picture,
            glyphs,
            clip: Cell::new(NO_CLIP),
        }
    }

    /// Where the mouse is, far away while it is not over a view.
    pub fn mouse(&self) -> Vec2 {
        self.input
            .mouse()
            .map_or(Vec2::splat(-f32::MAX), |mouse| mouse / self.scale)
    }

    /// Whether the key went down, and not for something that is being typed.
    pub fn is_key_pressed(&self, key: VIRTUAL_KEY) -> bool {
        !self.typing && self.input.is_key_pressed(key)
    }

    pub fn is_mouse_down(&self, button: MouseButton) -> bool {
        self.input.is_mouse_down(button)
    }

    pub fn is_mouse_clicked(&self, button: MouseButton) -> bool {
        self.input.is_mouse_clicked(button)
    }

    /// What `items` draws only shows from `min` to `max`.
    pub fn clipped(&self, min: [f32; 2], max: [f32; 2], items: impl FnOnce()) {
        let clip = [min[0], min[1], max[0], max[1]].map(|edge| (edge * self.scale).round());
        let before = self.clip.replace(clip);
        items();
        self.clip.set(before);
    }

    fn pixels(&self, [x, y]: [f32; 2]) -> Vec2 {
        Vec2::new(x, y) * self.scale
    }

    /// Adds triangles that take `count` indices. Nothing is gathered on the way, as
    /// shapes are drawn at each frame.
    fn mesh(
        &self,
        count: usize,
        vertices: impl IntoIterator<Item = (Vec2, [u8; 4])>,
        indices: impl IntoIterator<Item = u32>,
    ) {
        let mut picture = self.picture.borrow_mut();
        picture.command(Texture::Glyphs, self.clip.get(), count);
        let base = picture.vertices.len() as u32;
        let uv = Glyphs::opaque();
        picture
            .vertices
            .extend(vertices.into_iter().map(|(position, color)| Vertex {
                position: position.to_array(),
                uv,
                color,
            }));
        picture
            .indices
            .extend(indices.into_iter().map(|index| base + index));
    }

    /// Fills a convex shape without smoothing its edge, for pieces that meet.
    pub fn quad_filled(&self, corners: [[f32; 2]; 4], color: [f32; 4]) {
        let color = bytes(color);
        let vertices = corners.map(|corner| (self.pixels(corner), color));
        self.mesh(6, vertices, [0, 1, 2, 0, 2, 3]);
    }

    /// Fills a convex shape whose edge fades over a pixel. `points` is in pixels.
    fn fill(&self, points: &[Vec2], color: [f32; 4]) {
        let count = points.len();
        if count < 3 {
            return;
        }
        let color = bytes(color);
        let area: f32 = (0..count)
            .map(|i| points[i].perp_dot(points[(i + 1) % count]))
            .sum();
        let at = |i: usize| points[i];
        let vertices = (0..count).flat_map(|i| {
            let out = normal(count, at, i, true) * (0.5 * area.signum());
            [(points[i] - out, color), (points[i] + out, clear(color))]
        });
        let count = count as u32;
        let inside = (2..count).flat_map(|i| [0, 2 * (i - 1), 2 * i]);
        let rim = (0..count).flat_map(|i| {
            let (a, b) = (2 * i, 2 * ((i + 1) % count));
            [a, b, b + 1, a, b + 1, a + 1]
        });
        // Three for each triangle inside, six for each side of the rim.
        let indices = 3 * (count - 2) + 6 * count;
        self.mesh(indices as usize, vertices, inside.chain(rim));
    }

    /// Lines from point to point, as `width` interface units wide. `at` gives each of
    /// the `count` points, in pixels.
    fn stroke(
        &self,
        count: usize,
        at: impl Fn(usize) -> Vec2,
        color: [f32; 4],
        width: f32,
        closed: bool,
    ) {
        if count < 2 {
            return;
        }
        let color = bytes(color);
        let width = (width * self.scale).max(1.0);
        let (core, edge) = ((width - 1.0) * 0.5, (width + 1.0) * 0.5);
        let vertices = (0..count).flat_map(|i| {
            let (point, normal) = (at(i), normal(count, &at, i, closed));
            [
                (point - normal * edge, clear(color)),
                (point - normal * core, color),
                (point + normal * core, color),
                (point + normal * edge, clear(color)),
            ]
        });
        let pieces = if closed { count } else { count - 1 };
        let indices = (0..pieces).flat_map(|i| {
            let (a, b) = (4 * i as u32, 4 * ((i + 1) % count) as u32);
            (0..3).flat_map(move |side| {
                let (a, b) = (a + side, b + side);
                [a, b, b + 1, a, b + 1, a + 1]
            })
        });
        self.mesh(18 * pieces, vertices, indices);
    }

    pub fn line(&self, a: [f32; 2], b: [f32; 2], color: [f32; 4], width: f32) {
        let ends = [self.pixels(a), self.pixels(b)];
        self.stroke(2, |i| ends[i], color, width, false);
    }

    pub fn polyline(&self, points: &[[f32; 2]], color: [f32; 4], width: f32, closed: bool) {
        let at = |i: usize| self.pixels(points[i]);
        self.stroke(points.len(), at, color, width, closed);
    }

    pub fn triangle_filled(&self, corners: [[f32; 2]; 3], color: [f32; 4]) {
        self.fill(&corners.map(|corner| self.pixels(corner)), color);
    }

    /// The points of a circle: those of the list up to the number that is returned.
    fn circle_points(&self, center: [f32; 2], radius: f32) -> ([Vec2; CIRCLE_POINTS], usize) {
        let (center, radius) = (self.pixels(center), radius * self.scale);
        let segments = ((radius * 2.0) as usize).clamp(12, CIRCLE_POINTS);
        let mut points = [Vec2::ZERO; CIRCLE_POINTS];
        for (i, point) in points.iter_mut().take(segments).enumerate() {
            *point = center + radius * Vec2::from_angle(TAU * i as f32 / segments as f32);
        }
        (points, segments)
    }

    pub fn circle(&self, center: [f32; 2], radius: f32, color: [f32; 4], width: f32) {
        let (points, count) = self.circle_points(center, radius);
        self.stroke(count, |i| points[i], color, width, true);
    }

    pub fn circle_filled(&self, center: [f32; 2], radius: f32, color: [f32; 4]) {
        let (points, count) = self.circle_points(center, radius);
        self.fill(&points[..count], color);
    }

    /// The outline of a rectangle, on whole pixels: the points of the list up to the
    /// number that is returned.
    fn rect_points(
        &self,
        min: [f32; 2],
        max: [f32; 2],
        rounding: f32,
    ) -> ([Vec2; RECT_POINTS], usize) {
        let (min, max) = (self.pixels(min).round(), self.pixels(max).round());
        let mut points = [Vec2::ZERO; RECT_POINTS];
        if rounding <= 0.0 {
            points[..4].copy_from_slice(&[
                min,
                Vec2::new(max.x, min.y),
                max,
                Vec2::new(min.x, max.y),
            ]);
            return (points, 4);
        }
        let radius = (rounding * self.scale).min((max - min).min_element() * 0.5);
        let (low, high) = (min + radius, max - radius);
        let centers = [
            low,
            Vec2::new(high.x, low.y),
            high,
            Vec2::new(low.x, high.y),
        ];
        let turns = centers
            .into_iter()
            .enumerate()
            .flat_map(|(corner, center)| {
                (0..=CORNER_STEPS).map(move |step| {
                    let turn = corner as f32 + 2.0 + step as f32 / CORNER_STEPS as f32;
                    center + radius * Vec2::from_angle(turn * FRAC_PI_2)
                })
            });
        for (point, turn) in points.iter_mut().zip(turns) {
            *point = turn;
        }
        (points, RECT_POINTS)
    }

    pub fn rect(&self, min: [f32; 2], max: [f32; 2], color: [f32; 4], width: f32) {
        let (points, count) = self.rect_points(min, max, 0.0);
        self.stroke(count, |i| points[i], color, width, true);
    }

    pub fn rect_filled(&self, min: [f32; 2], max: [f32; 2], color: [f32; 4], rounding: f32) {
        let (points, count) = self.rect_points(min, max, rounding);
        self.fill(&points[..count], color);
    }

    /// Adds `count` rectangles of a picture, each with its texture coordinates.
    fn textured(
        &self,
        texture: Texture,
        count: usize,
        rects: impl IntoIterator<Item = ([f32; 4], [f32; 4])>,
        color: [f32; 4],
    ) {
        let color = bytes(color);
        let mut picture = self.picture.borrow_mut();
        picture.command(texture, self.clip.get(), 6 * count);
        for ([left, top, right, bottom], [u0, v0, u1, v1]) in rects {
            let base = picture.vertices.len() as u32;
            let corners = [
                ([left, top], [u0, v0]),
                ([right, top], [u1, v0]),
                ([right, bottom], [u1, v1]),
                ([left, bottom], [u0, v1]),
            ];
            picture
                .vertices
                .extend(corners.map(|(position, uv)| Vertex {
                    position,
                    uv,
                    color,
                }));
            picture
                .indices
                .extend([0, 1, 2, 0, 2, 3].map(|index| base + index));
        }
    }

    /// A picture, or the part of it that the texture coordinates `uv` bound.
    pub fn image(&self, texture: Texture, min: [f32; 2], max: [f32; 2], uv: [f32; 4]) {
        let (min, max) = (self.pixels(min), self.pixels(max));
        let rect = ([min.x, min.y, max.x, max.y], uv);
        self.textured(texture, 1, [rect], [1.0; 4]);
    }

    /// A line of text whose top left corner is at `at`.
    pub fn text(&self, at: [f32; 2], color: [f32; 4], text: &str) {
        let mut glyphs = self.glyphs.borrow_mut();
        let start = self.pixels(at).round();
        let side = ATLAS_SIDE as f32;
        // Counted first, as the command takes their number.
        let shown = |&letter: &char| glyphs.get(letter).cell[2] > 0;
        let count = text.chars().filter(shown).count();
        if count == 0 {
            return;
        }
        let mut x = start.x - Glyphs::margin();
        let rects = text.chars().filter_map(|letter| {
            let glyph = glyphs.get(letter);
            let [u, v, width, height] = glyph.cell.map(|edge| edge as f32);
            let rect = (width > 0.0).then(|| {
                (
                    [x, start.y, x + width, start.y + height],
                    [u, v, u + width, v + height].map(|edge| edge / side),
                )
            });
            x += glyph.advance;
            rect
        });
        self.textured(Texture::Glyphs, count, rects, color);
    }

    /// The room that a line of text takes.
    pub fn text_size(&self, text: &str) -> Vec2 {
        let mut glyphs = self.glyphs.borrow_mut();
        let width: f32 = text.chars().map(|letter| glyphs.get(letter).advance).sum();
        Vec2::new(width / self.scale, LINE_HEIGHT)
    }
}

/// The direction to the side of a line at its point `i`, of the `count` that `at`
/// gives. At a corner it is longer, so that the line keeps its width.
fn normal(count: usize, at: impl Fn(usize) -> Vec2, i: usize, closed: bool) -> Vec2 {
    let side = |i: usize| {
        let along = (at((i + 1) % count) - at(i % count)).normalize_or_zero();
        Vec2::new(along.y, -along.x)
    };
    let (before, after) = match (i, closed) {
        (0, false) => (side(0), side(0)),
        (i, false) if i + 1 == count => (side(i - 1), side(i - 1)),
        _ => (side(i + count - 1), side(i)),
    };
    let middle = (before + after) * 0.5;
    // No longer than twice the width, at a sharp corner.
    middle / middle.length_squared().max(0.25)
}
