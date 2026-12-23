//! The Scene panel: the elements of the scene in a tree. The one that is
//! selected is what the Properties panel shows. The entities are a group of the
//! tree, nested by parent, with the buttons that add, copy and delete them.

use super::{SceneItem, Shell};
use crate::{
    camera::Camera as EditorCamera,
    ecs::{
        component::{Camera, Light, Model},
        id::{EntityId, ModelId},
        transform::Transform,
        world::{Error, World, MAX_ENTITIES},
    },
    editor::{tools::pick::pick, EditorState},
};
use dear_imgui_rs::{
    DragDropTargetFlags, Key, MouseButton, StyleColor, StyleVar, TreeNodeToken, Ui, WindowFlags,
    WindowKey,
};
use glam::{Vec2, Vec3};

/// How far in front of the camera a new entity goes when the middle of the view
/// shows no ground, in metres.
const PLACE_AHEAD_M: f32 = 20.0;
/// How far ahead the ground can be, in heights of the camera over it.
const PLACE_REACH: f32 = 3.0;
/// The colour of what the entities say went wrong.
const WARNING: [f32; 4] = [1.0, 0.62, 0.3, 1.0];
const DRAG_NAME: &str = "ENTITY";

/// What the tree and the properties of the entities remember between frames.
#[derive(Default)]
pub struct EntityUi {
    /// The entity whose name is being typed in the tree, and the name.
    rename: Option<(EntityId, String)>,
    /// The rename has just begun, so that its field takes the keys.
    rename_focus: bool,
    /// Why the last change was refused, until the next one.
    pub notice: Option<String>,
    /// The name that the Properties panel is being typed in, and whose it is.
    pub name_edit: Option<(EntityId, String)>,
}

/// What the tree asked for while it drew; done once it has been drawn, because the
/// tree reads the entities.
#[derive(Default)]
struct Asked {
    select: Option<EntityId>,
    rename: Option<EntityId>,
    /// An entity that was dropped on another, or on the group to be unparented.
    reparent: Option<(EntityId, Option<EntityId>)>,
    /// A name that was typed in a row.
    renamed: Option<(EntityId, String)>,
}

/// The kinds of entity that the Add menu makes.
#[derive(Clone, Copy)]
pub(in crate::editor) enum Kind {
    Entity,
    Camera,
    Light,
    Model,
}

/// The tree of the scene: the atmosphere, the terrain with its biomes, and the
/// entities.
pub fn draw(ui: &Ui, key: &WindowKey, open: &mut bool, state: &mut EditorState, shell: &mut Shell) {
    if !*open {
        return;
    }
    ui.window(key)
        .opened(open)
        .flags(WindowFlags::NO_COLLAPSE)
        .build(|| {
            buttons(ui, state, shell);
            // The rows touch, so that no click falls between two of them.
            let style = ui.clone_style();
            let [across, between] = style.item_spacing();
            let _padding = ui.push_style_var(StyleVar::FramePadding([
                style.frame_padding()[0],
                0.5 * between,
            ]));
            let _spacing = ui.push_style_var(StyleVar::ItemSpacing([across, 0.0]));
            let selected = shell.selection;
            let mut picked = None;
            let mut row =
                |item, name, help, leaf| node(ui, selected, &mut picked, item, name, help, leaf);
            drop(row(
                SceneItem::Atmosphere,
                "Atmosphere",
                "The time of day, the Sun, the air, the clouds and the lens.",
                true,
            ));
            let terrain = row(
                SceneItem::Terrain,
                "Terrain",
                "The ground: sculpting, generation and the facts of the map.",
                false,
            );
            if terrain.is_some() {
                drop(row(
                    SceneItem::Biomes,
                    "Biomes",
                    "The forest and the grass of the map, and the tools that plant trees.",
                    true,
                ));
            }
            drop(terrain);
            if let Some(item) = picked.filter(|&item| item != shell.selection) {
                shell.selection = item;
                // A tool belongs to the element whose properties show it.
                state.deselect_tool();
            }
            entities(ui, state, shell);
        });
}

