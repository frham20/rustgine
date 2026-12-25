//! The library of models: one `.rgmodel` file each, in the content folder, and the
//! import that adds to it, which works on a thread of its own.

use super::{
    file_name::{file_name, free_path, same_name},
    material_library::Deposit,
};
use crate::{
    biomes::biome::Biome,
    content::{self, Stamp},
    ecs::id::{MaterialId, ModelId},
    materials::Pbr,
    models::{
        file,
        model::{Distances, Material, Model},
        usd,
    },
    renderer::Models,
    scene::ModelInstance,
};
use glam::Vec3;
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
};

/// What the name of a file of a model ends with.
pub const SUFFIX: &str = ".rgmodel";
/// The import follows the nesting of a file, which can be deep.
const WORKER_STACK_BYTES: usize = 16 << 20;

/// A model of the library.
pub struct Entry {
    /// The name of the file, without its extension.
    pub name: String,
    pub id: ModelId,
    path: PathBuf,
    /// Its file as it was when it was last read or written.
    stamp: Stamp,
}

/// What the interface says about a model, read from its file when it is chosen.
pub struct Facts {
    pub source: String,
    pub warnings: Vec<String>,
    /// The box around the finest level, in metres.
    pub min: Vec3,
    pub max: Vec3,
    /// The vertices and the triangles of each level of detail.
    pub levels: Vec<[usize; 2]>,
    pub distances: Distances,
    /// The name of each material, and the one of the library that it refers to.
    pub materials: Vec<(String, Option<MaterialId>)>,
    pub bones: Vec<String>,
    /// The size of each picture, in pixels.
    pub pictures: Vec<[u32; 2]>,
}

impl From<Model> for Facts {
    fn from(model: Model) -> Self {
        Self {
            min: model.min,
            max: model.max,
            levels: model
                .levels
                .iter()
                .map(|level| [level.vertices.len(), level.triangles()])
                .collect(),
            materials: model
                .materials
                .into_iter()
                .map(|m| (m.name, m.link))
                .collect(),
            bones: model.bones.into_iter().map(|b| b.name).collect(),
            pictures: model.pictures.iter().map(|p| p.size).collect(),
            source: model.source,
            warnings: model.warnings,
            distances: model.distances,
        }
    }
}

struct Selection {
    id: ModelId,
    /// Read when they are first asked for. Why the file could not be, if it could not.
    facts: Option<Result<Facts, String>>,
}

/// An import at work.
struct Job {
    /// The name of the file that is read.
    file: String,
    id: ModelId,
    worker: JoinHandle<Result<(), String>>,
}

pub struct ModelLibrary {
    /// The content folder.
    root: Option<PathBuf>,
    /// By name.
    entries: Vec<Entry>,
    /// The files of the folder that are not listed: damaged, or copies of another.
    ignored: Vec<String>,
    selection: Option<Selection>,
    job: Option<Job>,
    /// Models whose files changed, for the renderer to load again.
    renewed: Vec<ModelId>,
    /// The models of the scene that the renderer could not load, and why.
    failures: Vec<(ModelId, String)>,
    /// Asks for the dialog that chooses a file to import, between frames.
    pub import_asked: bool,
    /// Asks for the chosen model to be imported again, between frames.
    pub again_asked: bool,
    /// Asks for a material of the chosen model to be one of the library, between
    /// frames: its place among the materials, and the material.
    pub assign_asked: Option<(usize, MaterialId)>,
    /// The distances of the chosen model are not in its file yet.
    pub distances_changed: bool,
    /// Asks for them to be saved, between frames.
    pub save_asked: bool,
}

