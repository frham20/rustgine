//! The materials and textures that the import of a model adds to the library, and what
//! becomes of those whose names it has already: the asset of the library is used, or a
//! new one is added under the name of the model and that one. The materials that a model
//! keeps when its file is read again take the pictures of it that changed (`refresh`).

use super::{
    file_name::{fit_name, same_name},
    material_library,
};
use crate::{
    ecs::id::{MaterialId, TextureId},
    materials::{Pbr, SLOTS},
    models::{
        file::checksum,
        model::{Material, Model},
        picture,
        settings::Pictures,
    },
    textures::Texture,
};
use std::{
    collections::HashSet,
    sync::mpsc::{self, Sender},
};

/// The name of a material that the file of its model names with nothing that can be one.
const NEW_NAME: &str = "Material";

/// What an import that was called off answers with.
pub const CALLED_OFF: &str = "The import was called off.";

/// A material of a model that is to be in the library, before it is there.
pub struct Planned {
    name: String,
    /// Its maps name the textures below by their places, from 1.
    material: Pbr,
    /// Each with the name that it would have.
    textures: Vec<(String, Texture)>,
}

impl Planned {
    /// What the library is to hold of a material of `model`, under its name, or under
    /// `model_name` if the file does not name it.
    pub fn of(material: &Material, model: &Model, model_name: &str) -> Result<Self, String> {
        let called = if material.name == Material::default().name {
            model_name
        } else {
            &material.name
        };
        let name = fit_name(called, NEW_NAME);
        let mut textures = Vec::new();
        let material =
            Pbr::from_model(material, &model.pictures, &model.source, |slot, texture| {
                let called = fit_name(&format!("{name} {}", slot.suffix()), NEW_NAME);
                textures.push((called, texture));
                TextureId::from_bits(textures.len() as u64)
                    .ok_or_else(|| "There is no place.".into())
            })?;
        Ok(Self {
            name,
            material,
            textures,
        })
    }

    /// What the file holds for each slot. A picture that is white all over says
    /// nothing: it stands for one that could not be read.
    pub fn pictures(&self) -> Pictures {
        self.material.maps.map(|map| {
            let (_, texture) = self.texture(map?.texture)?;
            (!is_blank(texture)).then(|| checksum(&texture.picture))
        })
    }

    /// The texture that a map of `material` stands for.
    fn texture(&self, place: TextureId) -> Option<&(String, Texture)> {
        self.textures.get((place.bits() as usize).checked_sub(1)?)
    }
}

fn is_blank(texture: &Texture) -> bool {
    picture::decode(&texture.picture).is_ok_and(|picture| {
        let texels = picture.rgba.as_chunks::<4>().0;
        texels.iter().all(|texel| texel[..3] == [255; 3])
    })
}

/// A material of the library that a model keeps as its file is read again.
pub struct Kept<'a> {
    pub id: MaterialId,
    /// What the file holds for it now.
    pub planned: &'a Planned,
    /// What it held when it was last read, if the model says.
    pub before: Pictures,
}

/// A slot of a kept material whose texture is to take the picture of the file.
struct Change {
    /// The place of the material among the kept ones.
    at: usize,
    slot: usize,
    texture: TextureId,
    /// What the texture is to hold: its settings, with the picture of the file.
    new: Texture,
    /// What a texture of its own would be called.
    name: String,
}

