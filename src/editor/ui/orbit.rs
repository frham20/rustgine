//! What the previews of the Trees and Models workspaces share: the picture that the
//! renderer draws, turned with the mouse, and the labels over it.

use super::view_panel::Area;
use crate::{
    interface::{MouseButton, Sketch, Texture, LINE_HEIGHT, VK_F},
    trees::view::OrbitCamera,
};
use glam::Vec2;

// Radians of turn for each unit that the mouse drags.
const DRAG_TURN: f32 = 0.008;
// The distance of the camera that one notch of the wheel changes.
const WHEEL_ZOOM: f32 = 0.9;
const LABEL_MARGIN: f32 = 8.0;
const LABEL_PADDING: f32 = 6.0;

/// Draws the picture, and turns the camera with the mouse. Returns whether the key
/// that frames was pressed over it.
pub fn show(sketch: &Sketch, area: &Area, camera: &mut OrbitCamera) -> bool {
    area.show(sketch, Texture::Preview);
    let buttons = [MouseButton::Left, MouseButton::Right, MouseButton::Middle];
    // The interface only tells of a button that went down over the picture.
    if buttons.iter().any(|&button| sketch.is_mouse_down(button)) {
        let moved = sketch.input.mouse_delta() / sketch.scale;
        camera.turn(-moved.x * DRAG_TURN, moved.y * DRAG_TURN);
    }
    let hovered = area.contains(sketch.mouse());
    let wheel = sketch.input.wheel();
    if hovered && wheel != 0.0 {
        camera.zoom(WHEEL_ZOOM.powf(wheel));
    }
    hovered && sketch.is_key_pressed(VK_F)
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