impl ModelLibrary {
    pub fn open(root: Option<PathBuf>) -> Self {
        let mut library = Self {
            root,
            entries: Vec::new(),
            ignored: Vec::new(),
            selection: None,
            job: None,
            renewed: Vec::new(),
            failures: Vec::new(),
            import_asked: false,
            again_asked: false,
            assign_asked: None,
            distances_changed: false,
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

    /// Looks for the files again.
    pub fn scan(&mut self) {
        let root = self.root.as_deref();
        let found = root.map_or_else(Vec::new, |root| content::files(root, SUFFIX));
        let before = std::mem::take(&mut self.entries);
        self.ignored.clear();
        // Their files may be sound now.
        self.renewed.extend(self.failures.iter().map(|(id, _)| *id));
        for (name, path) in found {
            match file::load_id(&path) {
                Ok(id) if self.name(id).is_none() => {
                    let stamp = content::stamp(&path);
                    self.entries.push(Entry {
                        name,
                        id,
                        path,
                        stamp,
                    });
                }
                Ok(id) => {
                    let first = self.name(id).unwrap_or_default();
                    self.ignored.push(format!("{name}: a copy of {first}."));
                }
                Err(error) => self.ignored.push(format!("{name}: {error}")),
            }
        }
        let changed: Vec<ModelId> = self
            .entries
            .iter()
            .filter(|entry| {
                before
                    .iter()
                    .any(|old| old.id == entry.id && old.stamp != entry.stamp)
            })
            .map(|entry| entry.id)
            .collect();
        // The chosen one is read again if its file changed or left.
        if let Some(id) = self.selected() {
            if changed.contains(&id) || self.name(id).is_none() {
                self.select(id);
            }
        }
        self.renewed.extend(changed);
    }

    /// The name of a model, `None` if the library does not have it.
    pub fn name(&self, id: ModelId) -> Option<&str> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(&entry.name)
    }

    pub fn path(&self, id: ModelId) -> Option<PathBuf> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(entry.path.clone())
    }

    /// Chooses the model that the interface shows, if the library has it.
    pub fn select(&mut self, id: ModelId) {
        let known = self.name(id).is_some();
        self.selection = known.then_some(Selection { id, facts: None });
        self.distances_changed = false;
    }

    pub fn selected(&self) -> Option<ModelId> {
        self.selection.as_ref().map(|selection| selection.id)
    }

    /// What is known of the chosen model. The first call reads its file.
    pub fn facts(&mut self) -> Option<Result<&Facts, &str>> {
        let path = self.path(self.selected()?)?;
        let selection = self.selection.as_mut()?;
        let read = || file::load(&path).map(Facts::from);
        let facts = selection.facts.get_or_insert_with(read);
        Some(facts.as_ref().map_err(|error| error.as_str()))
    }

    /// Sets how far the chosen model is drawn. The scene follows at once, the file once
    /// `save_distances` is called.
    pub fn set_distances(&mut self, distances: Distances) {
        let facts = self.selection.as_mut().and_then(|s| s.facts.as_mut());
        if let Some(Ok(facts)) = facts {
            facts.distances = distances.fitted(facts.levels.len());
            self.distances_changed = true;
        }
    }

