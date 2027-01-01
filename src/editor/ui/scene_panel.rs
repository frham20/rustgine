//! The Scene panel: the elements of the scene in a tree. The one that is
//! selected is what the Properties panel shows. The entities follow the atmosphere
//! and the terrain with its ground and its roads, nested by parent and grouped in folders. Buttons add them, and the
//! menu of the right button adds under a row, copies and deletes. A filter beside the
//! buttons keeps the rows whose names hold what is typed there, and those that hold
//! them.

use super::{
    form::{is_listed, ContextEntry, ContextMenu, Drag, Line, Panel, Picture, Takes, Ui},
    spline_panel, SceneItem, Shell,
};
use crate::{
    camera::Camera as EditorCamera,
    ecs::{
        component::{Camera, Effect, ForceField, Light, Logic, Model},
        id::{EffectId, EntityId, ModelId},
        transform::Transform,
        world::{Error, World, MAX_ENTITIES},
    },
    editor::{tools::pick::pick, EditorState},
    interface::{Sketch, VK_D, VK_DELETE, VK_F2},
    rivers, roads,
};
use glam::{Vec2, Vec3};

/// How far in front of the camera a new entity goes when the middle of the view
/// shows no ground, in metres.
const PLACE_AHEAD_M: f32 = 20.0;
/// How far ahead the ground can be, in heights of the camera over it.
const PLACE_REACH: f32 = 3.0;

/// What the tree and the properties of the entities remember between frames.
#[derive(Default)]
pub struct EntityUi {
    /// The entity whose name is being typed in the tree.
    rename: Option<EntityId>,
    /// Only the names that hold this are listed.
    filter: String,
    /// Why the last change was refused, until the next one.
    pub notice: Option<String>,
    /// What is being typed as a name in the Properties panel.
    pub name_edit: Option<String>,
    /// The entity that was picked in the view and that the tree has not unfolded to yet.
    picked: Option<EntityId>,
}

/// What the tree asked for while it drew; done once it has been drawn, because the
/// tree reads the entities.
#[derive(Default)]
struct Asked {
    select: Option<EntityId>,
    rename: Option<EntityId>,
    /// An entity that was dropped on another or on a folder, or where it goes back to
    /// the top.
    reparent: Option<(EntityId, Option<EntityId>)>,
    /// A name that was typed in a row.
    renamed: Option<(EntityId, String)>,
    /// The name that was being typed is dropped.
    cancelled: bool,
    /// The row whose name is being typed shows.
    typing: bool,
    /// What was chosen in the menu of an entity, or in one that is about none.
    chosen: Option<(Option<EntityId>, usize)>,
}

/// The kinds of entity that the Add menu makes.
#[derive(Clone, Copy)]
enum Kind {
    Entity,
    Camera,
    Light,
    Model,
    Effect,
    ForceField,
}

/// The kinds, with their names and what they are.
const KINDS: [(Kind, (&str, &str)); 6] = [
    (
        Kind::Entity,
        ("Entity", "An entity with a transform and nothing else."),
    ),
    (
        Kind::Camera,
        ("Camera", "A point of view that Play can start from."),
    ),
    (Kind::Light, ("Light", "A point or spot light.")),
    (
        Kind::Model,
        (
            "Model",
            "A model of the library, which its properties choose.",
        ),
    ),
    (
        Kind::Effect,
        (
            "Effect",
            "Particles such as a fire, which its properties choose.",
        ),
    ),
    (
        Kind::ForceField,
        (
            "Force field",
            "Wind, a vortex or a pull that moves the particles around it.",
        ),
    ),
];

/// The choices of the menus of the right button: first the places in `KINDS`, then these.
const NEW_FOLDER: usize = KINDS.len();
const DUPLICATE: usize = NEW_FOLDER + 1;
const DELETE: usize = NEW_FOLDER + 2;

/// The menus of the right button.
struct Menus {
    entity: ContextMenu,
    folder: ContextMenu,
    /// Of the atmosphere, the terrain and the ground: a scene has one of each, which is
    /// neither copied nor deleted.
    fixed: ContextMenu,
    /// Of the empty room under the tree.
    room: ContextMenu,
}

