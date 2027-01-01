//! The icons of the buttons. They come from one picture, `icons_atlas.png`,
//! whose cells `assets/editor/icons_atlas.md` lists.

use crate::{
    editor::tools::brush::BrushTool,
    interface::{Sketch, Texture},
    renderer::ICON_ATLAS_SIZE,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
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
    FrameSelection,
    FlyCamera,
    OrbitCamera,
    PaintGround,
    ErasePaint,
}

impl Icon {
    /// The side of a cell of the picture, in texels.
    pub const CELL: usize = 128;

    /// The top left corner of its cell, in texels.
    pub fn corner(self) -> [usize; 2] {
        let cell = match self {
            Self::Raise => [0, 0],
            Self::Lower => [1, 0],
            Self::Smooth => [2, 0],
            Self::Flatten => [3, 0],
            Self::Noise => [4, 0],
            Self::Plant => [0, 1],
            Self::Erase => [1, 1],
            Self::Standard => [2, 1],
            Self::Wireframe => [3, 1],
            Self::WireframeOnly => [4, 1],
            Self::FrameSelection => [0, 2],
            Self::FlyCamera => [1, 2],
            Self::OrbitCamera => [2, 2],
            Self::PaintGround => [3, 2],
            Self::ErasePaint => [4, 2],
        };
        cell.map(|index| index * Self::CELL)
    }

    /// Draws the icon in the square `min`..`max`.
    pub fn draw(self, sketch: &Sketch, min: [f32; 2], max: [f32; 2]) {
        let [left, top] = self.corner();
        let [width, height] = ICON_ATLAS_SIZE.map(|side| side as f32);
        let uv = [
            left as f32 / width,
            top as f32 / height,
            (left + Self::CELL) as f32 / width,
            (top + Self::CELL) as f32 / height,
        ];
        sketch.image(Texture::Icons, min, max, uv);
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

/// A symbol that the code draws itself, in any colour and size: what an entity has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Glyph {
    Camera,
    Light,
    Model,
    Effect,
    Empty,
}

impl Glyph {
    /// Draws the glyph inside the square of side `2 * half` around `center`.
    pub fn draw(self, sketch: &Sketch, center: [f32; 2], half: f32, color: [f32; 4]) {
        let [x, y] = center;
        let h = half;
        let line = |a: [f32; 2], b: [f32; 2]| {
            sketch.line(a, b, color, 1.6);
        };
        match self {
            Self::Camera => {
                sketch.rect_filled(
                    [x - h, y - h * 0.55],
                    [x + h * 0.35, y + h * 0.55],
                    color,
                    1.5,
                );
                sketch.triangle_filled(
                    [
                        [x + h * 0.45, y],
                        [x + h, y - h * 0.5],
                        [x + h, y + h * 0.5],
                    ],
                    color,
                );
            }
            Self::Light => {
                sketch.circle_filled([x, y], h * 0.45, color);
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
                sketch.polyline(&corners, color, 1.6, true);
                line(center, corners[1]);
                line(center, corners[3]);
                line(center, corners[5]);
            }
            Self::Effect => {
                // A burst: a dot with sparks that fly up from it.
                sketch.circle_filled([x, y + h * 0.45], h * 0.4, color);
                line([x, y - h * 0.15], [x, y - h]);
                line([x - h * 0.4, y], [x - h * 0.9, y - h * 0.65]);
                line([x + h * 0.4, y], [x + h * 0.9, y - h * 0.65]);
            }
            Self::Empty => {
                let corners = [[x, y - h], [x + h, y], [x, y + h], [x - h, y]];
                sketch.polyline(&corners, color, 1.6, true);
                sketch.circle_filled([x, y], 1.8, color);
            }
        }
    }
}
