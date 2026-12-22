//! The library of models: one `.rgmodel` file each, in a folder of the user's, and
//! the import that adds to it, which works on a thread of its own.

use crate::{
    ecs::id::ModelId,
    models::{
        file,
        model::{Distances, Model},
        usd,
    },
    renderer::Models,
    scene::ModelInstance,
};
use std::{
    collections::HashSet,
    env, fs, io,
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
};

/// The import follows the nesting of a file, which can be deep.
const WORKER_STACK_BYTES: usize = 16 << 20;

/// A model of the library.
pub struct Entry {
    /// The name of the file, without its extension.
    pub name: String,
    pub id: ModelId,
}

/// What the interface says about a model, read from its file when it is chosen.
pub struct Facts {
    pub source: String,
    pub warnings: Vec<String>,
    /// Width, height and depth in metres.
    pub size_m: [f32; 3],
    /// The vertices and the triangles of each level of detail.
    pub levels: Vec<[usize; 2]>,
    pub distances: Distances,
    pub materials: Vec<String>,
    /// The size of each picture, in pixels.
    pub pictures: Vec<[u32; 2]>,
}

impl From<Model> for Facts {
    fn from(model: Model) -> Self {
        Self {
            size_m: (model.max - model.min).to_array(),
            levels: model
                .levels
                .iter()
                .map(|level| [level.vertices.len(), level.triangles()])
                .collect(),
            materials: model.materials.into_iter().map(|m| m.name).collect(),
            pictures: model.pictures.iter().map(|p| p.size).collect(),
            source: model.source,
            warnings: model.warnings,
            distances: model.distances,
        }
    }
}

struct Selection {
    id: ModelId,
    /// Why the file could not be read, if it could not.
    facts: Result<Facts, String>,
}

/// An import at work.
struct Job {
    /// The name of the file that is read.
    file: String,
    id: ModelId,
    worker: JoinHandle<Result<(), String>>,
}

pub struct ModelLibrary {
    /// `RG_MODELS`, or `Rustgine\models` in the user's configuration folder.
    folder: Option<PathBuf>,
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
}