impl Menus {
    fn new(full: bool) -> Self {
        let item = |name, shortcut, enabled, choice| ContextEntry::Item {
            name,
            shortcut,
            enabled,
            choice,
        };
        // A folder goes at the top or in another folder.
        let new = |folders: bool| {
            let kinds = KINDS.iter().enumerate();
            let entries = kinds
                .map(|(index, &(_, (name, _)))| item(name, "", !full, index))
                .chain([
                    ContextEntry::Separator,
                    item("Folder", "", !full && folders, NEW_FOLDER),
                ])
                .collect();
            ContextEntry::Submenu {
                name: "New",
                entries,
            }
        };
        let row = |folders, removable| {
            [
                new(folders),
                ContextEntry::Separator,
                item("Duplicate", "Ctrl+D", removable && !full, DUPLICATE),
                item("Delete", "Del", removable, DELETE),
            ]
            .into()
        };
        Self {
            entity: row(false, true),
            folder: row(true, true),
            fixed: row(true, false),
            room: [new(true)].into(),
        }
    }
}

/// The tree of the scene: the atmosphere, the terrain with its ground, and the
/// entities.
pub fn draw(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    ui.panel(Panel::Scene, || {
        // The tree of another map starts folded.
        if std::mem::take(&mut state.map_opened) {
            ui.close_lines();
        }
        // What was picked in the view has to show. A filter stays as it is.
        if let Some(id) = shell.entity_ui.picked.take() {
            unfold(ui, state, id);
        }
        // The row whose name is being typed has to show.
        if let Some(id) = shell
            .entity_ui
            .rename
            .filter(|&id| state.entities.contains(id))
        {
            reveal(ui, state, shell, id);
        }
        for (path_ui, row) in [(&shell.road_ui, "Roads"), (&shell.river_ui, "Rivers")] {
            if path_ui.is_renaming() {
                shell.entity_ui.filter.clear();
                ui.open_line("Terrain");
                ui.open_line(row);
            }
        }
        buttons(ui, state, shell);
        let filter = ui.filter("##scene_filter", &mut shell.entity_ui.filter);
        if let Some(notice) = &shell.entity_ui.notice {
            ui.text_warning(notice);
        }
        ui.scroll_below();
        let mut asked = Asked::default();
        let menus = Menus::new(state.entities.len() >= MAX_ENTITIES);
        let mut picked = None;
        let mut road_asked = Vec::new();
        let mut river_asked = Vec::new();
        let mut row = |item, depth, name: &str, help: &str, open| {
            let actions = ui.line(
                name,
                Line {
                    depth,
                    name: name.to_owned(),
                    help: help.to_owned(),
                    selected: shell.selection == item,
                    open,
                    // The way back to the top when the tree fills the panel.
                    takes: Takes::Entities,
                    menu: Some(menus.fixed.clone()),
                    ..Default::default()
                },
            );
            if actions.clicked {
                picked = Some(item);
            }
            if let Some(choice) = actions.chosen {
                asked.chosen = Some((None, choice));
            }
            if let Some(Drag::Entity(id)) = actions.dropped {
                asked.reparent = Some((id, None));
            }
        };
        let listed = |name: &str| is_listed(name, &filter);
        if listed("Atmosphere") {
            row(
                SceneItem::Atmosphere,
                0,
                "Atmosphere",
                "The Sun, the air, the clouds and the lens.",
                None,
            );
        }
        // What is found shows, whatever was closed.
        let filtered = !filter.is_empty();
        let open = filtered || ui.is_line_open("Terrain");
        let network = state.map.roads.network();
        let roads_listed = listed("Roads") || network.paths().iter().any(|road| listed(&road.name));
        let rivers = state.map.courses.network();
        let rivers_listed =
            listed("Rivers") || rivers.paths().iter().any(|river| listed(&river.name));
        let terrain_listed = listed("Terrain") || listed("Ground") || rivers_listed || roads_listed;
        if terrain_listed {
            row(
                SceneItem::Terrain,
                0,
                "Terrain",
                "The ground: sculpting, generation and the facts of the map.",
                Some(open),
            );
        }
        if open && listed("Ground") {
            row(
                SceneItem::Ground,
                1,
                "Ground",
                "The layers of the ground: their materials, where they lie, their biomes, and \
                 the brushes that paint them and plant trees.",
                None,
            );
        }
        if open && rivers_listed {
            let open_rivers = (!rivers.is_empty()).then(|| filtered || ui.is_line_open("Rivers"));
            river_asked = spline_panel::rows::<rivers::network::Style>(
                ui,
                state,
                shell,
                open_rivers,
                &filter,
            );
        }
        if open && roads_listed {
            let open_roads = (!network.is_empty()).then(|| filtered || ui.is_line_open("Roads"));
            road_asked =
                spline_panel::rows::<roads::network::Style>(ui, state, shell, open_roads, &filter);
        }
        if let Some(item) = picked.filter(|&item| item != shell.selection) {
            shell.selection = item;
            // A tool belongs to the element whose properties show it.
            state.deselect_tool();
        }
        for asked in river_asked {
            spline_panel::answer::<rivers::network::Style>(ui, state, shell, asked);
        }
        for asked in road_asked {
            spline_panel::answer::<roads::network::Style>(ui, state, shell, asked);
        }
        entities(ui, state, shell, &menus, &filter, asked);
    });
}

