//! The icons of the buttons. They come from one picture, `icons_atlas.png`,
//! whose cells `assets/editor/icons_atlas.md` lists.

use crate::{
    editor::tools::brush::BrushTool,
    renderer::{icon_texture, ICON_ATLAS_SIZE},
};
use dear_imgui_rs::{DrawListMut, Ui};

/// The side of a cell of the picture, in texels.
const CELL: f32 = 128.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Raise,
    Lower,
    Smooth,
    Flatten,
    Noise,
    Plant,
    Erase,
    Standard,
    Wireframe,
    WireframeOnly,
}

impl Icon {
    /// The column and the row of its cell, counted from the top left.
    const fn cell(self) -> [f32; 2] {
        match self {
            Self::Raise => [0.0, 0.0],
            Self::Lower => [1.0, 0.0],
            Self::Smooth => [2.0, 0.0],
            Self::Flatten => [3.0, 0.0],
            Self::Noise => [4.0, 0.0],
            Self::Plant => [0.0, 1.0],
            Self::Erase => [1.0, 1.0],
            Self::Standard => [2.0, 1.0],
            Self::Wireframe => [3.0, 1.0],
            Self::WireframeOnly => [4.0, 1.0],
        }
    }

    /// Draws the icon in the square `min`..`max` of the window being built.
    pub fn draw(self, ui: &Ui, min: [f32; 2], max: [f32; 2]) {
        ui.with_window_draw_list(|list| self.draw_on(list, min, max));
    }

    /// The same on any draw list.
    pub fn draw_on(self, list: &DrawListMut<'_>, min: [f32; 2], max: [f32; 2]) {
        let [column, row] = self.cell();
        let size = ICON_ATLAS_SIZE.map(|side| side as f32);
        let uv0 = [column * CELL / size[0], row * CELL / size[1]];
        let uv1 = [
            (column + 1.0) * CELL / size[0],
            (row + 1.0) * CELL / size[1],
        ];
        list.add_image(icon_texture(), min, max, uv0, uv1, [1.0, 1.0, 1.0, 1.0]);
    }
}

impl From<BrushTool> for Icon {
    fn from(tool: BrushTool) -> Self {
        match tool {
            BrushTool::Raise => Self::Raise,
            BrushTool::Lower => Self::Lower,
            BrushTool::Smooth => Self::Smooth,
            BrushTool::Flatten => Self::Flatten,
            BrushTool::Noise => Self::Noise,
        }
    }
}

/// A symbol that the code draws itself, in any colour and size: the tools of the
/// entities and what an entity has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Glyph {
    Select,
    Move,
    Rotate,
    Scale,
    Camera,
    Light,
    Model,
    Empty,
}

impl Glyph {
    /// Draws the glyph inside the square of side `2 * half` around `center`.
    pub fn draw_on(self, list: &DrawListMut<'_>, center: [f32; 2], half: f32, color: [f32; 4]) {
        let [x, y] = center;
        let h = half;
        let line = |a: [f32; 2], b: [f32; 2]| {
            list.add_line(a, b, color).thickness(1.6).build();
        };
        let head = |tip: [f32; 2], toward: [f32; 2]| {
            // A small triangle that points along `toward`.
            let side = [-toward[1], toward[0]];
            let back = [tip[0] - toward[0] * h * 0.4, tip[1] - toward[1] * h * 0.4];
            list.add_triangle(
                tip,
                [back[0] + side[0] * h * 0.3, back[1] + side[1] * h * 0.3],
                [back[0] - side[0] * h * 0.3, back[1] - side[1] * h * 0.3],
                color,
            )
            .filled(true)
            .build();
        };
        match self {
            Self::Select => {
                // An arrow cursor, its tip up and to the left.
                list.add_triangle(
                    [x - h * 0.55, y - h * 0.95],
                    [x - h * 0.55, y + h * 0.65],
                    [x + h * 0.6, y + h * 0.1],
                    color,
                )
                .filled(true)
                .build();
                line([x - h * 0.05, y + h * 0.2], [x + h * 0.35, y + h * 0.95]);
            }
            Self::Move => {
                for toward in [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]] {
                    let tip = [x + toward[0] * h, y + toward[1] * h];
                    line(
                        [x, y],
                        [tip[0] - toward[0] * h * 0.3, tip[1] - toward[1] * h * 0.3],
                    );
                    head(tip, toward);
                }
            }
            Self::Rotate => {
                let points: Vec<[f32; 2]> = (0..=18)
                    .map(|i| {
                        let angle = -0.35 * std::f32::consts::PI
                            + 1.6 * std::f32::consts::PI * i as f32 / 18.0;
                        [x + angle.cos() * h * 0.8, y + angle.sin() * h * 0.8]
                    })
                    .collect();
                list.add_polyline(points.clone(), color)
                    .thickness(1.8)
                    .build();
                let (end, before) = (points[18], points[16]);
                let toward = [end[0] - before[0], end[1] - before[1]];
                let length = toward[0].hypot(toward[1]).max(1e-3);
                head(end, [toward[0] / length, toward[1] / length]);
            }
            Self::Scale => {
                list.add_rect(
                    [x - h * 0.8, y - h * 0.1],
                    [x + h * 0.1, y + h * 0.8],
                    color,
                )
                .thickness(1.6)
                .build();
                list.add_rect(
                    [x - h * 0.55, y + h * 0.15],
                    [x - h * 0.15, y + h * 0.55],
                    color,
                )
                .filled(true)
                .build();
                line([x - h * 0.1, y + h * 0.1], [x + h * 0.55, y - h * 0.55]);
                head(
                    [x + h * 0.85, y - h * 0.85],
                    [
                        std::f32::consts::FRAC_1_SQRT_2,
                        -std::f32::consts::FRAC_1_SQRT_2,
                    ],
                );
            }
            Self::Camera => {
                list.add_rect([x - h, y - h * 0.55], [x + h * 0.35, y + h * 0.55], color)
                    .filled(true)
                    .rounding(1.5)
                    .build();
                list.add_triangle(
                    [x + h * 0.45, y],
                    [x + h, y - h * 0.5],
                    [x + h, y + h * 0.5],
                    color,
                )
                .filled(true)
                .build();
            }
            Self::Light => {
                list.add_circle([x, y], h * 0.45, color)
                    .filled(true)
                    .build();
                for i in 0..8 {
                    let angle = std::f32::consts::FRAC_PI_4 * i as f32;
                    let (s, c) = angle.sin_cos();
                    line([x + c * h * 0.65, y + s * h * 0.65], [x + c * h, y + s * h]);
                }
            }
            Self::Model => {
                // A cube seen from above one of its corners.
                let (w, q) = (h * 0.87, h * 0.5);
                let corners = [
                    [x, y - h],
                    [x + w, y - q],
                    [x + w, y + q],
                    [x, y + h],
                    [x - w, y + q],
                    [x - w, y - q],
                ];
                list.add_polyline(corners.to_vec(), color)
                    .thickness(1.6)
                    .flags(dear_imgui_rs::DrawFlags::CLOSED)
                    .build();
                line(center, corners[1]);
                line(center, corners[3]);
                line(center, corners[5]);
            }
            Self::Empty => {
                let corners = [[x, y - h], [x + h, y], [x, y + h], [x - h, y]];
                list.add_polyline(corners.to_vec(), color)
                    .thickness(1.6)
                    .flags(dear_imgui_rs::DrawFlags::CLOSED)
                    .build();
                list.add_circle([x, y], 1.8, color).filled(true).build();
            }
        }
    }
}
