//! What the previews of the trees and of the models share: the picture that the
//! renderer draws, turned with the mouse, and the labels over it.

use super::{
    camera_mode::Motion,
    view_panel::{Area, Pane},
};
use crate::{
    camera::LOOK_SENSITIVITY,
    interface::{MouseButton, Sketch, Texture, LINE_HEIGHT, VK_F},
    trees::view::OrbitCamera,
};
use glam::Vec2;

/// The gestures that the previews have in common.
pub const CONTROLS: &str = "Middle button orbit   Shift + middle button slide   Wheel closer";
const LABEL_MARGIN: f32 = 8.0;
const LABEL_PADDING: f32 = 6.0;

/// Draws the picture, and moves the camera with the mouse as the Orbit mode of the scene
/// does. Returns whether the key that frames was pressed over it.
pub fn show(
    sketch: &Sketch,
    area: &Area,
    pane: &mut Pane,
    picture: Texture,
    camera: &mut OrbitCamera,
) -> bool {
    area.show(sketch, picture);
    let hovered = area.contains(sketch.mouse());
    let held = pane.input.orbiting;
    let wheel = if hovered || held {
        sketch.input.wheel()
    } else {
        0.0
    };
    let motion = Motion::new(sketch, pane, held, wheel);
    if motion.turn != Vec2::ZERO {
        let turn = motion.turn * LOOK_SENSITIVITY;
        camera.turn(-turn.x, turn.y);
    }
    if motion.slide != Vec2::ZERO {
        camera.slide(motion.slide / area.pixels[1] as f32);
    }
    if wheel != 0.0 {
        camera.approach(wheel);
    }
    hold(sketch, pane, hovered);
    hovered && sketch.is_key_pressed(VK_F)
}

/// Follows the middle button, after the camera moved: the frame of the click still holds
/// the movement that led to it.
pub fn hold(sketch: &Sketch, pane: &mut Pane, hovered: bool) {
    let input = &mut pane.input;
    input.orbiting &= sketch.is_mouse_down(MouseButton::Middle);
    input.orbiting |= hovered && !input.flying && sketch.is_mouse_clicked(MouseButton::Middle);
}

/// A line over the top of the picture, and one over its bottom.
pub fn labels(sketch: &Sketch, area: &Area, top: &str, bottom: &str) {
    let height = LINE_HEIGHT + 2.0 * LABEL_PADDING;
    let lines = [
        (top, LABEL_MARGIN),
        (bottom, area.size.y - height - LABEL_MARGIN),
    ];
    for (line, y) in lines.into_iter().filter(|(line, _)| !line.is_empty()) {
        let width = sketch.text_size(line).x + 2.0 * LABEL_PADDING;
        let min = area.min + Vec2::new(LABEL_MARGIN, y);
        let max = min + Vec2::new(width, height);
        sketch.rect_filled(
            min.to_array(),
            max.to_array(),
            [0.06, 0.06, 0.07, 0.72],
            4.0,
        );
        let at = min + Vec2::splat(LABEL_PADDING);
        sketch.text(at.to_array(), [0.86, 0.86, 0.88, 1.0], line);
    }
}
