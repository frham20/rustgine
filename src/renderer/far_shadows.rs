//! Which shadow cascades are drawn again in a frame.
//!
//! The near cascades follow the camera at every frame. The far ones cover
//! kilometres, with texels of metres, so that one of them can wait a frame:
//! while the camera moves, one far cascade is drawn per frame, and the other
//! keeps the matrix, and so the picture, of its last drawing. The picture
//! and its matrix stay together, so the shadow that is looked up is always
//! the one that was drawn, a frame or two older.

use crate::scene::{Frame, SHADOW_CASCADES};

/// The cascades from this one on are the far ones.
const FIRST_FAR: usize = 2;
/// How far the view may move from the centre of a held cascade, in half
/// widths of the cascade, before it is drawn again.
const MAX_DRIFT: f32 = 0.02;

pub(super) struct Plan {
    /// The cascades to draw, if the shadows are drawn at all.
    pub draw: [bool; SHADOW_CASCADES],
    /// Whether a far cascade is behind, so that the shadows are drawn even if
    /// the view looks the same as before.
    pub behind: bool,
}

pub(super) struct FarShadows {
    /// Every cascade is drawn at every frame.
    always: bool,
    held: [[f32; 16]; SHADOW_CASCADES],
    held_sun: [f32; 3],
    last_view: Option<([f32; 16], [f32; 4])>,
    skipped: [bool; SHADOW_CASCADES],
    behind: bool,
    tick: u64,
    redraw: bool,
}

impl FarShadows {
    /// `RG_SHADOWS_EVERY_FRAME` turns the waiting off.
    pub fn new() -> Self {
        Self {
            always: std::env::var_os("RG_SHADOWS_EVERY_FRAME").is_some(),
            held: [[0.0; 16]; SHADOW_CASCADES],
            held_sun: [0.0; 3],
            last_view: None,
            skipped: [false; SHADOW_CASCADES],
            behind: false,
            tick: 0,
            redraw: true,
        }
    }

    /// Draws every cascade at the next frame: the shadow map or the map of the
    /// terrain changed.
    pub fn redraw(&mut self) {
        self.redraw = true;
    }

    /// Decides for the frame, whose cascades `frame` holds, and gives back to
    /// the cascades that wait the matrices of their last drawing.
    pub fn plan(&mut self, frame: &mut Frame) -> Plan {
        self.tick += 1;
        let view = (frame.view_projection, frame.camera);
        let moved = self.last_view.replace(view) != Some(view);
        let sun = [frame.sun[0], frame.sun[1], frame.sun[2]];
        // The sun moving, a jump of the camera, a new map and a view that has
        // stopped all bring every cascade up to date at once.
        let all = self.always
            || !moved
            || std::mem::take(&mut self.redraw)
            || sun
                .iter()
                .zip(self.held_sun)
                .any(|(now, held)| (now - held).abs() > 1e-5);
        let mut draw = [true; SHADOW_CASCADES];
        let mut waiting = false;
        for cascade in FIRST_FAR..SHADOW_CASCADES {
            let now = frame.light_projection[cascade];
            let held = self.held[cascade];
            let drift = (now[12] - held[12]).abs().max((now[13] - held[13]).abs());
            let turn = (self.tick + cascade as u64).is_multiple_of(2);
            if all || turn || self.skipped[cascade] || drift > MAX_DRIFT {
                self.held[cascade] = now;
                self.skipped[cascade] = false;
            } else {
                frame.light_projection[cascade] = held;
                self.skipped[cascade] = true;
                draw[cascade] = false;
                waiting = true;
            }
        }
        if all {
            self.held_sun = sun;
        }
        // The near cascades always hold the current matrices.
        let behind = std::mem::replace(&mut self.behind, waiting);
        Plan { draw, behind }
    }
}