/// Has the kept materials of a model wear the pictures of its file that changed, and
/// returns what they are then, in the order of `kept`, with what to say of it. Their
/// numbers stay. A texture is written over only where it still holds what the file gave
/// it before; one that was changed or chosen since stays. Without that record, the texture
/// must have come from a file of one of `file_names`. A material that another model wears,
/// one of `others`, is left to it: this model gets a copy that wears the new pictures.
pub fn refresh(
    kept: &[Kept],
    model_name: &str,
    file_names: &[String],
    others: &HashSet<MaterialId>,
    deposit: &mut material_library::Deposit,
) -> Result<(Vec<MaterialId>, Vec<String>), String> {
    let mut changes = Vec::new();
    for (at, kept_one) in kept.iter().enumerate() {
        let Some(material) = deposit.load(kept_one.id) else {
            continue;
        };
        let pictures = kept_one.planned.pictures();
        for slot in 0..SLOTS.len() {
            let (Some(old), Some(file), Some(picture)) = (
                material.maps[slot],
                kept_one.planned.material.maps[slot],
                pictures[slot],
            ) else {
                continue;
            };
            let Some((name, from_file)) = kept_one.planned.texture(file.texture) else {
                continue;
            };
            // A picture that the text of a texture names is a file of the user's.
            let Some((held, false)) = deposit.textures.held(old.texture) else {
                continue;
            };
            let held_picture = checksum(&held.picture);
            let untouched = match kept_one.before[slot] {
                Some(before) => held_picture == before,
                None => file_names
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(&held.source)),
            };
            if held_picture == picture || !untouched {
                continue;
            }
            let mut new = held;
            new.set_kind(from_file.kind);
            new.source = from_file.source.clone();
            new.size = from_file.size;
            new.has_alpha = from_file.has_alpha;
            new.picture = from_file.picture.clone();
            changes.push(Change {
                at,
                slot,
                texture: old.texture,
                new,
                name: name.clone(),
            });
        }
    }

    let is_shared = |id| others.contains(&id) || kept.iter().filter(|k| k.id == id).count() > 1;
    // A texture is written over if all that wear it are to have the same new picture.
    let in_place: HashSet<TextureId> = changes
        .iter()
        .filter(|change| {
            let texture = change.texture;
            let takes_it = |id: MaterialId, slot: usize| {
                !is_shared(id)
                    && changes.iter().any(|other| {
                        kept[other.at].id == id
                            && other.slot == slot
                            && other.texture == texture
                            && other.new.picture == change.new.picture
                    })
            };
            deposit.wearers(texture).into_iter().all(|id| {
                deposit.load(id).is_some_and(|material| {
                    let mut maps = material.maps.iter().enumerate();
                    maps.all(|(slot, map)| {
                        map.is_none_or(|map| map.texture != texture) || takes_it(id, slot)
                    })
                })
            })
        })
        .map(|change| change.texture)
        .collect();

    let mut ids: Vec<MaterialId> = kept.iter().map(|kept| kept.id).collect();
    let mut remarks = Vec::new();
    let mut written = HashSet::new();
    for (at, kept_one) in kept.iter().enumerate() {
        let mut own = changes.iter().filter(|change| change.at == at).peekable();
        if own.peek().is_none() {
            continue;
        }
        let mut material = deposit.load(kept_one.id).ok_or("A material is missing.")?;
        let name = deposit.name(kept_one.id).unwrap_or_default();
        let shared = is_shared(kept_one.id);
        for change in own {
            if !shared && in_place.contains(&change.texture) {
                if written.insert(change.texture) {
                    deposit.textures.replace(change.texture, &change.new)?;
                    let texture = deposit.textures.name(change.texture).unwrap_or_default();
                    remarks.push(format!("The texture {texture} takes its new picture."));
                }
            } else if let Some(map) = &mut material.maps[change.slot] {
                let called = prefixed(model_name, &change.name);
                map.texture = deposit.textures.add_own(&called, &change.new)?;
            }
        }
        if shared {
            let called = prefixed(model_name, &name);
            ids[at] = deposit.add_own(&called, &material)?;
            let new = deposit.name(ids[at]).unwrap_or_default();
            remarks.push(format!(
                "Another model wears the material {name}: this one takes its new pictures \
                 as {new}."
            ));
        } else {
            deposit.replace(kept_one.id, &material)?;
        }
    }
    Ok((ids, remarks))
}

/// The asset of the library that has the name of one that an import would add.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Existing {
    Material(MaterialId),
    Texture(TextureId),
}

/// A name that the import and the library both have.
#[derive(Debug)]
pub struct Conflict {
    pub existing: Existing,
    /// The name of the asset of the library.
    pub name: String,
    /// What a new one would be called, with a number if that is taken too.
    pub new_name: String,
    /// Whether the asset of the library holds what the import would.
    pub same: bool,
    /// Whether it is used, in place of a new one.
    pub reuse: bool,
    /// For a texture, the materials that wear it: the place of each among the
    /// conflicts, `None` for one that has no conflict.
    worn_by: Vec<Option<usize>>,
}

impl Conflict {
    /// Whether the choice matters: the textures of a material that is taken from the
    /// library are not imported.
    pub fn is_needed(&self, all: &[Conflict]) -> bool {
        let taken = |at: &Option<usize>| at.and_then(|at| all.get(at)).is_some_and(|m| m.reuse);
        matches!(self.existing, Existing::Material(_)) || !self.worn_by.iter().all(taken)
    }
}

