//! The icons of the buttons. They come from one picture, `icons_atlas.png`,
//! whose cells `assets/editor/icons_atlas.md` lists.

use crate::renderer::{icon_texture, ICON_ATLAS_SIZE};
use dear_imgui_rs::Ui;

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
        let [column, row] = self.cell();
        let size = ICON_ATLAS_SIZE.map(|side| side as f32);
        let uv0 = [column * CELL / size[0], row * CELL / size[1]];
        let uv1 = [
            (column + 1.0) * CELL / size[0],
            (row + 1.0) * CELL / size[1],
        ];
        ui.with_window_draw_list(|list| {
            list.add_image(icon_texture(), min, max, uv0, uv1, [1.0, 1.0, 1.0, 1.0]);
        });
    }
}
