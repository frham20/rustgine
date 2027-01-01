//! The entities of a scene and what they own.
//!
//! An entity lives in a slot of a vector that is found by its `Handle`, a slot
//! index and the generation of that slot, so that a link to an entity that has
//! been removed never reaches the one that took its place. The public side
//! speaks in `EntityId`s, which are the identity that is saved in files.
//! Siblings keep the order in which they were added: it is the order of the tree
//! in the editor and in the file.
//!
//! A folder is an entity that only groups others: it has no place of its own (its
//! transform stays the identity) and no component, and it is at the top or in
//! another folder, so that what it holds stays where it is in the world.

use super::{
    component::{Camera, Columns, Component},
    id::EntityId,
    transform::Transform,
};
use glam::{Mat4, Quat};
use std::{collections::HashMap, fmt, mem::size_of};

/// The most entities of a scene.
pub const MAX_ENTITIES: usize = 10_000;
/// The longest name, in bytes of UTF-8.
pub const MAX_NAME_BYTES: usize = 128;
/// The most levels of parents and children, so that walking the hierarchy stays
/// shallow.
pub const MAX_DEPTH: usize = 64;
/// The name of an entity that is given none.
pub const DEFAULT_NAME: &str = "Entity";
/// The name of a new folder.
const FOLDER_NAME: &str = "Folder";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Handle {
    index: u32,
    generation: u32,
}

#[derive(Clone, PartialEq)]
struct Entity {
    id: EntityId,
    name: String,
    parent: Option<Handle>,
    children: Vec<Handle>,
    /// Relative to the parent, or to the world without one. The identity for a
    /// folder.
    transform: Transform,
    folder: bool,
}

/// A place for an entity. The generation grows each time the entity leaves, which
/// ends every `Handle` to it.
#[derive(Clone, PartialEq, Default)]
struct Slot {
    generation: u32,
    entity: Option<Entity>,
}

/// Why a change to the scene was refused.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    /// There is no such entity.
    Missing,
    /// The scene has `MAX_ENTITIES` entities.
    Full,
    /// Another entity has the name, which is given here.
    NameTaken(String),
    /// An entity cannot be its own ancestor.
    Cycle,
    /// The identity is already used.
    IdTaken,
    /// The name is empty or too long.
    BadName,
    /// The hierarchy would have more than `MAX_DEPTH` levels.
    TooDeep,
    /// A folder can only be at the top or in another folder.
    FolderUnderEntity,
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => write!(out, "There is no such entity."),
            Self::Full => write!(out, "A scene has at most {MAX_ENTITIES} entities."),
            Self::NameTaken(name) => write!(out, "Another entity is already called {name}."),
            Self::Cycle => write!(
                out,
                "An entity cannot be put under one of its own children."
            ),
            Self::TooDeep => write!(out, "The hierarchy has at most {MAX_DEPTH} levels."),
            Self::FolderUnderEntity => write!(
                out,
                "A folder can only be in another folder, not under an entity."
            ),
            Self::IdTaken => write!(out, "The identity is already used."),
            Self::BadName => write!(
                out,
                "The name is empty or longer than {MAX_NAME_BYTES} bytes."
            ),
        }
    }
}

/// The entities in the order of `World::ids`, and what listing them takes.
#[derive(Default)]
pub struct Walk {
    pub ids: Vec<EntityId>,
    stack: Vec<Handle>,
}

/// The entities of a scene: their hierarchy, their transforms and their
/// components.
#[derive(Clone, Default, PartialEq)]
pub struct World {
    slots: Vec<Slot>,
    /// Indices of the slots that hold no entity.
    free: Vec<u32>,
    /// The entities without a parent, in order.
    roots: Vec<Handle>,
    by_id: HashMap<EntityId, Handle>,
    /// Lowercase name to entity: names are told apart without regard to case.
    by_name: HashMap<String, Handle>,
    columns: Columns,
}

/// `name` as an entity may be called: without control characters or the spaces
/// around it, never empty, and at most `MAX_NAME_BYTES` long.
pub fn clean_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name = name.trim();
    fit(if name.is_empty() { DEFAULT_NAME } else { name }, "")
}