/// What a new asset is called: the name of the model and its own, or its own alone if
/// that starts with the one of the model already.
fn prefixed(model: &str, name: &str) -> String {
    let lower = name.to_lowercase();
    let starts = lower
        .strip_prefix(&model.to_lowercase())
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
    if starts {
        name.to_owned()
    } else {
        format!("{model} {name}")
    }
}

/// The names of `planned` that the library has, the materials first. What holds the same
/// is to be used, the rest to be added.
fn conflicts(
    planned: &[&Planned],
    model_name: &str,
    deposit: &mut material_library::Deposit,
) -> Vec<Conflict> {
    let new_name = |name: &str, free: &dyn Fn(&str) -> String| {
        let new = prefixed(model_name, name);
        // Its own name is taken: it gets a number.
        if same_name(&new, name) {
            free(&new)
        } else {
            new
        }
    };
    let mut materials: Vec<Conflict> = Vec::new();
    let mut textures: Vec<Conflict> = Vec::new();
    for planned in planned {
        let mut at = None;
        if let Some(id) = deposit.named(&planned.name) {
            let same = holds_the_same(planned, id, deposit);
            let existing = Existing::Material(id);
            at = materials.iter().position(|c| c.existing == existing);
            match at {
                Some(at) => materials[at].same &= same,
                None => {
                    at = Some(materials.len());
                    materials.push(Conflict {
                        existing,
                        name: deposit.name(id).unwrap_or_default(),
                        new_name: new_name(&planned.name, &|name| deposit.free_name(name)),
                        same,
                        reuse: same,
                        worn_by: Vec::new(),
                    });
                }
            }
        }
        for (name, texture) in &planned.textures {
            let Some(id) = deposit.textures.named(name) else {
                continue;
            };
            let same = deposit.textures.content_of(id) == Some(texture.content());
            let existing = Existing::Texture(id);
            match textures.iter_mut().find(|c| c.existing == existing) {
                Some(conflict) => {
                    conflict.same &= same;
                    conflict.reuse &= same;
                    conflict.worn_by.push(at);
                }
                None => textures.push(Conflict {
                    existing,
                    name: deposit.textures.name(id).unwrap_or_default(),
                    new_name: new_name(name, &|name| deposit.textures.free_name(name)),
                    same,
                    reuse: same,
                    worn_by: vec![at],
                }),
            }
        }
    }
    for material in &mut materials {
        material.reuse = material.same;
    }
    materials.extend(textures);
    materials
}

/// Whether the material `id` of the library has the numbers of `planned`, and textures
/// that hold what its own would.
fn holds_the_same(
    planned: &Planned,
    id: MaterialId,
    deposit: &mut material_library::Deposit,
) -> bool {
    let Some(old) = deposit.load(id) else {
        return false;
    };
    let mut shared = planned.material.clone();
    for (map, old) in shared.maps.iter_mut().zip(old.maps) {
        if let (Some(map), Some(old)) = (map, old) {
            let content = planned.texture(map.texture).map(|(_, t)| t.content());
            if content.is_some() && deposit.textures.content_of(old.texture) == content {
                map.texture = old.texture;
            }
        }
    }
    shared == old
}

/// Puts `planned` in the library, as `conflicts` says for the names that it has. A
/// material that is added as new gets textures of its own, from the file, except those
/// that the user takes from the library.
fn put(
    planned: &Planned,
    model_name: &str,
    conflicts: &[Conflict],
    deposit: &mut material_library::Deposit,
) -> Result<MaterialId, String> {
    let of_material = deposit.named(&planned.name).and_then(|id| {
        let existing = Existing::Material(id);
        conflicts.iter().find(|c| c.existing == existing)
    });
    if let Some(Conflict {
        existing: Existing::Material(id),
        reuse: true,
        ..
    }) = of_material
    {
        return Ok(*id);
    }
    let own = of_material.is_some();
    let mut material = planned.material.clone();
    for map in material.maps.iter_mut().flatten() {
        let (name, texture) = planned
            .texture(map.texture)
            .ok_or("A texture is missing.")?;
        // What this import added under the name has no conflict.
        let conflict = deposit.textures.named(name).and_then(|id| {
            let existing = Existing::Texture(id);
            let found = conflicts.iter().find(|c| c.existing == existing);
            found.map(|conflict| (id, conflict))
        });
        map.texture = match conflict {
            Some((id, conflict)) if conflict.reuse => id,
            Some((_, conflict)) => deposit.textures.add_own(&conflict.new_name, texture)?,
            None if own => {
                let name = prefixed(model_name, name);
                deposit.textures.add_own(&name, texture)?
            }
            None => deposit.textures.add(name, texture)?,
        };
    }
    match of_material {
        Some(conflict) => deposit.add_own(&conflict.new_name, &material),
        None => deposit.add(&planned.name, &material),
    }
}