/// Add, Duplicate and Delete, above the tree.
fn buttons(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    let selected = selected_entity(state, shell);
    let full = state.entities.len() >= MAX_ENTITIES;
    {
        let _disabled = ui.begin_disabled_with_cond(full);
        if ui.button("Add") {
            ui.open_popup("##add_entity");
        }
    }
    if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        ui.tooltip_text(if full {
            "A scene has at most 10 000 entities."
        } else {
            "Add an entity where the middle of the view meets the ground."
        });
    }
    if let Some(_popup) = ui.begin_popup("##add_entity") {
        for (kind, name, help) in [
            (
                Kind::Entity,
                "Entity",
                "An entity with a transform and nothing else.",
            ),
            (
                Kind::Camera,
                "Camera",
                "A point of view that Play can start from.",
            ),
            (Kind::Light, "Light", "A point or spot light."),
            (
                Kind::Model,
                "Model",
                "A model of the library, which its properties choose.",
            ),
        ] {
            if ui.menu_item(name) {
                add(state, shell, kind);
            }
            if ui.is_item_hovered() {
                ui.tooltip_text(help);
            }
        }
    }
    ui.same_line();
    {
        let _disabled = ui.begin_disabled_with_cond(selected.is_none() || full);
        if ui.button("Duplicate") {
            if let Some(id) = selected {
                duplicate(state, shell, id);
            }
        }
    }
    if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        ui.tooltip_text("Copy the selected entity and what is under it. Ctrl+D");
    }
    ui.same_line();
    {
        let _disabled = ui.begin_disabled_with_cond(selected.is_none());
        if ui.button("Delete") {
            if let Some(id) = selected {
                delete(state, shell, id);
            }
        }
    }
    if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        ui.tooltip_text("Delete the selected entity and what is under it. Del");
    }
    if let Some(notice) = &shell.entity_ui.notice {
        ui.text_colored(WARNING, notice);
    }
    ui.spacing();
}

/// The entity whose properties are shown, if there is one.
pub fn selected_entity(state: &EditorState, shell: &Shell) -> Option<EntityId> {
    shell
        .entity
        .filter(|&id| shell.selection == SceneItem::Entity && state.entities.contains(id))
}

/// Selects an entity. A brush is put down, like at any change of selection, but the
/// Move, Rotate and Scale tools go on to the next entity.
pub fn select(state: &mut EditorState, shell: &mut Shell, id: EntityId) {
    shell.selection = SceneItem::Entity;
    shell.entity = Some(id);
    // The Move, Rotate and Scale tools go on from one entity to the next.
    state.deselect_brushes();
    shell.entity_ui.notice = None;
}

/// Selects nothing, not even a row of the tree. The tools are left as they are.
pub fn clear_selection(shell: &mut Shell) {
    shell.selection = SceneItem::None;
    shell.entity = None;
    shell.entity_ui.rename = None;
    shell.entity_ui.notice = None;
}

/// Where a new entity goes: the ground under the middle of the view. A view along the
/// ground meets it far away, and what is put there would not be seen: then it is the
/// ground ahead that is nearer.
fn placement(state: &EditorState, camera: &EditorCamera) -> Vec3 {
    let (eye, forward) = (camera.eye, camera.forward());
    let map = &state.map;
    let ground = |at: Vec2| map.height_at(at).max(map.water_level);
    let from = Vec2::new(eye.x, eye.z);
    let middle = placement_along(state, eye, forward);
    let most = PLACE_AHEAD_M.max(PLACE_REACH * (eye.y - ground(from)));
    if from.distance(Vec2::new(middle.x, middle.z)) <= most {
        return middle;
    }
    let near = from + Vec2::new(forward.x, forward.z).normalize_or_zero() * most;
    Vec3::new(near.x, ground(near), near.y)
}

