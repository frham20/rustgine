//! The library of particle effects: one `.vfx.toml` file each in the content folder.
//! They are read again when their files change, so an effect that is edited in a text
//! editor or by a client of the MCP server shows at once.

use super::file_name::{file_name, fit_name, free_path, same_name};
use crate::{
    content,
    ecs::id::{EffectId, TextureId},
    vfx::{file, Effect},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The name of an effect whose own cannot name a file.
const NEW_NAME: &str = "Effect";

/// An effect of the library.
#[derive(Clone)]
pub struct Entry {
    /// The name of the file, without its extension.
    pub name: String,
    pub id: EffectId,
    pub effect: Arc<Effect>,
    pub path: PathBuf,
    /// Grows when the file changes otherwise than by the panel, which has those who
    /// play the effect start it over.
    pub revision: u32,
}

pub struct EffectLibrary {
    /// The content folder.
    root: Option<PathBuf>,
    /// By name.
    entries: Vec<Entry>,
    /// The files that are not listed or not read, and why.
    ignored: Vec<String>,
    /// The effect that the panel of the Asset Library shows.
    selected: Option<EffectId>,
    /// It has edits that its file does not have yet.
    pub changed: bool,
    /// The panel asks for them to be written.
    pub save_asked: bool,
}

impl EffectLibrary {
    pub fn open(root: Option<PathBuf>) -> Self {
        let mut library = Self {
            root,
            entries: Vec::new(),
            ignored: Vec::new(),
            selected: None,
            changed: false,
            save_asked: false,
        };
        library.scan();
        library
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn ignored(&self) -> &[String] {
        &self.ignored
    }

    pub fn get(&self, id: EffectId) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn name(&self, id: EffectId) -> Option<&str> {
        self.get(id).map(|entry| entry.name.as_str())
    }

    pub fn file(&self, id: EffectId) -> Option<&Path> {
        self.get(id).map(|entry| entry.path.as_path())
    }

    pub fn selected(&self) -> Option<EffectId> {
        self.selected.filter(|&id| self.get(id).is_some())
    }

    /// Chooses the effect that the panel shows.
    pub fn select(&mut self, id: EffectId) {
        if self.selected != Some(id) {
            // What was not yet written of the last one is written now.
            if self.changed {
                if let Err(error) = self.save() {
                    self.ignored.push(error);
                }
            }
            self.selected = self.get(id).is_some().then_some(id);
        }
    }

    /// Changes the chosen effect. Those who play it follow at once, the file once
    /// `save` is called.
    pub fn edit(&mut self, effect: Effect) {
        let Some(id) = self.selected() else {
            return;
        };
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.effect = Arc::new(effect);
            self.changed = true;
        }
    }

    /// Writes the edits of the chosen effect.
    pub fn save(&mut self) -> Result<(), String> {
        if !std::mem::take(&mut self.changed) {
            return Ok(());
        }
        let Some(entry) = self.selected.and_then(|id| self.get(id)) else {
            return Ok(());
        };
        save(entry.id, &entry.effect, &entry.path)
    }

    /// Gives an effect another name. The scenes know it by its identity, so they keep it.
    pub fn rename(&mut self, id: EffectId, name: &str) -> Result<(), String> {
        let name = file_name(name)?;
        let old = self.get(id).ok_or("The effect is missing.")?;
        let (old, current) = (old.path.clone(), old.name.clone());
        if name == current {
            return Ok(());
        }
        let new = old.with_file_name(format!("{name}{}", file::SUFFIX));
        let taken =
            (self.entries.iter()).any(|entry| entry.id != id && same_name(&entry.name, name));
        // Windows takes a change of letter case alone for the same file.
        if taken || (new.exists() && !same_name(name, &current)) {
            return Err(format!("There is already an effect named {name}."));
        }
        fs::rename(&old, &new)
            .map_err(|error| format!("Could not rename {}\n\n{error}", old.display()))?;
        self.scan();
        Ok(())
    }

    /// Adds a copy of an effect, with an identity of its own. Returns that.
    pub fn duplicate(&mut self, id: EffectId) -> Result<EffectId, String> {
        let entry = self.get(id).ok_or("The effect is missing.")?;
        let (name, effect) = (entry.name.clone(), (*entry.effect).clone());
        Ok(self.write_new(&name, effect)?.0)
    }

    /// Deletes the file of an effect. The entities that play it then show nothing.
    pub fn delete(&mut self, id: EffectId) -> Result<(), String> {
        let path = self.file(id).ok_or("The effect is missing.")?;
        fs::remove_file(path)
            .map_err(|error| format!("Could not delete {}\n\n{error}", path.display()))?;
        if self.selected == Some(id) {
            self.selected = None;
            self.changed = false;
        }
        self.scan();
        Ok(())
    }

    /// The names of the effects whose particles wear a texture.
    pub fn users(&self, texture: TextureId) -> Vec<String> {
        let wears = |entry: &&Entry| {
            let emitters = &entry.effect.emitters;
            emitters
                .iter()
                .any(|emitter| emitter.texture == Some(texture))
        };
        (self.entries.iter())
            .filter(wears)
            .map(|entry| entry.name.clone())
            .collect()
    }

    /// The effect of that name, whatever its case.
    pub fn named(&self, name: &str) -> Option<&Entry> {
        (self.entries.iter()).find(|entry| same_name(&entry.name, name))
    }

    /// Looks for the files again. One that can no longer be read stays as it was.
    pub fn scan(&mut self) {
        let root = self.root.as_deref();
        let found = root.map_or_else(Vec::new, |root| content::files(root, file::SUFFIX));
        let before = std::mem::take(&mut self.entries);
        self.ignored.clear();
        for (name, path) in found {
            // By its path, or else by its identity, for one that was renamed.
            let known = |id| {
                (before.iter().find(|entry| entry.path == path))
                    .or_else(|| before.iter().find(|entry| entry.id == id))
            };
            let entry = match file::load(&path) {
                Ok((id, effect)) => {
                    let kept = known(id);
                    // One that has edits which are not written yet keeps them.
                    let edited = self.changed && self.selected == Some(id);
                    // One that did not change stays the same to those that play it. What
                    // the file would not say does not count.
                    let same = kept.is_some_and(|kept| {
                        edited
                            || file::document(id, &kept.effect).to_string()
                                == file::document(id, &effect).to_string()
                    });
                    match kept {
                        Some(kept) if same => Entry {
                            name,
                            id,
                            effect: kept.effect.clone(),
                            path,
                            revision: kept.revision,
                        },
                        _ => Entry {
                            name,
                            id,
                            effect: Arc::new(effect),
                            path,
                            revision: kept.map_or(0, |kept| kept.revision.wrapping_add(1)),
                        },
                    }
                }
                Err(error) => {
                    self.ignored.push(format!("{name}: {error}"));
                    let kept = before.iter().find(|entry| entry.path == path);
                    match kept {
                        Some(kept) => kept.clone(),
                        None => continue,
                    }
                }
            };
            if let Some(first) = self.get(entry.id) {
                let ignored = format!("{}: a copy of {}.", entry.name, first.name);
                self.ignored.push(ignored);
                continue;
            }
            self.entries.push(entry);
        }
    }

    /// Writes a new effect under `name`, or the first free name after it. Returns its
    /// identity and its name.
    pub fn write_new(&mut self, name: &str, effect: Effect) -> Result<(EffectId, String), String> {
        let root = self.root.as_deref().ok_or("There is no content folder.")?;
        fs::create_dir_all(root).map_err(|error| error.to_string())?;
        let name = fit_name(name, NEW_NAME);
        let taken = |name: &str| self.named(name).is_some();
        let (name, path) = free_path(root, &name, file::SUFFIX, taken)?;
        self.put(EffectId::random(), name, path, effect)
    }

    /// Writes `effect` over the one of `name`, which keeps its identity, or else writes
    /// a new one. Returns its identity and its name.
    pub fn write(&mut self, name: &str, effect: Effect) -> Result<(EffectId, String), String> {
        match self.named(name) {
            Some(entry) => {
                let (id, name, path) = (entry.id, entry.name.clone(), entry.path.clone());
                self.put(id, name, path, effect)
            }
            None => self.write_new(name, effect),
        }
    }

    fn put(
        &mut self,
        id: EffectId,
        name: String,
        path: PathBuf,
        effect: Effect,
    ) -> Result<(EffectId, String), String> {
        save(id, &effect, &path)?;
        let effect = Arc::new(effect);
        if self.selected == Some(id) {
            self.changed = false;
        }
        match self.entries.iter_mut().find(|entry| entry.id == id) {
            Some(entry) => {
                entry.effect = effect;
                entry.revision = entry.revision.wrapping_add(1);
            }
            None => {
                self.entries.push(Entry {
                    name: name.clone(),
                    id,
                    effect,
                    path,
                    revision: 0,
                });
                (self.entries).sort_by_cached_key(|entry| entry.name.to_lowercase());
            }
        }
        Ok((id, name))
    }
}

fn save(id: EffectId, effect: &Effect, path: &Path) -> Result<(), String> {
    file::save(id, effect, path)
        .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))
}