/// `stem` and `suffix` together, with the stem cut short if they are too long.
fn fit(stem: &str, suffix: &str) -> String {
    let room = MAX_NAME_BYTES - suffix.len();
    let mut end = stem.len().min(room);
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{suffix}", stem[..end].trim_end())
}

/// `Campfire 2` is `Campfire`: what a number after a space is counted from.
fn stem(name: &str) -> &str {
    match name.rsplit_once(' ') {
        Some((stem, number))
            if !stem.is_empty()
                && !number.is_empty()
                && number.bytes().all(|b| b.is_ascii_digit()) =>
        {
            stem
        }
        _ => name,
    }
}

impl World {
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    pub fn contains(&self, id: EntityId) -> bool {
        self.by_id.contains_key(&id)
    }

    /// A rough size in bytes, for the memory that undo may use.
    pub fn bytes(&self) -> usize {
        self.slots.len() * size_of::<Slot>()
            + self
                .by_id
                .values()
                .filter_map(|&h| self.entity(h))
                .map(|e| e.name.len() * 2)
                .sum::<usize>()
    }

    fn entity(&self, handle: Handle) -> Option<&Entity> {
        let slot = self.slots.get(handle.index as usize)?;
        slot.entity
            .as_ref()
            .filter(|_| slot.generation == handle.generation)
    }

    fn entity_mut(&mut self, handle: Handle) -> Option<&mut Entity> {
        let slot = self.slots.get_mut(handle.index as usize)?;
        slot.entity
            .as_mut()
            .filter(|_| slot.generation == handle.generation)
    }

    fn handle(&self, id: EntityId) -> Option<Handle> {
        self.by_id.get(&id).copied()
    }

    fn lookup(&self, id: EntityId) -> Option<&Entity> {
        self.entity(self.handle(id)?)
    }

    /// The list that holds the entity's siblings, itself included.
    fn siblings_mut(&mut self, parent: Option<Handle>) -> &mut Vec<Handle> {
        match parent {
            None => &mut self.roots,
            Some(parent) => {
                &mut self
                    .entity_mut(parent)
                    .expect("a parent link points at a live entity")
                    .children
            }
        }
    }

    // ---- Creating and removing ----

    /// Makes an entity named `name`, or the first free name that starts like it,
    /// last among the children of `parent` (`None` for the top). `transform` is
    /// relative to the parent.
    pub fn spawn(
        &mut self,
        name: &str,
        transform: Transform,
        parent: Option<EntityId>,
    ) -> Result<EntityId, Error> {
        if self.len() >= MAX_ENTITIES {
            return Err(Error::Full);
        }
        let parent = parent
            .map(|id| self.handle(id).ok_or(Error::Missing))
            .transpose()?;
        if parent.is_some_and(|parent| self.depth(parent) + 1 >= MAX_DEPTH) {
            return Err(Error::TooDeep);
        }
        let name = self.unique_name(name);
        let id = self.new_id();
        self.add(id, name, transform.sanitized(), parent, None);
        Ok(id)
    }

    /// Makes an empty folder with the first free name, last among the children of the
    /// folder `parent` (`None` for the top).
    pub fn spawn_folder(&mut self, parent: Option<EntityId>) -> Result<EntityId, Error> {
        if parent.is_some_and(|parent| !self.is_folder(parent)) {
            return Err(Error::FolderUnderEntity);
        }
        let id = self.spawn(FOLDER_NAME, Transform::IDENTITY, parent)?;
        self.make_folder(id)?;
        Ok(id)
    }

    /// Turns an entity that has just been made, and has no component, into a folder.
    pub fn make_folder(&mut self, id: EntityId) -> Result<(), Error> {
        if self
            .parent(id)
            .is_some_and(|parent| !self.is_folder(parent))
        {
            return Err(Error::FolderUnderEntity);
        }
        let handle = self.handle(id).ok_or(Error::Missing)?;
        let entity = self.entity_mut(handle).ok_or(Error::Missing)?;
        entity.folder = true;
        entity.transform = Transform::IDENTITY;
        Ok(())
    }