    pub fn save_distances(&mut self) -> Result<(), String> {
        self.distances_changed = false;
        let Some(Selection {
            id,
            facts: Some(Ok(facts)),
        }) = &self.selection
        else {
            return Ok(());
        };
        let path = self.path(*id).ok_or("The model is missing.")?;
        let id = *id;
        file::save_distances(&facts.distances, &path)
            .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.stamp = content::stamp(&path);
        }
        Ok(())
    }

    /// Gives a model another name. The scenes know it by its identity, so they keep it.
    pub fn rename(&mut self, id: ModelId, name: &str) -> Result<(), String> {
        let name = file_name(name)?;
        let old = self.path(id).ok_or("The model is missing.")?;
        let current = self.name(id).unwrap_or_default();
        if name == current {
            return Ok(());
        }
        let new = old.with_file_name(format!("{name}{SUFFIX}"));
        let taken = self
            .entries
            .iter()
            .any(|entry| entry.id != id && same_name(&entry.name, name));
        // Windows takes a change of letter case alone for the same file.
        if taken || (new.exists() && !same_name(name, current)) {
            return Err(format!("There is already a model named {name}."));
        }
        fs::rename(&old, &new)
            .map_err(|error| format!("Could not rename {}\n\n{error}", old.display()))?;
        self.scan();
        Ok(())
    }

    /// Adds a copy of a model, with an identity of its own. Returns that.
    pub fn duplicate(&mut self, id: ModelId) -> Result<ModelId, String> {
        let from = self.path(id).ok_or("The model is missing.")?;
        let name = self.name(id).unwrap_or_default().to_owned();
        let to = self.new_path(&name)?;
        let mut model = file::load(&from)
            .map_err(|error| format!("Could not open {}\n\n{error}", from.display()))?;
        model.id = ModelId::random();
        file::save(&model, &to)
            .map_err(|error| format!("Could not save {}\n\n{error}", to.display()))?;
        self.scan();
        Ok(model.id)
    }

    /// The file of a new model of that name, or of the first free one after it, at the
    /// top of the content.
    fn new_path(&self, name: &str) -> Result<PathBuf, String> {
        let folder = self.root.as_ref().ok_or("There is no folder for models.")?;
        let taken = |name: &str| {
            self.entries
                .iter()
                .any(|entry| same_name(&entry.name, name))
        };
        free_path(folder, name, SUFFIX, taken).map(|(_, path)| path)
    }

    /// Deletes the file of a model.
    pub fn delete(&mut self, id: ModelId) -> Result<(), String> {
        let path = self.path(id).ok_or("The model is missing.")?;
        fs::remove_file(&path)
            .map_err(|error| format!("Could not delete {}\n\n{error}", path.display()))?;
        self.scan();
        Ok(())
    }

    /// Has the material at `index` of the chosen model be a material of the library.
    pub fn assign(&mut self, index: usize, material: MaterialId) -> Result<(), String> {
        let id = self.selected().ok_or("No model is chosen.")?;
        if self.is_busy(id) {
            return Err("The model is being imported.".into());
        }
        let path = self.path(id).ok_or("The model is missing.")?;
        let mut model = file::load(&path)
            .map_err(|error| format!("Could not open {}\n\n{error}", path.display()))?;
        model.link(index, material);
        file::save(&model, &path)
            .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
        self.select(id);
        self.renewed.push(id);
        Ok(())
    }

    /// The names of the models that refer to a material of the library.
    pub fn users(&self, material: MaterialId) -> Vec<String> {
        let refers = |entry: &&Entry| {
            self.path(entry.id)
                .and_then(|path| file::load_materials(&path).ok())
                .is_some_and(|all| all.iter().any(|m| m.link == Some(material)))
        };
        self.entries
            .iter()
            .filter(refers)
            .map(|entry| entry.name.clone())
            .collect()
    }

    /// Whether an import is about to write the file of this model.
    pub fn is_busy(&self, id: ModelId) -> bool {
        self.job.as_ref().is_some_and(|job| job.id == id)
    }

    /// The name of the file that is being imported.
    pub fn importing(&self) -> Option<&str> {
        self.job.as_ref().map(|job| job.file.as_str())
    }

    /// Adds the model of a USD file, under the name of the file or the first free
    /// one after it. Its materials go to `deposit`.
    pub fn import(&mut self, source: &Path, deposit: Deposit) -> Result<(), String> {
        let folder = self.root.as_ref().ok_or("There is no folder for models.")?;
        fs::create_dir_all(folder)
            .map_err(|error| format!("Could not make {}\n\n{error}", folder.display()))?;
        let stem = source.file_stem().unwrap_or_default().to_string_lossy();
        let target = self.new_path(&stem)?;
        self.start(source.to_owned(), target, ModelId::random(), None, deposit)
    }

    /// Reads the USD file of the chosen model again. It keeps its identity, its
    /// name and its distances, and the materials of the library that it refers to.
    pub fn import_again(&mut self, deposit: Deposit) -> Result<(), String> {
        let id = self.selected().ok_or("No model is chosen.")?;
        let path = self.path(id).ok_or("The model is missing.")?;
        let facts = self.facts().ok_or("The model is missing.")??;
        let (source, distances) = (PathBuf::from(&facts.source), facts.distances);
        self.start(source, path, id, Some(distances), deposit)
    }

    fn start(
        &mut self,
        source: PathBuf,
        target: PathBuf,
        id: ModelId,
        distances: Option<Distances>,
        mut deposit: Deposit,
    ) -> Result<(), String> {
        let file = source.file_name().unwrap_or_default().to_string_lossy();
        let file = file.into_owned();
        let work = move || {
            let mut model = usd::import(&source, id)
                .map_err(|error| format!("Could not import {}\n\n{error}", source.display()))?;
            model.distances = distances.unwrap_or(model.distances);
            // What the model referred to before an import again, if it did.
            let before = file::load_materials(&target).unwrap_or_default();
            let name = target.file_stem().unwrap_or_default().to_string_lossy();
            share_materials(&mut model, &name, before, &mut deposit)?;
            file::save(&model, &target)
                .map_err(|error| format!("Could not save {}\n\n{error}", target.display()))
        };
        let worker = thread::Builder::new()
            .name("model import".into())
            .stack_size(WORKER_STACK_BYTES)
            .spawn(work)
            .map_err(|error: io::Error| error.to_string())?;
        self.job = Some(Job { file, id, worker });
        Ok(())
    }

    /// Takes in an import that has ended, and shows its model. `None` while there is
    /// none. Call it every frame.
    pub fn finish_import(&mut self) -> Option<Result<(), String>> {
        let job = self.job.take_if(|job| job.worker.is_finished())?;
        let failed = format!("Could not import {}\n\nThe reader failed.", job.file);
        let result = job.worker.join().unwrap_or(Err(failed));
        if result.is_ok() {
            self.scan();
            self.select(job.id);
            self.renewed.push(job.id);
        }
        Some(result)
    }

    /// Has the renderer load the models of the library that the entities, the biome of
    /// the map or the preview show, and let go of the others; the same for the biome of
    /// the test patch, which has models of its own, while there is one. Call it every
    /// frame.
    pub fn serve(
        &mut self,
        models: &mut Models,
        patch: Option<(&mut Models, &Biome)>,
        shown: &[ModelInstance],
        biome: &Biome,
        previewed: Option<ModelId>,
    ) {
        let renewed = std::mem::take(&mut self.renewed);
        let shown = shown.iter().map(|instance| instance.model);
        let wanted = self.load(
            models,
            shown.chain(biome.models()).chain(previewed),
            &renewed,
        );
        self.failures = wanted
            .into_iter()
            .filter_map(|id| Some((id, models.failure(id)?.to_owned())))
            .collect();
        if let Some((models, biome)) = patch {
            self.load(models, biome.models(), &renewed);
        }
    }

    /// Returns the models of `asked` that the library has.
    fn load(
        &self,
        models: &mut Models,
        asked: impl Iterator<Item = ModelId>,
        renewed: &[ModelId],
    ) -> HashSet<ModelId> {
        let wanted: HashSet<ModelId> = asked.filter(|&id| self.name(id).is_some()).collect();
        models.keep(|id| wanted.contains(&id));
        for &id in &wanted {
            if !models.knows(id) || renewed.contains(&id) {
                if let Some(path) = self.path(id) {
                    models.load(id, path);
                }
            }
        }
        // The distances that are being changed are not in the file.
        if let Some(Selection {
            id,
            facts: Some(Ok(facts)),
        }) = &self.selection
        {
            models.set_distances(*id, facts.distances);
        }
        wanted
    }

    /// Why a model of the scene is not drawn, if its file could not be read.
    pub fn failure(&self, id: ModelId) -> Option<&str> {
        let (_, why) = self.failures.iter().find(|(failed, _)| *failed == id)?;
        Some(why)
    }
}

/// Has each material of an imported model be a material of the library: the one that
/// the model called the same before, if the library still has it, so that what was
/// changed in it stays, or else one that holds what the file says. `name` is the one of
/// the model, for the materials that the file does not name.
fn share_materials(
    model: &mut Model,
    name: &str,
    mut before: Vec<Material>,
    deposit: &mut Deposit,
) -> Result<(), String> {
    let unnamed = Material::default().name;
    let mut links = Vec::with_capacity(model.materials.len());
    for material in &model.materials {
        let kept = before
            .iter()
            .position(|old| old.name == material.name)
            .and_then(|at| before.remove(at).link)
            .filter(|&id| deposit.has(id));
        let link = match kept {
            Some(id) => id,
            None => {
                let called = if material.name == unnamed {
                    name
                } else {
                    &material.name
                };
                let shared =
                    Pbr::from_model(material, &model.pictures, &model.source, |slot, texture| {
                        let name = format!("{called} {}", slot.suffix());
                        deposit.textures.add(&name, &texture)
                    })?;
                deposit.add(called, &shared)?
            }
        };
        links.push(link);
    }
    for (index, link) in links.into_iter().enumerate() {
        model.link(index, link);
    }
    Ok(())
}
