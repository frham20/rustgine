//! The library of particle effects: one `.vfx.toml` file each in the content folder.
//! They are read again when their files change, so an effect that is edited in a text
//! editor or by a client of the MCP server shows at once.

use super::file_name::{fit_name, free_path, same_name};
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
}

pub struct EffectLibrary {
    /// The content folder.
    root: Option<PathBuf>,
    /// By name.
    entries: Vec<Entry>,
    /// The files that are not listed or not read, and why.
    ignored: Vec<String>,
}

impl EffectLibrary {
    pub fn open(root: Option<PathBuf>) -> Self {
        let mut library = Self {
            root,
            entries: Vec::new(),
            ignored: Vec::new(),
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
            let entry = match file::load(&path) {
                Ok((id, effect)) => {
                    // One that did not change stays the same to those that play it.
                    let kept =
                        (before.iter()).find(|entry| entry.path == path && *entry.effect == effect);
                    Entry {
                        name,
                        id,
                        effect: kept.map_or_else(|| Arc::new(effect), |kept| kept.effect.clone()),
                        path,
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
        match self.entries.iter_mut().find(|entry| entry.id == id) {
            Some(entry) => entry.effect = effect,
            None => self.entries.push(Entry {
                name: name.clone(),
                id,
                effect,
                path,
            }),
        }
        Ok((id, name))
    }
}

fn save(id: EffectId, effect: &Effect, path: &Path) -> Result<(), String> {
    file::save(id, effect, path)
        .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))
}
