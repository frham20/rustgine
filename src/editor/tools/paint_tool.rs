//! The brushes that paint the layers of the ground, and erase the paint.

use super::{brush::falloff_weight, gizmo};
use crate::{
    editor::{EditorState, ViewState},
    interface::Sketch,
    terrain::{
        ground::BASE_SLOT,
        map::DirtyRect,
        paint::{Paint, Texel},
    },
};
use glam::{UVec2, Vec2};

pub const MIN_RADIUS_M: f32 = 1.0;
pub const MAX_RADIUS_M: f32 = 500.0;
pub const MIN_STRENGTH: f32 = 0.5;
pub const MAX_STRENGTH: f32 = 20.0;
/// The longest time that one frame applies, as for the sculpting tools.
const MAX_FRAME_SECONDS: f32 = 0.1;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Mode {
    #[default]
    Off,
    Paint,
    Erase,
}

#[derive(Clone, Copy)]
pub struct Settings {
    pub mode: Mode,
    /// The layer of the ground that the brush paints with, by its slot among all of
    /// them.
    pub layer: u8,
    pub radius_m: f32,
    /// The share of the cover that the centre gives, or takes, in a second.
    pub strength: f32,
    /// 0 gives a hard edge, 1 fades out from the centre.
    pub falloff: f32,
    /// Whether the view lights up where the layer is.
    pub shown: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Off,
            layer: BASE_SLOT,
            radius_m: 10.0,
            strength: 4.0,
            falloff: 0.5,
            shown: false,
        }
    }
}

/// One application of the brush.
struct Stamp {
    center: Vec2,
    radius: f32,
    falloff: f32,
    /// The cover that the centre gives or takes, out of 1.
    amount: f32,
    /// The layer to paint, or nothing to erase.
    layer: Option<u8>,
}

impl Stamp {
    /// The texels of a map of `side_m` metres that the brush reaches.
    fn footprint(&self, paint_side: u32, side_m: f32) -> DirtyRect {
        let texels = |v: Vec2| (v / side_m + 0.5) * paint_side as f32;
        let limit = Vec2::splat(paint_side as f32);
        let min = texels(self.center - self.radius)
            .floor()
            .clamp(Vec2::ZERO, limit);
        let max = texels(self.center + self.radius)
            .ceil()
            .clamp(Vec2::ZERO, limit);
        DirtyRect {
            min: min.as_uvec2(),
            max: max.as_uvec2(),
        }
    }

    fn apply(&self, paint: &mut Paint, side_m: f32, rect: DirtyRect) {
        let texel_m = side_m / paint.side() as f32;
        let origin = Vec2::splat(0.5 * texel_m - 0.5 * side_m);
        for z in rect.min.y..rect.max.y {
            let row = paint.row_mut(z);
            for x in rect.min.x..rect.max.x {
                let position = origin + UVec2::new(x, z).as_vec2() * texel_m;
                let distance = position.distance(self.center) / self.radius;
                let weight = falloff_weight(distance, self.falloff);
                if weight > 0.0 {
                    self.touch(&mut row[x as usize], weight);
                }
            }
        }
    }

    fn touch(&self, texel: &mut Texel, weight: f32) {
        // Rounded up, so that the faintest rim of the brush still does its work in time.
        let step = ((weight * self.amount).min(1.0) * 255.0).ceil() as u8;
        match self.layer {
            Some(layer) => {
                if texel[0] != layer && texel[1] > 0 {
                    // Over another layer, the rim of the brush leaves it: a texel holds
                    // one layer, and the edge between two is where the brush is strong.
                    if weight < 0.5 {
                        return;
                    }
                }
                *texel = [layer, texel[1].saturating_add(step)];
            }
            None => {
                texel[1] = texel[1].saturating_sub(step);
                if texel[1] == 0 {
                    texel[0] = 0;
                }
            }
        }
    }
}

/// One application of the brush at `center`: `layer` is painted, or the paint erased
/// without one, and `amount` is the cover that the centre gives or takes, out of 1.
pub(in crate::editor) fn paint_at(
    state: &mut EditorState,
    layer: Option<u8>,
    center: Vec2,
    radius: f32,
    falloff: f32,
    amount: f32,
) {
    let side_m = state.map.side_m();
    if state.map.paint.is_empty() {
        if layer.is_none() {
            return;
        }
        state.map.paint = Paint::blank(side_m);
    }
    let stamp = Stamp {
        center,
        radius: radius.max(side_m / state.map.paint.side() as f32),
        falloff: falloff.clamp(0.0, 1.0),
        amount,
        layer,
    };
    let rect = stamp.footprint(state.map.paint.side(), side_m);
    if !rect.is_empty() {
        state.history.touch_paint(&state.map, rect);
        stamp.apply(&mut state.map.paint, side_m, rect);
        state.mark_paint(rect);
    }
}

/// Runs while a brush of the ground is in use and the mouse is over the terrain at
/// `center`.
pub(super) fn update(sketch: &Sketch, state: &mut EditorState, view: &ViewState, center: Vec2) {
    let settings = state.ground;
    let erase = settings.mode == Mode::Erase || sketch.input.shift();
    let side_m = state.map.side_m();
    // Narrower than a texel, the brush would fall between them.
    let texel_m = side_m / crate::terrain::paint::side_for(side_m) as f32;
    let radius = settings.radius_m.max(texel_m);
    let amount = settings.strength * sketch.seconds.min(MAX_FRAME_SECONDS);
    // A layer that was removed paints nothing.
    let there = state.map.ground.layer(settings.layer).is_some();
    if view.pressed && center.is_finite() && amount > 0.0 && (there || erase) {
        let layer = (!erase).then_some(settings.layer);
        paint_at(state, layer, center, radius, settings.falloff, amount);
    }
    gizmo::ground(sketch, view, &state.map, &settings, erase, center);
}