/// What the user is asked before an import that has names of the library goes on.
pub struct Question {
    /// Each with the choice that the user changes.
    pub conflicts: Vec<Conflict>,
    answer: Sender<Vec<Conflict>>,
}

impl Question {
    /// Chooses whether the asset of the library is used for the conflict at `at`. A
    /// material that is added as new takes its textures with it, each of which can then
    /// be chosen again.
    pub fn choose(&mut self, at: usize, reuse: bool) {
        let Some(conflict) = self.conflicts.get_mut(at) else {
            return;
        };
        conflict.reuse = reuse;
        if reuse || !matches!(conflict.existing, Existing::Material(_)) {
            return;
        }
        for texture in &mut self.conflicts {
            if texture.worn_by.contains(&Some(at)) {
                texture.reuse = false;
            }
        }
    }

    /// The same for every conflict.
    pub fn choose_all(&mut self, reuse: bool) {
        for conflict in &mut self.conflicts {
            conflict.reuse = reuse;
        }
    }

    /// Lets the import go on with the choices. An import that is gone does not.
    pub fn answer(self) {
        let _ = self.answer.send(self.conflicts);
    }
}

/// Puts the materials of an import in the library and returns them, in the order of
/// `planned`. Those whose names it has are asked about through `asker`, and the import
/// waits for the answer: nothing is added before it. Without one to ask, what is the
/// same is shared, and the rest gets a number.
pub fn share(
    planned: &[&Planned],
    model_name: &str,
    deposit: &mut material_library::Deposit,
    asker: Option<&Sender<Question>>,
) -> Result<Vec<MaterialId>, String> {
    let mut chosen = Vec::new();
    if let Some(asker) = asker {
        let conflicts = conflicts(planned, model_name, deposit);
        if !conflicts.is_empty() {
            let (answer, answered) = mpsc::channel();
            let question = Question { conflicts, answer };
            asker.send(question).map_err(|_| CALLED_OFF)?;
            // A question that is dropped calls the import off.
            chosen = answered.recv().map_err(|_| CALLED_OFF)?;
        }
    }
    planned
        .iter()
        .map(|planned| put(planned, model_name, &chosen, deposit))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{material_library::MaterialLibrary, texture_library::TextureLibrary};
    use crate::models::model::Picture;
    use std::thread;

    /// A material of one colour picture.
    fn planned(rgb: [u8; 3]) -> Planned {
        let [r, g, b] = rgb;
        let picture = Picture {
            size: [1, 1],
            rgba: vec![r, g, b, 255],
        };
        let texture = Texture::new("wood.png", &picture, crate::textures::Kind::Color).unwrap();
        let mut material = Pbr::default();
        material.set_map(
            crate::materials::Slot::Color,
            Some(crate::materials::Map {
                texture: TextureId::from_bits(1).unwrap(),
                channel: 0,
            }),
        );
        Planned {
            name: "Wood".into(),
            material,
            textures: vec![("Wood color".into(), texture)],
        }
    }

    /// The names that the library has are asked about: what holds the same is used by
    /// default, and a new one takes the name of the model.
    #[test]
    fn a_name_of_the_library_is_used_or_added_under_the_name_of_the_model() {
        let folder = format!("rustgine-names-{:x}", MaterialId::random().bits());
        let root = std::env::temp_dir().join(folder);
        // An import with libraries of its own, with what the user does to the question.
        // It says what was proposed, the material that it got and its texture.
        let import = |rgb, user: fn(&mut Question)| {
            let textures = TextureLibrary::open(Some(root.clone()));
            let materials = MaterialLibrary::open(Some(root.clone()));
            let mut deposit = materials.deposit(&textures).unwrap();
            let (asker, asked) = mpsc::channel::<Question>();
            let user = thread::spawn(move || {
                let mut question = asked.recv().ok()?;
                let proposed: Vec<bool> = question.conflicts.iter().map(|c| c.reuse).collect();
                user(&mut question);
                question.answer();
                Some(proposed)
            });
            let id = share(&[&planned(rgb)], "Table", &mut deposit, Some(&asker)).unwrap()[0];
            drop(asker);
            let map = deposit.load(id).unwrap().maps[0].unwrap();
            let texture = deposit.textures.name(map.texture).unwrap();
            let proposed = user.join().unwrap().unwrap_or_default();
            (proposed, deposit.name(id).unwrap(), texture)
        };
        let names = |material: &str, texture: &str| (material.to_owned(), texture.to_owned());
        let got = |(_, material, texture): (Vec<bool>, String, String)| (material, texture);

        let first = import([200, 0, 0], |_| {});
        assert_eq!(first.0, Vec::<bool>::new());
        assert_eq!(got(first), names("Wood", "Wood color"));
        // The same: used by default.
        let same = import([200, 0, 0], |_| {});
        assert_eq!(same.0, [true; 2]);
        assert_eq!(got(same), names("Wood", "Wood color"));
        // A material added as new takes a texture of its own, even of the same picture,
        // and another one each time.
        let new = |question: &mut Question| question.choose(0, false);
        assert_eq!(
            got(import([200, 0, 0], new)),
            names("Table Wood", "Table Wood color")
        );
        assert_eq!(
            got(import([200, 0, 0], new)),
            names("Table Wood 2", "Table Wood color 2")
        );
        // Another picture: added by default, used if asked for.
        let kept = import([0, 200, 0], |question| question.choose_all(true));
        assert_eq!(got(kept), names("Wood", "Wood color"));
        let other = import([0, 200, 0], |_| {});
        assert_eq!(other.0, [false; 2]);
        assert_eq!(got(other), names("Table Wood 3", "Table Wood color 3"));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A model whose file is read again wears the new pictures of it, and keeps what was
    /// changed in its materials: a texture that was changed, and the material of another
    /// model, stay as they are.
    #[test]
    fn a_picture_of_the_file_that_changed_is_taken_by_a_kept_material() {
        let folder = format!("rustgine-reread-{:x}", MaterialId::random().bits());
        let root = std::env::temp_dir().join(folder);
        let libraries = || {
            let textures = TextureLibrary::open(Some(root.clone()));
            MaterialLibrary::open(Some(root.clone()))
                .deposit(&textures)
                .unwrap()
        };
        let red = planned([200, 0, 0]);
        let id = share(&[&red], "Table", &mut libraries(), None).unwrap()[0];
        // A number of the material is changed by hand.
        let mut deposit = libraries();
        let mut material = deposit.load(id).unwrap();
        material.params.roughness = 0.25;
        deposit.replace(id, &material).unwrap();

        // What the file holds now, what the model says it held, and who else wears it.
        let reread = |rgb, before: Pictures, others: &[MaterialId]| {
            let mut deposit = libraries();
            let planned = planned(rgb);
            let kept = [Kept {
                id,
                planned: &planned,
                before,
            }];
            let others = others.iter().copied().collect();
            let names = ["wood.png".to_owned()];
            let (ids, _) = refresh(&kept, "Table", &names, &others, &mut deposit).unwrap();
            let material = deposit.load(ids[0]).unwrap();
            let texture = material.maps[0].unwrap().texture;
            let (held, _) = deposit.textures.held(texture).unwrap();
            let rgb = picture::decode(&held.picture).unwrap().rgba[..3].to_vec();
            (ids[0], texture, rgb, material.params.roughness)
        };
        let first = libraries().load(id).unwrap().maps[0].unwrap().texture;

        // Without a record, the texture that came from the file takes its new picture.
        let green = reread([0, 200, 0], Pictures::default(), &[]);
        assert_eq!(green, (id, first, vec![0, 200, 0], 0.25));
        // With one, as long as it still holds what the file gave.
        let blue = reread([0, 0, 200], planned([0, 200, 0]).pictures(), &[]);
        assert_eq!(blue, (id, first, vec![0, 0, 200], 0.25));
        // A texture that holds something else was changed, and stays.
        let kept = reread([9, 9, 9], red.pictures(), &[]);
        assert_eq!(kept, (id, first, vec![0, 0, 200], 0.25));
        // A material that another model wears is left to it.
        let copy = reread([9, 9, 9], planned([0, 0, 200]).pictures(), &[id]);
        assert!(copy.0 != id && copy.1 != first);
        assert_eq!((copy.2, copy.3), (vec![9, 9, 9], 0.25));
        let (held, _) = libraries().textures.held(first).unwrap();
        assert_eq!(
            picture::decode(&held.picture).unwrap().rgba[..3],
            [0, 0, 200]
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