    pub fn is_folder(&self, id: EntityId) -> bool {
        self.lookup(id).is_some_and(|entity| entity.folder)
    }

    /// Puts back an entity as a file kept it: with its identity and its name, as
    /// they are. The parent has to be there already.
    pub fn restore(
        &mut self,
        id: EntityId,
        name: &str,
        transform: Transform,
        parent: Option<EntityId>,
    ) -> Result<(), Error> {
        if self.len() >= MAX_ENTITIES {
            return Err(Error::Full);
        }
        if self.contains(id) {
            return Err(Error::IdTaken);
        }
        if name.is_empty() || name.len() > MAX_NAME_BYTES {
            return Err(Error::BadName);
        }
        if let Some(other) = self.find(name) {
            return Err(Error::NameTaken(
                self.name(other).unwrap_or_default().to_owned(),
            ));
        }
        let parent = parent
            .map(|id| self.handle(id).ok_or(Error::Missing))
            .transpose()?;
        if parent.is_some_and(|parent| self.depth(parent) + 1 >= MAX_DEPTH) {
            return Err(Error::TooDeep);
        }
        self.add(id, name.to_owned(), transform.sanitized(), parent, None);
        Ok(())
    }

    /// An identity that no entity has.
    fn new_id(&self) -> EntityId {
        loop {
            let id = EntityId::random();
            if !self.contains(id) {
                return id;
            }
        }
    }

    /// Stores a new entity, after `after` among its siblings if that is one of
    /// them and last otherwise. The caller has checked that it may.
    fn add(
        &mut self,
        id: EntityId,
        name: String,
        transform: Transform,
        parent: Option<Handle>,
        after: Option<Handle>,
    ) -> Handle {
        let index = self.free.pop().unwrap_or_else(|| {
            self.slots.push(Slot::default());
            (self.slots.len() - 1) as u32
        });
        let slot = &mut self.slots[index as usize];
        let handle = Handle {
            index,
            generation: slot.generation,
        };
        self.by_name.insert(name.to_lowercase(), handle);
        self.by_id.insert(id, handle);
        slot.entity = Some(Entity {
            id,
            name,
            parent,
            children: Vec::new(),
            transform,
            folder: false,
        });
        let siblings = self.siblings_mut(parent);
        match after.and_then(|after| siblings.iter().position(|&h| h == after)) {
            Some(at) => siblings.insert(at + 1, handle),
            None => siblings.push(handle),
        }
        handle
    }

    /// Removes the entity and everything under it. Returns how many entities went.
    pub fn remove(&mut self, id: EntityId) -> usize {
        let Some(handle) = self.handle(id) else {
            return 0;
        };
        let doomed = self.subtree(handle);
        // Children first, so that each one still finds its parent's list.
        for &handle in doomed.iter().rev() {
            self.remove_one(handle);
        }
        doomed.len()
    }

    fn remove_one(&mut self, handle: Handle) {
        let Some(entity) = self.entity(handle) else {
            return;
        };
        let (id, key, parent) = (entity.id, entity.name.to_lowercase(), entity.parent);
        self.siblings_mut(parent).retain(|&h| h != handle);
        self.by_id.remove(&id);
        self.by_name.remove(&key);
        let index = handle.index as usize;
        let Columns {
            cameras,
            lights,
            models,
            logics,
            effects,
            force_fields,
        } = &mut self.columns;
        force_fields.set(index, None);
        effects.set(index, None);
        cameras.set(index, None);
        lights.set(index, None);
        models.set(index, None);
        logics.set(index, None);
        let slot = &mut self.slots[index];
        slot.entity = None;
        slot.generation = slot.generation.wrapping_add(1);
        self.free.push(handle.index);
    }