impl ModelLibrary {
    pub fn open() -> Self {
        let folder = env::var_os("RG_MODELS").map(PathBuf::from).or_else(|| {
            env::var_os("APPDATA").map(|base| PathBuf::from(base).join("Rustgine/models"))
        });
        let mut library = Self {
            folder,
            entries: Vec::new(),
            ignored: Vec::new(),
            selection: None,
            job: None,
            renewed: Vec::new(),
            failures: Vec::new(),
            import_asked: false,
            again_asked: false,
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

    pub fn folder(&self) -> Option<&PathBuf> {
        self.folder.as_ref()
    }

    /// Reads the folder again. There is none until a first model is imported.
    pub fn scan(&mut self) {
        let files = self
            .folder
            .as_ref()
            .and_then(|folder| fs::read_dir(folder).ok());
        let mut found: Vec<(String, PathBuf)> = files
            .into_iter()
            .flatten()
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case(file::EXTENSION))
            })
            .filter_map(|path| Some((path.file_stem()?.to_str()?.to_owned(), path)))
            .collect();
        found.sort_by_key(|(name, _)| name.to_lowercase());
        self.entries.clear();
        self.ignored.clear();
        // Their files may be sound now.
        self.renewed.extend(self.failures.iter().map(|(id, _)| *id));
        for (name, path) in found {
            match file::load_id(&path) {
                Ok(id) if self.name(id).is_none() => self.entries.push(Entry { name, id }),
                Ok(id) => {
                    let first = self.name(id).unwrap_or_default();
                    self.ignored.push(format!("{name}: a copy of {first}."));
                }
                Err(error) => self.ignored.push(format!("{name}: {error}")),
            }
        }
        if let Some(id) = self.selection.take().map(|selection| selection.id) {
            self.select(id);
        }
    }

    /// The name of a model, `None` if the library does not have it.
    pub fn name(&self, id: ModelId) -> Option<&str> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(&entry.name)
    }

    fn path(&self, id: ModelId) -> Option<PathBuf> {
        let file = format!("{}.{}", self.name(id)?, file::EXTENSION);
        Some(self.folder.as_ref()?.join(file))
    }

    /// Chooses the model that the interface shows, if the library has it.
    pub fn select(&mut self, id: ModelId) {
        self.selection = self.path(id).map(|path| Selection {
            id,
            facts: file::load(&path).map(Facts::from),
        });
    }

    pub fn selected(&self) -> Option<ModelId> {
        self.selection.as_ref().map(|selection| selection.id)
    }

    /// What is known of the chosen model.
    pub fn facts(&self) -> Option<Result<&Facts, &str>> {
        let selection = self.selection.as_ref()?;
        Some(selection.facts.as_ref().map_err(String::as_str))
    }

    /// The name of the file that is being imported.
    pub fn importing(&self) -> Option<&str> {
        self.job.as_ref().map(|job| job.file.as_str())
    }

    /// Adds the model of a USD file, under the name of the file or the first free
    /// one after it.
    pub fn import(&mut self, source: &Path) -> Result<(), String> {
        let folder = self
            .folder
            .as_ref()
            .ok_or("There is no folder for models.")?;
        fs::create_dir_all(folder)
            .map_err(|error| format!("Could not make {}\n\n{error}", folder.display()))?;
        let stem = source.file_stem().unwrap_or_default().to_string_lossy();
        let target = (1..)
            .map(|number| match number {
                1 => format!("{stem}.{}", file::EXTENSION),
                _ => format!("{stem} {number}.{}", file::EXTENSION),
            })
            .map(|name| folder.join(name))
            .find(|path| !path.exists())
            .ok_or("There is no free name.")?;
        self.start(source.to_owned(), target, ModelId::random(), None)
    }

    /// Reads the USD file of the chosen model again. It keeps its identity, its
    /// name and its distances.
    pub fn import_again(&mut self) -> Result<(), String> {
        let selection = self.selection.as_ref().ok_or("No model is chosen.")?;
        let facts = selection.facts.as_ref().map_err(Clone::clone)?;
        let path = self.path(selection.id).ok_or("The model is missing.")?;
        let (source, distances) = (PathBuf::from(&facts.source), facts.distances);
        self.start(source, path, selection.id, Some(distances))
    }

    fn start(
        &mut self,
        source: PathBuf,
        target: PathBuf,
        id: ModelId,
        distances: Option<Distances>,
    ) -> Result<(), String> {
        let file = source.file_name().unwrap_or_default().to_string_lossy();
        let file = file.into_owned();
        let work = move || {
            let mut model = usd::import(&source, id)
                .map_err(|error| format!("Could not import {}\n\n{error}", source.display()))?;
            model.distances = distances.unwrap_or(model.distances);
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

    /// Takes in an import that has ended, and shows its model. Call it every frame.
    pub fn finish_import(&mut self) -> Result<(), String> {
        let Some(job) = self.job.take_if(|job| job.worker.is_finished()) else {
            return Ok(());
        };
        let failed = format!("Could not import {}\n\nThe reader failed.", job.file);
        job.worker.join().unwrap_or(Err(failed))?;
        self.scan();
        self.select(job.id);
        self.renewed.push(job.id);
        Ok(())
    }

    /// Has the renderer load the models that the entities show, and let go of the
    /// others. Call it every frame.
    pub fn serve(&mut self, models: &mut Models, shown: &[ModelInstance]) {
        let wanted: HashSet<ModelId> = shown.iter().map(|instance| instance.model).collect();
        models.keep(|id| wanted.contains(&id));
        let renewed = std::mem::take(&mut self.renewed);
        for &id in &wanted {
            if !models.knows(id) || renewed.contains(&id) {
                if let Some(path) = self.path(id) {
                    models.load(id, path);
                }
            }
        }
        self.failures = wanted
            .into_iter()
            .filter_map(|id| Some((id, models.failure(id)?.to_owned())))
            .collect();
    }

    /// Why a model of the scene is not drawn, if its file could not be read.
    pub fn failure(&self, id: ModelId) -> Option<&str> {
        let (_, why) = self.failures.iter().find(|(failed, _)| *failed == id)?;
        Some(why)
    }
}
