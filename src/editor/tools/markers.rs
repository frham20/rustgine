//! The entities in the view: a symbol and the name of each one at its place, which
//! a click selects. They are drawn by the interface over the image, so they are
//! seen in the editor and not in the game.

use crate::ecs::{
    component::{Camera, Light, Model},
    id::EntityId,
    world::World,
};
use crate::editor::{ui::icons::Glyph, EditorState};
use dear_imgui_rs::{MouseButton, Ui};
use glam::Vec2;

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
    } else if world.get::<Model>(id).is_some() {
        Glyph::Model
    } else {
        Glyph::Empty
    }
}

/// What a click on the view came to.
pub enum Click {
    /// It took the marker of this entity.
    Marker(EntityId),
    /// It took nothing that can be selected.
    Empty,
}

/// Draws the markers, and returns what a left click on the view took. A brush owns
/// the click, and so does a handle of a tool: `taken` is whether one has the mouse.
pub fn update(
    ui: &Ui,
    state: &EditorState,
    selected: Option<EntityId>,
    taken: bool,
) -> Option<Click> {
    let view = state.view?;
    let world = &state.entities;
    let mouse = Vec2::from(ui.mouse_pos());
    let mut markers = Vec::new();
    for id in world.ids().into_iter().take(MAX_MARKERS) {
        let Some(matrix) = world.world_matrix(id) else {
            continue;
        };
        if let Some((screen, _)) = view.project(matrix.w_axis.truncate()) {
            markers.push((id, Vec2::from(screen)));
        }
    }
    let free = view.ray.filter(|_| !taken && !state.tool_active());
    let hovered = free.and_then(|_| {
        markers
            .iter()
            .map(|&(id, at)| (id, at.distance(mouse)))
            .filter(|&(_, distance)| distance < PICK)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    });

    let list = ui.get_foreground_draw_list();
    let [left, top] = view.position;
    let [width, height] = view.size;
    list.with_clip_rect([left, top], [left + width, top + height], || {
        for &(id, at) in &markers {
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
                glyph(world, id).draw_on(&list, [center[0] + 1.0, center[1] + 1.0], HALF, SHADOW);
                glyph(world, id).draw_on(&list, center, HALF, color);
            }
            if let Some(name) = world.name(id) {
                let size = Vec2::from(ui.calc_text_size(name));
                let at = at + Vec2::new(-size.x * 0.5, HALF + 3.0);
                list.add_text((at + Vec2::ONE).to_array(), SHADOW, name);
                list.add_text(at.to_array(), color, name);
            }
        }
    });
    if free.is_none() || !ui.is_mouse_clicked(MouseButton::Left) {
        return None;
    }
    Some(hovered.map_or(Click::Empty, Click::Marker))
}