    /// Copies the entity, with everything under it and its components, as the
    /// next sibling of the original. Every copy has an identity of its own and the
    /// first free name that starts like the original's. Returns the new entity.
    pub fn duplicate(&mut self, id: EntityId) -> Result<EntityId, Error> {
        let original = self.handle(id).ok_or(Error::Missing)?;
        let subtree = self.subtree(original);
        if self.len() + subtree.len() > MAX_ENTITIES {
            return Err(Error::Full);
        }
        // The copy is at the same level as the original, so it is no deeper.
        let mut copies: HashMap<Handle, Handle> = HashMap::new();
        for &handle in &subtree {
            let Some(entity) = self.entity(handle) else {
                continue;
            };
            let (name, transform, parent) = (entity.name.clone(), entity.transform, entity.parent);
            let folder = entity.folder;
            let name = self.unique_name(&name);
            let new_id = self.new_id();
            let copy = if handle == original {
                self.add(new_id, name, transform, parent, Some(original))
            } else {
                let parent = parent.and_then(|parent| copies.get(&parent).copied());
                self.add(new_id, name, transform, parent, None)
            };
            if let Some(copy) = self.entity_mut(copy) {
                copy.folder = folder;
            }
            copies.insert(handle, copy);
            let Columns {
                cameras,
                lights,
                models,
                logics,
                effects,
                force_fields,
            } = &mut self.columns;
            let (from, to) = (handle.index as usize, copy.index as usize);
            // A copy of the camera that plays does not play.
            let camera = cameras.get(from).map(|camera| Camera {
                play_from_here: false,
                ..*camera
            });
            let light = lights.get(from).copied();
            let model = models.get(from).copied();
            let logic = logics.get(from).cloned();
            cameras.set(to, camera);
            lights.set(to, light);
            models.set(to, model);
            logics.set(to, logic);
            let effect = effects.get(from).copied();
            effects.set(to, effect);
            let field = force_fields.get(from).copied();
            force_fields.set(to, field);
        }
        self.entity(copies[&original])
            .map(|entity| entity.id)
            .ok_or(Error::Missing)
    }

    // ---- Names ----

    pub fn name(&self, id: EntityId) -> Option<&str> {
        self.lookup(id).map(|entity| entity.name.as_str())
    }

    /// The entity that has this name, whatever its case.
    pub fn find(&self, name: &str) -> Option<EntityId> {
        self.entity(*self.by_name.get(&name.to_lowercase())?)
            .map(|entity| entity.id)
    }

    /// `name` if no entity has it, and else the first of `name 2`, `name 3`... that
    /// is free. A number that ends `name` already is replaced, so a copy of
    /// `Campfire 2` is `Campfire 3`.
    pub fn unique_name(&self, name: &str) -> String {
        let name = clean_name(name);
        if self.find(&name).is_none() {
            return name;
        }
        let stem = stem(&name);
        (2..)
            .map(|number| fit(stem, &format!(" {number}")))
            .find(|candidate| self.find(candidate).is_none())
            .expect("a scene has fewer entities than numbers")
    }

    /// Calls the entity `name` (cleaned, and `Entity` if empty). A name that
    /// another entity has, in any case, is refused and the old name stays.
    pub fn rename(&mut self, id: EntityId, name: &str) -> Result<(), Error> {
        let handle = self.handle(id).ok_or(Error::Missing)?;
        let name = clean_name(name);
        let key = name.to_lowercase();
        if let Some(other) = self.by_name.get(&key).filter(|&&other| other != handle) {
            let taken = self.entity(*other).map(|entity| entity.name.clone());
            return Err(Error::NameTaken(taken.unwrap_or_default()));
        }
        let entity = self.entity_mut(handle).ok_or(Error::Missing)?;
        let old = std::mem::replace(&mut entity.name, name).to_lowercase();
        self.by_name.remove(&old);
        self.by_name.insert(key, handle);
        Ok(())
    }

    // ---- Hierarchy ----

    pub fn parent(&self, id: EntityId) -> Option<EntityId> {
        let parent = self.lookup(id)?.parent?;
        self.entity(parent).map(|entity| entity.id)
    }

    /// The entities without a parent, in order.
    pub fn roots(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.roots
            .iter()
            .filter_map(|&h| self.entity(h))
            .map(|entity| entity.id)
    }