/// Where a ray of the view meets the ground or the water, or else a little way along
/// it.
pub fn placement_along(state: &EditorState, eye: Vec3, direction: Vec3) -> Vec3 {
    let curve = state.view.map_or(0.0, |view| view.curve);
    let map = &state.map;
    match pick(map, eye, direction, curve) {
        Some(hit) => Vec3::new(hit.x, hit.y.max(map.water_level), hit.z),
        None => eye + direction * PLACE_AHEAD_M,
    }
}

/// Adds an entity that shows a model, under its name: at `at`, or else in the middle of
/// the view.
pub fn add_model(state: &mut EditorState, shell: &mut Shell, model: ModelId, at: Option<Vec3>) {
    let at = at.unwrap_or_else(|| placement(state, &shell.camera));
    let name = state.models.name(model).unwrap_or("Model").to_owned();
    let world = state.edit_entities();
    match world.spawn(&name, Transform::at(at), None) {
        Ok(id) => {
            world.insert(
                id,
                Model {
                    model: Some(model),
                    ..Default::default()
                },
            );
            select(state, shell, id);
        }
        Err(error) => shell.entity_ui.notice = Some(error.to_string()),
    }
}

pub(in crate::editor) fn add(state: &mut EditorState, shell: &mut Shell, kind: Kind) {
    let at = placement(state, &shell.camera);
    let name = match kind {
        Kind::Entity => "Entity",
        Kind::Camera => "Camera",
        Kind::Light => "Light",
        Kind::Model => "Model",
    };
    let world = state.edit_entities();
    match world.spawn(name, Transform::at(at), None) {
        Ok(id) => {
            match kind {
                Kind::Entity => {}
                Kind::Camera => drop(world.insert(id, Camera::default())),
                Kind::Light => drop(world.insert(id, Light::default())),
                Kind::Model => drop(world.insert(id, Model::default())),
            }
            select(state, shell, id);
        }
        Err(error) => shell.entity_ui.notice = Some(error.to_string()),
    }
}

fn duplicate(state: &mut EditorState, shell: &mut Shell, id: EntityId) {
    match state.edit_entities().duplicate(id) {
        Ok(copy) => select(state, shell, copy),
        Err(error) => shell.entity_ui.notice = Some(error.to_string()),
    }
}

fn delete(state: &mut EditorState, shell: &mut Shell, id: EntityId) {
    let parent = state.entities.parent(id);
    state.edit_entities().remove(id);
    shell.entity_ui.rename = None;
    shell.entity_ui.notice = None;
    match parent {
        Some(parent) => select(state, shell, parent),
        None => shell.selection = SceneItem::Terrain,
    }
}

/// The Entities group of the tree, and everything under it.
fn entities(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    let count = state.entities.len();
    let group = ui
        .tree_node_config(format!("Entities  {count}###entities"))
        .span_avail_width(true)
        .frame_padding(true)
        .default_open(true)
        .push();
    if ui.is_item_hovered() {
        ui.tooltip_text(
            "Things in the scene with a position, a name and components. \
             Drop an entity here to take it out of its parent.",
        );
    }
    let mut asked = Asked::default();
    if let Some(target) = ui.drag_drop_target() {
        if let Some(Ok(dropped)) =
            target.accept_payload::<EntityId, _>(DRAG_NAME, DragDropTargetFlags::NONE)
        {
            if dropped.delivery {
                asked.reparent = Some((dropped.data, None));
            }
        }
    }
    if group.is_some() {
        let selected = selected_entity(state, shell);
        let world = &state.entities;
        rows(ui, world, shell, selected, world.roots(), &mut asked);
    }
    drop(group);
    apply(state, shell, asked);
}

