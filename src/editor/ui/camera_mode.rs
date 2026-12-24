//! The two ways to move the camera of the scene. Fly is the mouse look of `view_panel`,
//! with the keys. Orbit only takes the mouse, and turns around the selected entity. The
//! previews of the Asset Library are turned with the same gestures.

use super::{
    scene_panel,
    view_panel::{self, Area, Pane},
    Shell,
};
use crate::{
    camera::Camera,
    ecs::id::EntityId,
    editor::EditorState,
    interface::{MouseButton, Sketch},
    renderer::Models,
    terrain::floor::Floor,
};
use glam::{Vec2, Vec3};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum CameraMode {
    #[default]
    Fly,
    Orbit,
}

impl CameraMode {
    /// The button that moves the camera while it is held.
    pub fn button(self) -> MouseButton {
        match self {
            Self::Fly => MouseButton::Right,
            Self::Orbit => MouseButton::Middle,
        }
    }
}

/// What the camera of the Orbit mode turns around.
#[derive(Default)]
pub struct Orbit {
    /// The selected entity, when the offset was last changed.
    entity: Option<EntityId>,
    /// From the middle of the entity to the pivot: how far a slide moved it.
    offset: Vec3,
}

/// The seconds of flight, at the speed of the camera, that one notch of the wheel is worth
/// when nothing is selected.
const NOTCH_SECONDS: f32 = 0.1;
/// The seconds of flight that a drag over the height of the view is worth when nothing is
/// selected.
const DRAG_SECONDS: f32 = 1.0;
/// The pivot counts as at least this far when the camera slides, or it could not leave it.
const MIN_SLIDE_DEPTH_M: f32 = 1.0;

/// One frame of the Orbit mode. `wheel` is what the wheel turned for the camera, in notches.
pub fn update(
    sketch: &Sketch,
    state: &EditorState,
    shell: &mut Shell,
    models: &Models,
    area: &Area,
    wheel: f32,
) {
    let selected = scene_panel::selected_entity(state, shell);
    if shell.orbit.entity != selected {
        shell.orbit = Orbit {
            entity: selected,
            offset: Vec3::ZERO,
        };
    }
    let motion = Motion::new(sketch, &shell.pane, shell.pane.input.flying, wheel);
    if motion.is_none() {
        return;
    }
    let middle = selected
        .and_then(|id| view_panel::entity_box(state, models, id))
        .map(|(min, max)| 0.5 * (min + max));
    let camera = &mut shell.camera;
    let Some(middle) = middle else {
        let height = area.pixels[1] as f32;
        camera.turn(motion.turn);
        camera.slide(motion.slide * (camera.speed(false) * DRAG_SECONDS / height));
        let boost = sketch.input.shift();
        camera.eye += camera.forward() * (camera.speed(boost) * NOTCH_SECONDS * wheel);
        return;
    };
    let mut pivot = middle + shell.orbit.offset;
    around(camera, &mut pivot, &motion, area, &Floor::new(&state.map));
    shell.orbit.offset = pivot - middle;
}

/// What the mouse asks of a camera that turns around a pivot, in this frame.
pub struct Motion {
    /// In physical pixels.
    pub turn: Vec2,
    pub slide: Vec2,
    /// In notches, toward the pivot.
    pub wheel: f32,
}

impl Motion {
    /// `held` says that the button that turns the camera is held. With Shift, which may go
    /// down or up during a drag, it slides.
    pub fn new(sketch: &Sketch, pane: &Pane, held: bool, wheel: f32) -> Self {
        // From the held cursor, or else from the interface.
        let moved = match held {
            true => pane.look.unwrap_or(sketch.input.mouse_delta()),
            false => Vec2::ZERO,
        };
        let (turn, slide) = match sketch.input.shift() {
            true => (Vec2::ZERO, moved),
            false => (moved, Vec2::ZERO),
        };
        Self { turn, slide, wheel }
    }

    pub fn is_none(&self) -> bool {
        self.turn == Vec2::ZERO && self.slide == Vec2::ZERO && self.wheel == 0.0
    }
}

/// Moves `camera` around `pivot`, which a slide takes along.
pub fn around(camera: &mut Camera, pivot: &mut Vec3, motion: &Motion, area: &Area, floor: &Floor) {
    let [width, height] = area.pixels.map(|side| side as f32);
    if motion.slide != Vec2::ZERO {
        let depth = (*pivot - camera.eye).dot(camera.forward());
        let before = camera.eye;
        camera.slide(motion.slide * (camera.view_height(depth.max(MIN_SLIDE_DEPTH_M)) / height));
        // The ground may stop the camera, and the pivot goes where it goes.
        camera.keep_above(floor);
        *pivot += camera.eye - before;
    }
    if motion.turn == Vec2::ZERO && motion.wheel == 0.0 {
        return;
    }
    // A pivot that is out of sight, as an entity chosen in the tree may be, is looked at
    // first.
    if !camera.sees(*pivot, width / height) {
        camera.look_along(*pivot - camera.eye);
    }
    if motion.turn != Vec2::ZERO {
        camera.orbit(*pivot, motion.turn, floor);
    }
    if motion.wheel != 0.0 {
        camera.approach(*pivot, motion.wheel, floor);
    }
}