    /// The children of an entity, in order.
    pub fn children(&self, id: EntityId) -> impl Iterator<Item = EntityId> + '_ {
        let children = self
            .lookup(id)
            .map_or(&[][..], |entity| &entity.children[..]);
        children
            .iter()
            .filter_map(|&h| self.entity(h))
            .map(|entity| entity.id)
    }

    /// Every entity, each one after its parent: the order of the tree and of the
    /// file.
    pub fn ids(&self) -> Vec<EntityId> {
        let mut walk = Walk {
            ids: Vec::with_capacity(self.len()),
            stack: Vec::new(),
        };
        self.walk(&mut walk);
        walk.ids
    }

    /// The same into `walk.ids`, for what runs at each frame: its lists keep their room.
    pub fn walk(&self, walk: &mut Walk) {
        let Walk { ids, stack } = walk;
        ids.clear();
        stack.clear();
        stack.extend(self.roots.iter().rev());
        while let Some(handle) = stack.pop() {
            if let Some(entity) = self.entity(handle) {
                ids.push(entity.id);
                stack.extend(entity.children.iter().rev());
            }
        }
    }

    /// The entity and all that is under it, each one after its parent.
    fn subtree(&self, handle: Handle) -> Vec<Handle> {
        let mut order = Vec::new();
        let mut stack = vec![handle];
        while let Some(handle) = stack.pop() {
            if let Some(entity) = self.entity(handle) {
                order.push(handle);
                stack.extend(entity.children.iter().rev());
            }
        }
        order
    }

    /// How many parents the entity has above it.
    fn depth(&self, handle: Handle) -> usize {
        std::iter::successors(self.entity(handle).and_then(|e| e.parent), |&up| {
            self.entity(up).and_then(|entity| entity.parent)
        })
        .count()
    }

    /// How many levels there are under the entity.
    fn height(&self, handle: Handle) -> usize {
        let mut deepest = 0;
        let mut stack = vec![(handle, 0)];
        while let Some((handle, level)) = stack.pop() {
            deepest = deepest.max(level);
            if let Some(entity) = self.entity(handle) {
                stack.extend(entity.children.iter().map(|&child| (child, level + 1)));
            }
        }
        deepest
    }

    /// Puts the entity last among the children of `parent` (`None` for the top),
    /// and changes its transform so that it stays where it is in the world.
    pub fn set_parent(&mut self, id: EntityId, parent: Option<EntityId>) -> Result<(), Error> {
        let handle = self.handle(id).ok_or(Error::Missing)?;
        let parent = parent
            .map(|id| self.handle(id).ok_or(Error::Missing))
            .transpose()?;
        let old = self.entity(handle).ok_or(Error::Missing)?.parent;
        if old == parent {
            return Ok(());
        }
        if let Some(parent) = parent {
            let folder = |handle| self.entity(handle).is_some_and(|entity| entity.folder);
            if folder(handle) && !folder(parent) {
                return Err(Error::FolderUnderEntity);
            }
            let mut up = Some(parent);
            while let Some(above) = up {
                if above == handle {
                    return Err(Error::Cycle);
                }
                up = self.entity(above).and_then(|entity| entity.parent);
            }
            if self.depth(parent) + 1 + self.height(handle) >= MAX_DEPTH {
                return Err(Error::TooDeep);
            }
        }
        let (from, to) = (self.matrix(old), self.matrix(parent));
        self.siblings_mut(old).retain(|&h| h != handle);
        self.siblings_mut(parent).push(handle);
        let entity = self.entity_mut(handle).ok_or(Error::Missing)?;
        entity.parent = parent;
        // In and out of a folder nothing changes, not even by a rounding.
        if from != to {
            let local = to.inverse() * from * entity.transform.matrix();
            entity.transform = Transform::from_matrix(local);
        }
        Ok(())
    }

    // ---- Transforms ----

    /// The transform relative to the parent.
    pub fn transform(&self, id: EntityId) -> Option<Transform> {
        self.lookup(id).map(|entity| entity.transform)
    }

    /// A folder has none to set.
    pub fn set_transform(&mut self, id: EntityId, transform: Transform) {
        if let Some(entity) = self.handle(id).and_then(|h| self.entity_mut(h)) {
            if !entity.folder {
                entity.transform = transform.sanitized();
            }
        }
    }

    /// From the entity's own space to the world: the transforms of the entity and
    /// of its parents, outermost first. The identity for `None`.
    fn matrix(&self, handle: Option<Handle>) -> Mat4 {
        let mut matrix = Mat4::IDENTITY;
        let mut up = handle;
        while let Some(handle) = up {
            let Some(entity) = self.entity(handle) else {
                break;
            };
            matrix = entity.transform.matrix() * matrix;
            up = entity.parent;
        }
        matrix
    }

    /// From the entity's space to the world.
    pub fn world_matrix(&self, id: EntityId) -> Option<Mat4> {
        Some(self.matrix(Some(self.handle(id)?)))
    }

    /// From the space of the entity's parent to the world: the identity for an
    /// entity without a parent.
    pub fn parent_matrix(&self, id: EntityId) -> Option<Mat4> {
        Some(self.matrix(self.lookup(id)?.parent))
    }

    /// The way the entity is turned in the world: its rotation and those of its
    /// parents.
    pub fn world_rotation(&self, id: EntityId) -> Option<Quat> {
        let mut rotation = Quat::IDENTITY;
        let mut up = self.handle(id);
        while let Some(entity) = up.and_then(|handle| self.entity(handle)) {
            rotation = entity.transform.rotation * rotation;
            up = entity.parent;
        }
        Some(rotation)
    }

    // ---- Components ----

    /// The camera that Play starts from, if one has the flag.
    pub fn play_camera(&self) -> Option<EntityId> {
        self.ids().into_iter().find(|&id| {
            self.get::<Camera>(id)
                .is_some_and(|camera| camera.play_from_here)
        })
    }

    pub fn get<C: Component>(&self, id: EntityId) -> Option<C> {
        let handle = self.handle(id)?;
        C::column(&self.columns).get(handle.index as usize).cloned()
    }

    /// Gives the entity the component, in place of one of its kind that it has.
    /// Returns whether the entity exists.
    pub fn insert<C: Component>(&mut self, id: EntityId, component: C) -> bool {
        let Some(handle) = self.handle(id) else {
            return false;
        };
        let index = handle.index as usize;
        C::column_mut(&mut self.columns).set(index, Some(component.clamped()));
        C::stored(&mut self.columns, index);
        true
    }

    /// The entities that have a component of this kind, with it.
    pub fn components<'a, C: Component + 'a>(&'a self) -> impl Iterator<Item = (EntityId, C)> + 'a {
        let column = C::column(&self.columns);
        column.indices().filter_map(|index| {
            let entity = self.slots.get(index)?.entity.as_ref()?;
            Some((entity.id, column.get(index)?.clone()))
        })
    }

    /// Takes the component away. Returns whether the entity had it.
    pub fn remove_component<C: Component>(&mut self, id: EntityId) -> bool {
        let Some(handle) = self.handle(id) else {
            return false;
        };
        let column = C::column_mut(&mut self.columns);
        let had = column.get(handle.index as usize).is_some();
        column.set(handle.index as usize, None);
        had
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    /// No two entities share an identity or a name, in any case, and an entity
    /// cannot become its own ancestor.
    #[test]
    fn identities_and_names_are_unique_and_the_hierarchy_has_no_cycle() {
        let mut world = World::default();
        let ids: Vec<EntityId> = (0..200)
            .map(|_| world.spawn("Campfire", Transform::IDENTITY, None).unwrap())
            .collect();
        let distinct: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(distinct.len(), ids.len());
        assert_eq!(world.name(ids[0]), Some("Campfire"));
        assert_eq!(world.name(ids[1]), Some("Campfire 2"));
        assert_eq!(world.name(ids[199]), Some("Campfire 200"));
        assert_eq!(
            world.rename(ids[1], "CAMPFIRE"),
            Err(Error::NameTaken("Campfire".into()))
        );
        assert_eq!(world.name(ids[1]), Some("Campfire 2"));
        assert!(world.rename(ids[0], "campfire").is_ok());
        assert!(world.rename(ids[0], "  ").is_ok());
        assert_eq!(world.name(ids[0]), Some("Entity"));

        let (a, b) = (ids[0], ids[1]);
        world.set_parent(b, Some(a)).unwrap();
        assert_eq!(world.set_parent(a, Some(b)), Err(Error::Cycle));
        assert_eq!(world.set_parent(a, Some(a)), Err(Error::Cycle));
        assert_eq!(world.parent(b), Some(a));
    }

    /// A parent carries its children, a reparented entity stays where it is, a
    /// copy has new identities and names, and one camera at most plays.
    #[test]
    fn subtrees_move_copy_and_go_together() {
        let mut world = World::default();
        let root = world
            .spawn("Rig", Transform::at(Vec3::new(10.0, 0.0, 0.0)), None)
            .unwrap();
        let child = world
            .spawn("Eye", Transform::at(Vec3::new(0.0, 2.0, 0.0)), Some(root))
            .unwrap();
        assert!(world.insert(
            child,
            Camera {
                play_from_here: true,
                ..Camera::default()
            }
        ));
        let at = |world: &World, id| world.world_matrix(id).unwrap().w_axis.truncate();
        assert!(at(&world, child).abs_diff_eq(Vec3::new(10.0, 2.0, 0.0), 1e-4));

        let other = world
            .spawn("Other", Transform::at(Vec3::new(-5.0, 0.0, 3.0)), None)
            .unwrap();
        world.set_parent(child, Some(other)).unwrap();
        assert!(at(&world, child).abs_diff_eq(Vec3::new(10.0, 2.0, 0.0), 1e-4));
        world.set_parent(child, Some(root)).unwrap();

        let copy = world.duplicate(root).unwrap();
        assert_eq!(world.len(), 5);
        assert_eq!(world.name(copy), Some("Rig 2"));
        let copied_eye = world.children(copy).next().unwrap();
        assert_eq!(world.name(copied_eye), Some("Eye 2"));
        assert_ne!(copied_eye, child);
        assert!(world.get::<Camera>(child).unwrap().play_from_here);
        assert!(world
            .get::<Camera>(copied_eye)
            .is_some_and(|camera| !camera.play_from_here));
        world.insert(
            copied_eye,
            Camera {
                play_from_here: true,
                ..Camera::default()
            },
        );
        assert!(world.get::<Camera>(copied_eye).unwrap().play_from_here);
        assert!(!world.get::<Camera>(child).unwrap().play_from_here);

        assert_eq!(world.remove(root), 2);
        assert!(!world.contains(child));
        assert_eq!(world.len(), 3);
    }

    /// What goes in and out of folders does not move, and a folder is never under
    /// an entity.
    #[test]
    fn folders_group_without_moving() {
        let mut world = World::default();
        let turned = Transform {
            rotation: Quat::from_rotation_y(0.7),
            scale: Vec3::new(1.0, 2.0, 0.3),
            ..Transform::at(Vec3::new(7.0, 1.0, -3.0))
        };
        let lamp = world.spawn("Lamp", turned, None).unwrap();
        let (outer, inner) = (
            world.spawn_folder(None).unwrap(),
            world.spawn_folder(None).unwrap(),
        );
        assert_eq!(world.name(inner), Some("Folder 2"));
        world.set_parent(inner, Some(outer)).unwrap();
        world.set_parent(lamp, Some(inner)).unwrap();
        world.set_transform(outer, turned);
        assert_eq!(world.transform(lamp), Some(turned));
        assert_eq!(world.world_matrix(lamp), Some(turned.matrix()));
        assert_eq!(world.world_matrix(outer), Some(Mat4::IDENTITY));
        assert_eq!(
            world.set_parent(outer, Some(lamp)),
            Err(Error::FolderUnderEntity)
        );
        assert_eq!(world.set_parent(outer, Some(inner)), Err(Error::Cycle));
        let copy = world.duplicate(outer).unwrap();
        assert!(world.is_folder(copy) && world.len() == 6);
        world.set_parent(lamp, None).unwrap();
        assert_eq!(world.transform(lamp), Some(turned));
    }
}