/// Add and New folder, above the tree, at the start of the row of the filter.
fn buttons(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    let full = state.entities.len() >= MAX_ENTITIES;
    let added = {
        let _disabled = ui.disabled(full);
        ui.menu_button("Add", &KINDS.map(|(_, (name, help))| (name, help, "")))
    };
    ui.tooltip(if full {
        "A scene has at most 10 000 entities."
    } else {
        "Add an entity where the middle of the view meets the ground."
    });
    if let Some(index) = added {
        add(ui, state, shell, KINDS[index].0, None);
    }
    ui.same_line();
    let folder = {
        let _disabled = ui.disabled(full);
        ui.picture_button("New folder", Picture::NewFolder, false)
    };
    ui.tooltip("New folder. Drag entities onto it to group them; they do not move.");
    if folder {
        add_folder(ui, state, shell, None);
    }
}

/// The entity whose properties are shown, if there is one.
pub fn selected_entity(state: &EditorState, shell: &Shell) -> Option<EntityId> {
    shell
        .entity
        .filter(|&id| shell.selection == SceneItem::Entity && state.entities.contains(id))
}

/// Has the row of an entity show: the filter is cleared and what holds it is opened.
fn reveal(ui: &Ui, state: &EditorState, shell: &mut Shell, id: EntityId) {
    shell.entity_ui.filter.clear();
    unfold(ui, state, id);
}