/// Entities of the tree that follow each other. Those without children are only drawn
/// where the panel shows them, as a scene may have thousands.
fn rows(
    ui: &Ui,
    world: &World,
    shell: &mut Shell,
    selected: Option<EntityId>,
    siblings: impl Iterator<Item = EntityId>,
    asked: &mut Asked,
) {
    // Dear ImGui puts every line on a whole unit.
    let pitch = ui.frame_height().trunc();
    let top = ui.window_pos()[1];
    let bottom = top + ui.window_size()[1];
    let leave_room = |lines: f32| {
        if lines > 0.0 {
            ui.dummy([0.0, lines * pitch]);
        }
    };
    let mut y = ui.cursor_screen_pos()[1];
    let mut skipped = 0.0;
    for id in siblings {
        let at = y + skipped * pitch;
        let renamed = shell.entity_ui.rename.as_ref().map(|(who, _)| *who);
        let hidden = at + pitch < top || at > bottom;
        if hidden && renamed != Some(id) && world.children(id).next().is_none() {
            skipped += 1.0;
            continue;
        }
        leave_room(std::mem::take(&mut skipped));
        row(ui, world, shell, selected, id, asked);
        y = ui.cursor_screen_pos()[1];
    }
    leave_room(skipped);
}

/// One entity of the tree, and its children under it.
fn row(
    ui: &Ui,
    world: &World,
    shell: &mut Shell,
    selected: Option<EntityId>,
    id: EntityId,
    asked: &mut Asked,
) {
    let leaf = world.children(id).next().is_none();
    let name = world.name(id).unwrap_or_default();
    let renaming = shell
        .entity_ui
        .rename
        .as_ref()
        .is_some_and(|(who, _)| *who == id);
    // The identity of the row is the entity's, so that a rename does not close it.
    let label = if renaming {
        format!("###{:016x}", id.bits())
    } else {
        format!("{name}###{:016x}", id.bits())
    };
    let token: Option<TreeNodeToken> = ui
        .tree_node_config(label)
        .open_on_arrow(true)
        .span_avail_width(true)
        .frame_padding(true)
        .default_open(true)
        .leaf(leaf)
        .selected(selected == Some(id))
        .push();
    if renaming {
        rename_field(ui, shell, id, asked);
    } else {
        if ui.is_item_clicked() && !ui.is_item_toggled_open() {
            asked.select = Some(id);
        }
        if ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left) {
            asked.rename = Some(id);
        }
        kinds(ui, world, id);
        if ui.is_item_hovered() {
            ui.tooltip_text(format!("{name}\nID {id}"));
        }
    }
    if let Some(source) = ui.drag_drop_source_config(DRAG_NAME).begin_payload(id) {
        ui.text(name);
        source.end();
    }
    if let Some(target) = ui.drag_drop_target() {
        if let Some(Ok(dropped)) =
            target.accept_payload::<EntityId, _>(DRAG_NAME, DragDropTargetFlags::NONE)
        {
            if dropped.delivery && dropped.data != id {
                asked.reparent = Some((dropped.data, Some(id)));
            }
        }
    }
    if token.is_some() {
        rows(ui, world, shell, selected, world.children(id), asked);
    }
}

/// What the entity has, at the right end of its row.
fn kinds(ui: &Ui, world: &World, id: EntityId) {
    let mut kinds = Vec::new();
    if world.get::<Camera>(id).is_some() {
        kinds.push("Camera");
    }
    if world.get::<Light>(id).is_some() {
        kinds.push("Light");
    }
    if world.get::<Model>(id).is_some() {
        kinds.push("Model");
    }
    if kinds.is_empty() {
        return;
    }
    let text = kinds.join(", ");
    let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
    let color = ui.style_color(StyleColor::TextDisabled);
    let x = max[0] - ui.calc_text_size(&text)[0] - 8.0;
    let y = min[1] + ui.clone_style().frame_padding()[1];
    ui.with_window_draw_list(|list| list.add_text([x, y], color, &text));
}

