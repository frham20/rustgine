//! The entities in the view: a symbol and the name of each one at its place, which
//! a click selects. One whose model is drawn has none, as its model is there to click. They are drawn by the interface over the image, so they are
//! seen in the editor and not in the game.

use crate::ecs::{
    component::{Camera, Effect, ForceField, Light, Model},
    id::EntityId,
    world::{Walk, World},
};
use crate::editor::{ui::icons::Glyph, EditorState, ViewState};
use crate::interface::{MouseButton, Sketch};
use crate::renderer::Models;
use glam::{Vec2, Vec3};

/// How many entities get a marker. A scene with more still works; the rest only
/// show in the tree.
const MAX_MARKERS: usize = 1000;
/// How near the mouse has to be to a marker to take it, in interface units.
const PICK: f32 = 14.0;
const HALF: f32 = 8.0;
const NORMAL: [f32; 4] = [0.92, 0.92, 0.92, 0.95];
const HOVERED: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const SELECTED: [f32; 4] = [1.0, 0.78, 0.25, 1.0];
const SHADOW: [f32; 4] = [0.0, 0.0, 0.0, 0.75];

fn glyph(world: &World, id: EntityId) -> Glyph {
    if world.get::<Camera>(id).is_some() {
        Glyph::Camera
    } else if world.get::<Light>(id).is_some() {
        Glyph::Light
    } else if world.get::<Effect>(id).is_some() || world.get::<ForceField>(id).is_some() {
        Glyph::Effect
    } else if world.get::<Model>(id).is_some() {
        Glyph::Model
    } else {
        Glyph::Empty
    }
}

/// The lists of `update`, kept from one frame to the next for their room.
#[derive(Default)]
pub struct Markers {
    walk: Walk,
    shown: Vec<(EntityId, Vec2)>,
}

/// What a click on the view came to.
pub enum Click {
    /// It took the marker of this entity.
    Marker(EntityId),
    /// It took no marker: the ray of the view under the mouse.
    Scene(ViewState, (Vec3, Vec3)),
}

/// Whether the view shows the entity by its model alone.
fn shown_by_model(world: &World, models: &Models, id: EntityId) -> bool {
    let model = world.get::<Model>(id).and_then(|model| model.model);
    model.is_some_and(|model| models.drawable(model))
        && world.get::<Camera>(id).is_none()
        && world.get::<Light>(id).is_none()
        && world.get::<Effect>(id).is_none()
        && world.get::<ForceField>(id).is_none()
}

/// Draws the markers, and returns what a left click on the view took. A brush owns
/// the click, and so does a handle of a tool: `taken` is whether one has the mouse.
pub fn update(
    sketch: &Sketch,
    state: &EditorState,
    models: &Models,
    selected: Option<EntityId>,
    taken: bool,
    Markers {
        walk,
        shown: markers,
    }: &mut Markers,
) -> Option<Click> {
    let view = state.view?;
    let world = &state.entities;
    let mouse = sketch.mouse();
    markers.clear();
    let marked = |&id: &EntityId| {
        Some(id) == selected || !(world.is_folder(id) || shown_by_model(world, models, id))
    };
    world.walk(walk);
    for id in walk.ids.iter().copied().filter(marked).take(MAX_MARKERS) {
        let Some(matrix) = world.world_matrix(id) else {
            continue;
        };
        if let Some((screen, _)) = view.project(matrix.w_axis.truncate()) {
            markers.push((id, Vec2::from(screen)));
        }
    }
    let free = view.ray.filter(|_| {
        !taken && !state.tool_active() && !state.roads.is_active() && !state.rivers.is_active()
    });
    let hovered = free.and_then(|_| {
        markers
            .iter()
            .map(|&(id, at)| (id, at.distance(mouse)))
            .filter(|&(_, distance)| distance < PICK)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    });

    let [left, top] = view.position;
    let [width, height] = view.size;
    sketch.clipped([left, top], [left + width, top + height], || {
        for &(id, at) in markers.iter() {
            let color = if Some(id) == selected {
                SELECTED
            } else if Some(id) == hovered {
                HOVERED
            } else {
                NORMAL
            };
            // The handles of a tool are at the same place as the symbol.
            if !(Some(id) == selected && state.transform.tool.is_some()) {
                let center = at.to_array();
                // A dark symbol under the bright one, so that it shows on any ground.
                glyph(world, id).draw(sketch, [center[0] + 1.0, center[1] + 1.0], HALF, SHADOW);
                glyph(world, id).draw(sketch, center, HALF, color);
            }
            if let Some(name) = world.name(id) {
                let size = sketch.text_size(name);
                let at = at + Vec2::new(-size.x * 0.5, HALF + 3.0);
                sketch.text((at + Vec2::ONE).to_array(), SHADOW, name);
                sketch.text(at.to_array(), color, name);
            }
        }
    });
    let ray = free.filter(|_| sketch.is_mouse_clicked(MouseButton::Left))?;
    Some(hovered.map_or(Click::Scene(view, ray), Click::Marker))
}