/// Opens the rows that hold the row of an entity.
fn unfold(ui: &Ui, state: &EditorState, id: EntityId) {
    let mut up = state.entities.parent(id);
    while let Some(parent) = up {
        ui.open_line(parent.bits());
        up = state.entities.parent(parent);
    }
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

/// Selects an entity that was clicked in the view, and has the tree unfold to it.
pub fn select_in_view(state: &mut EditorState, shell: &mut Shell, id: EntityId) {
    select(state, shell, id);
    shell.entity_ui.picked = Some(id);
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

/// Adds an entity that shows a model at `at`, under its name.
pub fn add_model(state: &mut EditorState, shell: &mut Shell, model: ModelId, at: Vec3) {
    let name = state.models.name(model).unwrap_or("Model").to_owned();
    // The new row has to show.
    shell.entity_ui.filter.clear();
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

/// The same for an effect.
pub fn add_effect(state: &mut EditorState, shell: &mut Shell, effect: EffectId, at: Vec3) {
    let name = state.effects.name(effect).unwrap_or("Effect").to_owned();
    shell.entity_ui.filter.clear();
    let world = state.edit_entities();
    match world.spawn(&name, Transform::at(at), None) {
        Ok(id) => {
            world.insert(
                id,
                Effect {
                    effect: Some(effect),
                    ..Default::default()
                },
            );
            select(state, shell, id);
        }
        Err(error) => shell.entity_ui.notice = Some(error.to_string()),
    }
}

/// Adds an entity under `parent`, or at the top of the tree. It goes where its parent is,
/// or in the middle of the view if it has none or is in a folder.
fn add(ui: &Ui, state: &mut EditorState, shell: &mut Shell, kind: Kind, parent: Option<EntityId>) {
    let placed = parent.is_some_and(|parent| !state.entities.is_folder(parent));
    let transform = if placed {
        Transform::IDENTITY
    } else {
        Transform::at(placement(state, &shell.camera))
    };
    let name = match kind {
        Kind::Entity => "Entity",
        Kind::Camera => "Camera",
        Kind::Light => "Light",
        Kind::Model => "Model",
        Kind::Effect => "Effect",
        Kind::ForceField => "Force field",
    };
    let world = state.edit_entities();
    match world.spawn(name, transform, parent) {
        Ok(id) => {
            match kind {
                Kind::Entity => {}
                Kind::Camera => drop(world.insert(id, Camera::default())),
                Kind::Light => drop(world.insert(id, Light::default())),
                Kind::Model => drop(world.insert(id, Model::default())),
                Kind::Effect => drop(world.insert(id, Effect::default())),
                Kind::ForceField => drop(world.insert(id, ForceField::default())),
            }
            select(state, shell, id);
            reveal(ui, state, shell, id);
        }
        Err(error) => shell.entity_ui.notice = Some(error.to_string()),
    }
}

/// Adds a folder in the folder `parent`, or at the top of the tree. Its name is typed at
/// once.
fn add_folder(ui: &Ui, state: &mut EditorState, shell: &mut Shell, parent: Option<EntityId>) {
    match state.edit_entities().spawn_folder(parent) {
        Ok(id) => {
            select(state, shell, id);
            shell.entity_ui.rename = Some(id);
            // Now: a row that the filter keeps out of this frame would lose its rename.
            reveal(ui, state, shell, id);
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

/// The entities, at the top of the tree or under their parent.
fn entities(
    ui: &Ui,
    state: &mut EditorState,
    shell: &mut Shell,
    menus: &Menus,
    filter: &str,
    mut asked: Asked,
) {
    let world = &state.entities;
    let tree = Tree {
        ui,
        world,
        selected: selected_entity(state, shell),
        renaming: shell.entity_ui.rename,
        menus,
        filter,
    };
    tree.rows(&world.roots().collect::<Vec<_>>(), 0, &mut asked);
    let room = Some(menus.room.clone());
    let actions = ui.drop_room("top of the tree", Takes::Entities, room);
    if let Some(Drag::Entity(id)) = actions.dropped {
        asked.reparent = Some((id, None));
    }
    if let Some(choice) = actions.chosen {
        asked.chosen = Some((None, choice));
    }
    // It may be under a row that is closed.
    asked.cancelled |= !asked.typing;
    let chosen = asked.chosen;
    apply(state, shell, asked);
    if let Some((target, choice)) = chosen {
        choose(ui, state, shell, target, choice);
    }
}

/// The rows of the entities.
struct Tree<'a> {
    ui: &'a Ui,
    world: &'a World,
    selected: Option<EntityId>,
    renaming: Option<EntityId>,
    menus: &'a Menus,
    /// Only the names that hold this are listed, if it is not empty.
    filter: &'a str,
}

impl Tree<'_> {
    /// Whether an entity is listed: its name is found, or that of one under it.
    fn listed(&self, id: EntityId) -> bool {
        self.filter.is_empty()
            || is_listed(self.world.name(id).unwrap_or_default(), self.filter)
            || self.world.children(id).any(|child| self.listed(child))
    }

    /// The entities of a level, the folders first, each with its children under it.
    fn rows(&self, siblings: &[EntityId], depth: u16, asked: &mut Asked) {
        let (folders, others): (Vec<_>, Vec<_>) =
            siblings.iter().partition(|&&id| self.world.is_folder(id));
        for id in folders.into_iter().chain(others) {
            if !self.listed(id) {
                continue;
            }
            let children: Vec<_> = self.world.children(id).collect();
            let leaf = children.is_empty();
            // What is found shows, whatever was closed.
            let open = !leaf && (!self.filter.is_empty() || self.ui.is_line_open(id.bits()));
            let name = self.world.name(id).unwrap_or_default();
            let folder = self.world.is_folder(id);
            let actions = self.ui.line(
                id.bits(),
                Line {
                    depth,
                    picture: folder.then_some(if open {
                        Picture::FolderOpen
                    } else {
                        Picture::Folder
                    }),
                    name: name.to_owned(),
                    detail: if folder {
                        children.len().to_string()
                    } else {
                        kinds(self.world, id)
                    },
                    help: format!("{name}\nID {id}"),
                    selected: self.selected == Some(id),
                    open: (!leaf).then_some(open),
                    renaming: self.renaming == Some(id),
                    drag: Some(Drag::Entity(id)),
                    takes: Takes::Entities,
                    menu: Some(if folder {
                        self.menus.folder.clone()
                    } else {
                        self.menus.entity.clone()
                    }),
                    ..Default::default()
                },
            );
            if actions.clicked {
                asked.select = Some(id);
            }
            if let Some(choice) = actions.chosen {
                asked.chosen = Some((Some(id), choice));
            }
            if actions.double_clicked {
                asked.rename = Some(id);
            }
            if let Some(name) = actions.renamed {
                asked.renamed = Some((id, name));
            }
            asked.cancelled |= actions.cancelled;
            asked.typing |= self.renaming == Some(id);
            match actions.dropped {
                Some(Drag::Entity(dropped)) if dropped != id => {
                    asked.reparent = Some((dropped, Some(id)));
                }
                _ => {}
            }
            if open {
                self.rows(&children, depth + 1, asked);
            }
        }
    }
}

/// What the entity has, at the right end of its row.
fn kinds(world: &World, id: EntityId) -> String {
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
    if world.get::<Logic>(id).is_some() {
        kinds.push("Logic");
    }
    if world.get::<Effect>(id).is_some() {
        kinds.push("Effect");
    }
    if world.get::<ForceField>(id).is_some() {
        kinds.push("Force field");
    }
    kinds.join(", ")
}

/// Does what the tree asked for.
fn apply(state: &mut EditorState, shell: &mut Shell, asked: Asked) {
    if let Some(id) = asked.select {
        select(state, shell, id);
    }
    if asked.cancelled || asked.renamed.is_some() {
        shell.entity_ui.rename = None;
    }
    if let Some(id) = asked.rename {
        shell.entity_ui.rename = Some(id);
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

/// Does what was chosen in the menu of the right button on `target`.
fn choose(
    ui: &Ui,
    state: &mut EditorState,
    shell: &mut Shell,
    target: Option<EntityId>,
    choice: usize,
) {
    match (choice, target) {
        (DUPLICATE, Some(id)) => duplicate(state, shell, id),
        (DELETE, Some(id)) => delete(state, shell, id),
        (DUPLICATE | DELETE, None) => {}
        _ => {
            // What is added under a closed row would not show.
            if let Some(id) = target {
                ui.open_line(id.bits());
            }
            if choice == NEW_FOLDER {
                add_folder(ui, state, shell, target);
            } else if let Some(&(kind, _)) = KINDS.get(choice) {
                add(ui, state, shell, kind, target);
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

/// F2 renames, Delete deletes and Ctrl+D duplicates the selected entity. Not while
/// text is being typed, or a field or a handle is held.
pub fn shortcuts(sketch: &Sketch, state: &mut EditorState, shell: &mut Shell) {
    let Some(id) = selected_entity(state, shell) else {
        return;
    };
    if sketch.busy || shell.entity_ui.rename.is_some() {
        return;
    }
    if sketch.is_key_pressed(VK_F2) {
        shell.entity_ui.rename = Some(id);
    } else if sketch.is_key_pressed(VK_DELETE) {
        delete(state, shell, id);
    } else if sketch.input.ctrl() && sketch.is_key_pressed(VK_D) {
        duplicate(state, shell, id);
    }
}