/// The text field of a row that is being renamed. Enter or leaving the field keeps
/// the name, Escape drops it.
fn rename_field(ui: &Ui, shell: &mut Shell, id: EntityId, asked: &mut Asked) {
    let focus = std::mem::take(&mut shell.entity_ui.rename_focus);
    let Some((_, text)) = shell.entity_ui.rename.as_mut() else {
        return;
    };
    ui.same_line();
    if focus {
        ui.set_keyboard_focus_here();
    }
    ui.set_next_item_width(-1.0);
    let entered = ui
        .input_text("##rename", text)
        .auto_select_all(true)
        .enter_returns_true(true)
        .build();
    if ui.is_key_pressed_with_repeat(Key::Escape, false) {
        shell.entity_ui.rename = None;
    } else if entered || ui.is_item_deactivated() {
        if let Some((_, text)) = shell.entity_ui.rename.take() {
            asked.renamed = Some((id, text));
        }
    }
}

/// Does what the tree asked for.
fn apply(state: &mut EditorState, shell: &mut Shell, asked: Asked) {
    if let Some(id) = asked.select {
        select(state, shell, id);
    }
    if let Some(id) = asked.rename {
        begin_rename(state, shell, id);
    }
    if let Some((id, name)) = asked.renamed {
        rename(state, shell, id, &name);
    }
    if let Some((id, parent)) = asked.reparent {
        // Nothing to do if the entity stays where it is: no step, no change.
        if state.entities.parent(id) != parent {
            state.history.touch_entities(&state.entities);
            match state.entities.set_parent(id, parent) {
                Ok(()) => {
                    state.unsaved = true;
                    shell.entity_ui.notice = None;
                }
                Err(error) => shell.entity_ui.notice = Some(error.to_string()),
            }
        }
    }
}

/// Calls the entity `name`. A name that another entity has is refused: the old one
/// stays, and the panel says so.
pub fn rename(state: &mut EditorState, shell: &mut Shell, id: EntityId, name: &str) {
    state.history.touch_entities(&state.entities);
    match state.entities.rename(id, name) {
        Ok(()) => {
            state.unsaved = true;
            shell.entity_ui.notice = None;
        }
        Err(error @ Error::NameTaken(_)) => {
            let kept = state.entities.name(id).unwrap_or_default();
            shell.entity_ui.notice = Some(format!("{error} The name stays {kept}."));
        }
        Err(error) => shell.entity_ui.notice = Some(error.to_string()),
    }
}

/// Starts typing a new name in the tree.
fn begin_rename(state: &EditorState, shell: &mut Shell, id: EntityId) {
    if let Some(name) = state.entities.name(id) {
        shell.entity_ui.rename = Some((id, name.to_owned()));
        shell.entity_ui.rename_focus = true;
    }
}

/// F2 renames, Delete deletes and Ctrl+D duplicates the selected entity. Not while
/// text is being typed, or a field or a handle is held.
pub fn shortcuts(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    let io = ui.io();
    let Some(id) = selected_entity(state, shell) else {
        return;
    };
    if io.want_text_input() || ui.is_any_item_active() || shell.entity_ui.rename.is_some() {
        return;
    }
    if ui.is_key_pressed_with_repeat(Key::F2, false) {
        begin_rename(state, shell, id);
    } else if ui.is_key_pressed_with_repeat(Key::Delete, false) {
        delete(state, shell, id);
    } else if io.key_ctrl() && ui.is_key_pressed_with_repeat(Key::D, false) {
        duplicate(state, shell, id);
    }
}

/// One row of the tree. A click on the arrow opens or closes the row and does not
/// select it. The token is `Some` while a row with children is open.
fn node<'ui>(
    ui: &'ui Ui,
    selected: SceneItem,
    picked: &mut Option<SceneItem>,
    item: SceneItem,
    name: &str,
    help: &str,
    leaf: bool,
) -> Option<TreeNodeToken<'ui>> {
    let token = ui
        .tree_node_config(name)
        .open_on_arrow(true)
        .span_avail_width(true)
        .frame_padding(true)
        .default_open(true)
        .leaf(leaf)
        .selected(selected == item)
        .push();
    if ui.is_item_clicked() && !ui.is_item_toggled_open() {
        *picked = Some(item);
    }
    if ui.is_item_hovered() {
        ui.tooltip_text(help);
    }
    token
}
