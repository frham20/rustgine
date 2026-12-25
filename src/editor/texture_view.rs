//! How the Asset Library looks at the open texture: which of its levels, which of its
//! channels, how close. The renderer draws the preview from this.

use crate::{
    ecs::id::TextureId,
    renderer::{Channels, TexturePreview},
};
use glam::Vec2;

/// How much one notch of the wheel brings the texture closer.
const WHEEL_STEP: f32 = 1.25;
const ZOOM_RANGE: [f32; 2] = [0.25, 64.0];

pub struct TextureView {
    /// The level that fills the view, or `None` for all of them side by side.
    pub level: Option<u32>,
    pub channels: Channels,
    /// 1 shows the whole of it.
    zoom: f32,
    /// How far it is moved from the middle, in pixels.
    pan: Vec2,
    /// The texture that the zoom and the level were chosen for.
    shown: Option<TextureId>,
    /// The size of the preview in pixels, once it has been shown.
    size: Option<[u32; 2]>,
}

impl Default for TextureView {
    fn default() -> Self {
        Self {
            level: Some(0),
            channels: Channels::All,
            zoom: 1.0,
            pan: Vec2::ZERO,
            shown: None,
            size: None,
        }
    }
}

impl TextureView {
    /// Shows the whole texture again.
    pub fn fit(&mut self) {
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
    }

    /// Brings the view up to date for a preview of `size` pixels of this texture, which
    /// has this many levels.
    pub fn refresh(&mut self, size: [u32; 2], id: TextureId, levels: u32) {
        if self.shown != Some(id) {
            self.shown = Some(id);
            self.level = self.level.map(|_| 0);
            self.channels = Channels::All;
            self.fit();
        }
        self.level = self.level.map(|level| level.min(levels.max(1) - 1));
        self.size = Some(size);
    }

    /// Moves the texture by `pixels`, and brings it closer by `wheel` notches around
    /// `at`, from the middle of the view in pixels.
    pub fn navigate(&mut self, pixels: Vec2, wheel: f32, at: Vec2) {
        self.pan += pixels;
        if wheel != 0.0 {
            let [least, most] = ZOOM_RANGE;
            let zoom = (self.zoom * WHEEL_STEP.powf(wheel)).clamp(least, most);
            // What is under the mouse stays there.
            self.pan = at + (self.pan - at) * (zoom / self.zoom);
            self.zoom = zoom;
        }
    }

    /// The preview of this frame, once the view has been shown. `normals` says that
    /// the texture is a normal map.
    pub fn preview(&self, normals: bool) -> Option<TexturePreview> {
        Some(TexturePreview {
            size: self.size?,
            level: self.level,
            channels: self.channels,
            normals,
            zoom: self.zoom,
            pan: self.pan,
        })
    }
}
