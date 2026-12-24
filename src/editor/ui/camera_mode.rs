//! The two ways to move the camera of the scene. Fly is the mouse look of `view_panel`,
//! with the keys. Orbit only takes the mouse, and turns around the selected entity.

use super::{
    scene_panel,
    view_panel::{self, Area},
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
use glam::Vec3;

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
    let (held, shift) = (shell.pane.input.flying, sketch.input.shift());
    // Shift may go down or up during a drag.
    let (turning, sliding) = (held && !shift, held && shift);
    if !held && wheel == 0.0 {
        return;
    }
    // Physical pixels: from the held cursor, or else from the interface.
    let moved = shell.pane.look.unwrap_or(sketch.input.mouse_delta());
    let floor = Floor::new(&state.map);
    let camera = &mut shell.camera;
    let [width, height] = area.pixels.map(|side| side as f32);
    let pivot = selected
        .and_then(|id| view_panel::entity_box(state, models, id))
        .map(|(min, max)| 0.5 * (min + max) + shell.orbit.offset);
    let Some(pivot) = pivot else {
        if turning {
            camera.turn(moved);
        }
        if sliding {
            camera.slide(moved * (camera.speed(false) * DRAG_SECONDS / height));
        }
        camera.eye += camera.forward() * (camera.speed(shift) * NOTCH_SECONDS * wheel);
        return;
    };
    if sliding {
        let depth = (pivot - camera.eye).dot(camera.forward());
        let before = camera.eye;
        camera.slide(moved * (camera.view_height(depth.max(MIN_SLIDE_DEPTH_M)) / height));
        // The ground may stop the camera, and the pivot goes where it goes.
        camera.keep_above(&floor);
        shell.orbit.offset += camera.eye - before;
        // The wheel does nothing during a slide.
        return;
    }
    face(camera, pivot, width / height);
    if turning {
        camera.orbit(pivot, moved, &floor);
    }
    if wheel != 0.0 {
        camera.approach(pivot, wheel, &floor);
    }
}

/// An entity that is out of sight, chosen in the tree, is looked at first.
fn face(camera: &mut Camera, pivot: Vec3, aspect: f32) {
    if !camera.sees(pivot, aspect) {
        camera.look_along(pivot - camera.eye);
    }
}
