//! The library of models: one `.model.toml` file each, beside the file of its
//! geometry and those of its levels of detail, in the content folder. The import that
//! adds to it, and the changes to the levels of a model, work on a thread of their own.

use super::{
    file_name::{file_name, free_path, same_name},
    import_names::{self, Kept, Planned, Question},
    material_library::{Deposit, MaterialLibrary},
    persist, references,
};
use crate::profiler::{
    self,
    heap::{self, Tag},
};
use crate::{
    biomes::biome::Biome,
    cache::{self, Built},
    content::{self, Stamp},
    ecs::id::{MaterialId, ModelId},
    models::{
        file,
        lods::{Auto, Lod, Origin},
        model::{Distances, Model, Shading},
        settings::{self, Pictures, Settings, Worn},
        solid::{self, Collision, Found},
        usd,
    },
    renderer::Models,
    scene::ModelInstance,
    terrain::ground::Ground,
};
use glam::Vec3;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
};

/// The import follows the nesting of a file, which can be deep.
const WORKER_STACK_BYTES: usize = 16 << 20;

/// A model of the library.
#[derive(Clone)]
pub struct Entry {
    /// The name of the file, without its extension.
    pub name: String,
    pub id: ModelId,
    /// The path of the file of its geometry from the content folder.
    pub source: String,
    /// Whether its copies can cast shadows, as its text says.
    cast_shadows: bool,
    path: PathBuf,
    /// Its files as they were when they were last read or written.
    stamp: Stamps,
}

/// The stamps of the text of a model, of the file of its geometry and of those of its
/// levels of detail.
type Stamps = Vec<Stamp>;

fn stamps(path: &Path) -> Stamps {
    let source = settings::source_path(path);
    let source = source.map_or_else(Stamp::default, |source| content::stamp(&source));
    let levels = settings::load(path).map_or_else(
        |_| Vec::new(),
        |settings| {
            settings
                .lods
                .iter()
                .filter_map(|lod| match &lod.origin {
                    Origin::File(name) => Some(path.with_file_name(name)),
                    Origin::Path(written) => content::file_of(written),
                    Origin::None | Origin::Level(_) => None,
                })
                .map(|file| content::stamp(&file))
                .collect()
        },
    );
    [vec![content::stamp(path), source], levels].concat()
}

/// Whether the file of a level is one of the model `name`, to be renamed, moved and
/// removed with it: its name starts as those that the program gives them.
fn is_own(name: &str, file: &str) -> bool {
    let start = format!("{name}.lod").to_lowercase();
    file.to_lowercase().starts_with(&start)
}

/// The files of the levels of the model of the text at `path` that are its own.
fn level_files(path: &Path, settings: &Settings) -> Vec<PathBuf> {
    let name = content::name_of(path, settings::SUFFIX).unwrap_or_default();
    let files: BTreeSet<&str> = settings.lods.iter().filter_map(Lod::file).collect();
    files
        .into_iter()
        .filter(|file| is_own(name, file))
        .map(|file| path.with_file_name(file))
        .filter(|file| file.is_file())
        .collect()
}

/// The list of levels of `settings` once the model `from` is called `to`, and what each
/// file of its own is to be called.
fn renamed_levels(settings: &mut Settings, from: &str, to: &str) -> Vec<(String, String)> {
    let mut renames: Vec<(String, String)> = Vec::new();
    for lod in &mut settings.lods {
        let Origin::File(file) = &mut lod.origin else {
            continue;
        };
        if !is_own(from, file) {
            continue;
        }
        // What follows the name of the model stays: `.lod1.usdz`.
        let Some(rest) = file.get(from.len()..) else {
            continue;
        };
        let new = format!("{to}{rest}");
        if !renames.iter().any(|(old, _)| old == file) {
            renames.push((file.clone(), new.clone()));
        }
        *file = new;
    }
    renames
}

/// A name for the file of the level `at` of the model of the text at `path` that no file
/// has.
fn free_level_file(path: &Path, at: usize, extension: &str) -> String {
    let name = content::name_of(path, settings::SUFFIX).unwrap_or("model");
    let mut file = format!("{name}.lod{at}.{extension}");
    let mut number = 1;
    while path.with_file_name(&file).exists() {
        number += 1;
        file = format!("{name}.lod{at}-{number}.{extension}");
    }
    file
}

/// The path of the file of the geometry of the text at `path` from the content folder
/// `root`, as the text names it or as the file beside it is.
fn source_written(root: Option<&Path>, path: &Path) -> String {
    let own = || content::lexical(root?, &settings::own_source(path)?);
    settings::named_source(path)
        .or_else(own)
        .unwrap_or_default()
}

/// What the interface says about a model, read from its file when it is chosen.
pub struct Facts {
    pub source: String,
    /// The box around the finest level, in metres.
    pub min: Vec3,
    pub max: Vec3,
    /// The vertices and the triangles of each level of detail.
    pub levels: Vec<[usize; 2]>,
    /// What each level is made of.
    pub lods: Vec<Lod>,
    /// How many levels the file of the model has of its own.
    pub source_levels: usize,
    /// How many voxels each level is made of, 0 for one that is not of voxels.
    pub voxels: Vec<usize>,
    pub distances: Distances,
    /// What is found solid in the mesh, and what the model says of it.
    pub found: Found,
    pub collision: Collision,
    /// The name of each material, and the one of the library that it refers to.
    pub materials: Vec<(String, Option<MaterialId>)>,
    pub bones: Vec<String>,
    /// The size of each picture, in pixels.
    pub pictures: Vec<[u32; 2]>,
}

impl From<Built> for Facts {
    fn from(built: Built) -> Self {
        let model = built.model;
        let found = (model.levels.first())
            .map(|level| solid::find(level, model.max.y))
            .unwrap_or_default();
        Self {
            found,
            collision: Collision::default(),
            lods: built.lods,
            source_levels: built.source_levels,
            voxels: built.voxels,
            min: model.min,
            max: model.max,
            levels: model
                .levels
                .iter()
                .map(|level| [level.vertices.len(), level.triangles()])
                .collect(),
            materials: model
                .own_materials()
                .map(|m| (m.name.clone(), m.link))
                .collect(),
            pictures: shown_pictures(&model),
            bones: model.bones.into_iter().map(|b| b.name).collect(),
            source: model.source,
            distances: model.distances,
        }
    }
}

/// The sizes of the pictures of a model, without those of its voxels.
fn shown_pictures(model: &Model) -> Vec<[u32; 2]> {
    let palettes: BTreeSet<u32> = (model.materials.iter())
        .filter(|material| material.shading == Shading::Voxels)
        .flat_map(|material| {
            [
                material.color_map,
                material.surface_map,
                material.normal_map,
            ]
        })
        .flatten()
        .collect();
    (model.pictures.iter().enumerate())
        .filter(|(at, _)| !palettes.contains(&(*at as u32)))
        .map(|(_, picture)| picture.size)
        .collect()
}

struct Selection {
    id: ModelId,
    /// Read when they are first asked for. Why the file could not be, if it could not.
    facts: Option<Result<Facts, String>>,
}

/// An import or a change of a model at work.
struct Job {
    /// What is being done, to say it.
    doing: String,
    id: ModelId,
    /// Whether the model is chosen once it is done.
    choose: bool,
    worker: JoinHandle<Result<(), String>>,
    /// What the worker asks, which waits for the answer.
    questions: Receiver<Question>,
    /// The one that the user has not answered yet.
    question: Option<Question>,
    /// Whether the user called it off.
    called_off: bool,
}

/// Where an import puts the file of the geometry of its model.
#[derive(Clone, Copy)]
enum Keep {
    /// In a file of its own, beside its text.
    Copy,
    /// Where it is if it is in the content folder, or else in a copy beside the text
    /// under its own name, which writes over nothing.
    Chosen,
}

/// Whether `file` is a USD file that is there.
fn check_usd(file: &Path) -> Result<(), String> {
    let extension = file.extension().unwrap_or_default().to_string_lossy();
    if !usd::EXTENSIONS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(&extension))
    {
        return Err(format!("{} is not a USD file.", file.display()));
    }
    if !file.is_file() {
        return Err(format!("There is no file {}.", file.display()));
    }
    Ok(())
}

/// What is told while another job is at work.
const BUSY: &str = "A model is being imported or changed. Try again after it.";

/// Where this machine keeps the path that each model was imported from, which the text
/// of a model does not say: it would be that of one machine. It is beside the program,
/// as it cannot be made again and the cache can be deleted.
pub fn origins() -> Option<PathBuf> {
    persist::beside_program("origins")
}

fn origin_file(folder: &Path, id: ModelId) -> PathBuf {
    folder.join(format!("{:016x}.txt", id.bits()))
}

fn forget_origin(folder: &Path, id: ModelId) {
    // There is mostly none.
    let _ = fs::remove_file(origin_file(folder, id));
}

/// Keeps where a model came from, to import it again from there. Nothing else depends on it.
pub fn remember_origin(folder: &Path, id: ModelId, source: &Path) {
    let written = fs::create_dir_all(folder).and_then(|()| {
        fs::write(
            origin_file(folder, id),
            source.as_os_str().as_encoded_bytes(),
        )
    });
    if let Err(error) = written {
        eprintln!(
            "Could not remember where {} is from: {error}",
            source.display()
        );
    }
}

pub struct ModelLibrary {
    /// The content folder.
    root: Option<PathBuf>,
    /// The folder of the cache.
    cache: Option<PathBuf>,
    /// Where the paths that the models were imported from are kept (`origins`).
    origins: Option<PathBuf>,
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
    /// Scratch of `serve`, kept from one frame to the next for its room.
    wanted: HashSet<ModelId>,
    /// Asks for the dialog that chooses a file to import, between frames.
    pub import_asked: bool,
    /// Asks for the dialog that chooses the file of the chosen model, between frames.
    pub source_asked: bool,
    /// Asks for the file of a level of the chosen model to be that of this typed path,
    /// between frames: the level, and the path, which is empty for none.
    pub path_typed: Option<(ModelId, usize, String)>,
    /// Asks for a material of the chosen model to be one of the library, between
    /// frames: its place among the materials, and the material.
    pub assign_asked: Option<(usize, MaterialId)>,
    /// Asks for the levels of the chosen model to be these, this far, between frames.
    pub lods_asked: Option<(Vec<Lod>, Distances)>,
    /// The settings of a level of the chosen model are not in its file yet.
    pub lods_edited: bool,
    /// Asks for the dialog that chooses the file of this level of the chosen model,
    /// between frames.
    pub level_file_asked: Option<usize>,
    /// The distances of the chosen model are not in its file yet.
    pub distances_changed: bool,
    /// What is solid of the chosen model is not in its file yet.
    pub collision_changed: bool,
    /// Asks for what was changed to be saved, between frames.
    pub save_asked: bool,
    /// Whether the preview shows what is solid of the model.
    pub show_collision: bool,
}

impl ModelLibrary {
    pub fn open(root: Option<PathBuf>) -> Self {
        let mut library = Self {
            root,
            cache: cache::root(),
            origins: origins(),
            entries: Vec::new(),
            ignored: Vec::new(),
            selection: None,
            job: None,
            renewed: Vec::new(),
            failures: Vec::new(),
            wanted: HashSet::new(),
            import_asked: false,
            source_asked: false,
            path_typed: None,
            assign_asked: None,
            lods_asked: None,
            lods_edited: false,
            level_file_asked: None,
            distances_changed: false,
            collision_changed: false,
            save_asked: false,
            show_collision: false,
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

    /// Looks for the files again. A model whose files changed is renewed; one whose
    /// text can no longer be read stays as it was.
    pub fn scan(&mut self) {
        let root = self.root.as_deref();
        let found = root.map_or_else(Vec::new, |root| content::files(root, settings::SUFFIX));
        let before = std::mem::take(&mut self.entries);
        self.ignored.clear();
        // Their files may be sound now.
        self.renewed.extend(self.failures.iter().map(|(id, _)| *id));
        for (name, path) in found {
            let mut cast_shadows = true;
            let read = settings::load(&path).and_then(|settings| {
                cast_shadows = settings.cast_shadows;
                match (settings::source_path(&path), &settings.source) {
                    (Some(_), _) => Ok(settings.id),
                    // Listed all the same, for the path to be set right.
                    (None, Some(named)) => {
                        let missing =
                            format!("{name}: The file of its geometry, {named}, is missing.");
                        self.ignored.push(missing);
                        Ok(settings.id)
                    }
                    (None, None) => Err("The file of its geometry is missing.".into()),
                }
            });
            let entry = match read {
                Ok(id) => Entry {
                    name,
                    id,
                    source: source_written(self.root.as_deref(), &path),
                    cast_shadows,
                    stamp: stamps(&path),
                    path,
                },
                Err(error) => {
                    self.ignored.push(format!("{name}: {error}"));
                    let kept = before.iter().find(|entry| entry.path == path);
                    match kept {
                        Some(kept) => kept.clone(),
                        None => continue,
                    }
                }
            };
            match self.name(entry.id) {
                Some(first) => {
                    let ignored = format!("{}: a copy of {first}.", entry.name);
                    self.ignored.push(ignored);
                }
                None => self.entries.push(entry),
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
        // The chosen one is read again if its files changed or left.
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
        self.file(id).map(Path::to_path_buf)
    }

    /// The same, without a copy of it.
    pub fn file(&self, id: ModelId) -> Option<&Path> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(&entry.path)
    }

    /// Whether the copies of a model can cast shadows; those of one that the library lacks
    /// are not held back.
    pub fn casts_shadows(&self, id: ModelId) -> bool {
        let entry = self.entries.iter().find(|entry| entry.id == id);
        entry.is_none_or(|entry| entry.cast_shadows)
    }

    /// The path of the file of the geometry of a model from the content folder.
    pub fn source(&self, id: ModelId) -> Option<&str> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(&entry.source)
    }

    /// The path of the text of a model, to say where its levels' own files are.
    pub fn folder_written(&self, id: ModelId) -> String {
        let path = self.path(id);
        let written = self
            .root
            .as_deref()
            .zip(path.as_deref().and_then(Path::parent))
            .and_then(|(root, folder)| content::lexical(root, folder));
        written.map_or_else(String::new, |folder| format!("{folder}/"))
    }

    /// Chooses the model that the interface shows, if the library has it.
    pub fn select(&mut self, id: ModelId) {
        let known = self.name(id).is_some();
        self.selection = known.then_some(Selection { id, facts: None });
        self.distances_changed = false;
        self.collision_changed = false;
        self.lods_edited = false;
    }

    pub fn selected(&self) -> Option<ModelId> {
        self.selection.as_ref().map(|selection| selection.id)
    }

    /// What is known of the chosen model. The first call reads its file.
    pub fn facts(&mut self) -> Option<Result<&Facts, &str>> {
        let path = self.path(self.selected()?)?;
        let selection = self.selection.as_mut()?;
        let cache = self.cache.as_deref();
        let read = || {
            let settings = settings::load(&path)?;
            let built = cache::build(&path, &settings, cache)?;
            Ok::<_, String>(Facts {
                collision: settings.collision.clone(),
                ..Facts::from(built)
            })
        };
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

    /// Sets what is solid of the chosen model. The scene follows at once, the file once
    /// `save_collision` is called.
    pub fn set_collision(&mut self, collision: Collision) {
        let facts = self.selection.as_mut().and_then(|s| s.facts.as_mut());
        if let Some(Ok(facts)) = facts {
            facts.collision = collision;
            self.collision_changed = true;
            self.show_collision = true;
        }
    }

    pub fn save_collision(&mut self) -> Result<(), String> {
        self.collision_changed = false;
        let Some(Selection {
            id,
            facts: Some(Ok(facts)),
        }) = &self.selection
        else {
            return Ok(());
        };
        let path = self.path(*id).ok_or("The model is missing.")?;
        let mut settings = settings::load(&path)?;
        settings.collision = facts.collision.clone();
        // The materials do not change, so the comments that name them stay.
        write_settings(&settings, &path, &|_| None)?;
        let id = *id;
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.stamp = stamps(&path);
        }
        Ok(())
    }

    /// Changes the settings of the levels of the chosen model, which stay as many as
    /// they are. The model is made anew once `save_lods` is called.
    pub fn edit_lods(&mut self, lods: Vec<Lod>) {
        let facts = self.selection.as_mut().and_then(|s| s.facts.as_mut());
        if let Some(Ok(facts)) = facts {
            facts.lods = lods;
            self.lods_edited = true;
        }
    }

    /// Asks for the levels that were edited to be made.
    pub fn save_lods(&mut self) {
        self.lods_edited = false;
        let facts = self.selection.as_ref().and_then(|s| s.facts.as_ref());
        if let Some(Ok(facts)) = facts {
            self.lods_asked = Some((facts.lods.clone(), facts.distances));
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
        let (id, distances, levels) = (*id, facts.distances, facts.lods.len());
        let path = self.path(id).ok_or("The model is missing.")?;
        let mut settings = settings::load(&path)?;
        // A level of the list that is simplified for where it begins is made again
        // when that moves.
        let remade = settings.lods.iter().enumerate().skip(1).any(|(at, lod)| {
            let before = settings
                .levels_end_m
                .as_ref()
                .and_then(|ends| ends.get(at - 1));
            lod.auto == Some(Auto::Mesh) && before != Some(&distances.ends_m[at - 1])
        });
        if remade {
            let lods = settings.lods.clone();
            return self.set_lods(lods, distances);
        }
        settings.levels_end_m = Some(distances.ends_m[..levels.saturating_sub(1)].to_vec());
        settings.hide_m = Some(distances.hide_m.unwrap_or(0.0));
        settings.cast_shadows = distances.cast_shadows;
        settings.shadow_lod_bias = distances.shadow_lod_bias;
        // The materials do not change, so the comments that name them stay.
        write_settings(&settings, &path, &|_| None)?;
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.stamp = stamps(&path);
            entry.cast_shadows = distances.cast_shadows;
        }
        Ok(())
    }

    /// Gives the chosen model this list of levels, drawn this far. The files of the
    /// levels that leave the list are removed.
    pub fn set_lods(&mut self, lods: Vec<Lod>, distances: Distances) -> Result<(), String> {
        self.change(move |settings, _, _| {
            list(settings, lods, distances);
            Ok(HashMap::new())
        })
    }

    /// Has the level `at` of the chosen model be the finest level of the USD file
    /// `source`: that file if it is in the content folder, or else a copy of it beside
    /// the model. The materials that the model does not have yet go to `deposit`.
    pub fn import_level(
        &mut self,
        at: usize,
        source: &Path,
        mut deposit: Deposit,
    ) -> Result<(), String> {
        let id = self.selected().ok_or("No model is chosen.")?;
        let model_name = self.name(id).ok_or("The model is missing.")?.to_owned();
        let Some(Ok(facts)) = self.facts() else {
            return Err("The model cannot be read.".into());
        };
        let (mut lods, distances) = (facts.lods.clone(), facts.distances);
        let known: Vec<String> = facts.materials.iter().map(|(n, _)| n.clone()).collect();
        let cache = self.cache.clone();
        let root = self.root.clone().ok_or("There is no folder for models.")?;
        let source = source.to_owned();
        let asks = deposit.asks;
        self.change(move |settings, path, asker| {
            let failed = |error| format!("Could not import {}\n\n{error}", source.display());
            let (mut model, alone) =
                usd::import(&source, id, settings.replaced()).map_err(failed)?;
            // Only its finest level is taken.
            model.levels.truncate(1);
            model.made_levels = 0;
            let worn: BTreeSet<u32> = (model.levels[0].parts.iter())
                .map(|part| part.material)
                .collect();
            let new: Vec<usize> = worn
                .into_iter()
                .map(|index| index as usize)
                .filter(|&index| !known.contains(&model.materials[index].name))
                .collect();
            let planned: Vec<Planned> = new
                .iter()
                .map(|&index| Planned::of(&model.materials[index], &model, &model_name))
                .collect::<Result<_, _>>()?;
            let asker = asks.then_some(&asker);
            let mut planned_pictures: HashMap<String, Pictures> = new
                .iter()
                .zip(&planned)
                .map(|(&index, planned)| (model.materials[index].name.clone(), planned.pictures()))
                .collect();
            let planned: Vec<&Planned> = planned.iter().collect();
            let links = import_names::share(&planned, &model_name, &mut deposit, asker)?;
            let mut added = HashMap::new();
            for (index, link) in new.into_iter().zip(links) {
                let material = model.materials[index].clone();
                model.link(index, link);
                if let Some(name) = deposit.name(link) {
                    added.insert(link, name);
                }
                let pictures = planned_pictures.remove(&material.name).unwrap_or_default();
                settings.materials.push(Worn {
                    name: material.name,
                    material: Some(link),
                    pictures,
                });
            }
            let inside = content::relative(&root, &source)
                .and_then(|written| Some((content::within(&root, &written)?, written)));
            let origin = match inside {
                // One of the content is used where it is.
                Some((file, written)) => {
                    cache::keep_model(&file, &model, cache.as_deref());
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    let here = file.parent() == path.parent() && is_own(&model_name, &name);
                    if here {
                        Origin::File(name.into_owned())
                    } else {
                        Origin::Path(written)
                    }
                }
                None => {
                    // A file that takes meshes from other files cannot be kept alone.
                    let extension = if alone {
                        let extension = source.extension().unwrap_or_default();
                        extension.to_string_lossy().to_ascii_lowercase()
                    } else {
                        file::EXTENSION.to_owned()
                    };
                    let name = free_level_file(path, at, &extension);
                    let kept = path.with_file_name(&name);
                    let written = if alone {
                        fs::copy(&source, &kept).map(drop)
                    } else {
                        file::save(&model, &kept)
                    };
                    written
                        .map_err(|error| format!("Could not save {}\n\n{error}", kept.display()))?;
                    if alone {
                        cache::keep_model(&kept, &model, cache.as_deref());
                    }
                    Origin::File(name)
                }
            };
            let lod = lods.get_mut(at).ok_or("The model has no such level.")?;
            lod.auto = None;
            lod.origin = origin;
            list(settings, lods, distances);
            Ok(added)
        })
    }

    /// Has the level `at`, past the finest, be of the file that `text` is the path of
    /// from the content folder, or of no file of its own if `text` is empty.
    pub fn set_level_path(
        &mut self,
        at: usize,
        text: &str,
        deposit: Deposit,
    ) -> Result<(), String> {
        if !text.trim().is_empty() {
            let file = self.typed(text)?;
            return self.import_level(at, &file, deposit);
        }
        let Some(Ok(facts)) = self.facts() else {
            return Err("The model cannot be read.".into());
        };
        let (mut lods, distances) = (facts.lods.clone(), facts.distances);
        let own = facts.source_levels;
        let lod = lods.get_mut(at).ok_or("The model has no such level.")?;
        lod.origin = if at < own {
            Origin::Level(at)
        } else {
            Origin::None
        };
        self.set_lods(lods, distances)
    }

    /// The USD file that a typed path means.
    pub fn typed(&self, text: &str) -> Result<PathBuf, String> {
        let root = self
            .root
            .as_deref()
            .ok_or("There is no folder for models.")?;
        let file = content::typed(root, text);
        check_usd(&file)?;
        Ok(file)
    }

    /// Changes the chosen model on a thread of its own: `change` edits what its text says,
    /// is given where that is, and says what the materials that it added are called.
    /// What the change asks for is made before the text is written, so that reading the
    /// model afterwards does not hold up the interface.
    fn change(
        &mut self,
        change: impl FnOnce(
                &mut Settings,
                &Path,
                Sender<Question>,
            ) -> Result<HashMap<MaterialId, String>, String>
            + Send
            + 'static,
    ) -> Result<(), String> {
        let id = self.selected().ok_or("No model is chosen.")?;
        if self.job.is_some() {
            return Err(BUSY.into());
        }
        let path = self.path(id).ok_or("The model is missing.")?;
        let doing = format!("Changing {}...", self.name(id).unwrap_or_default());
        let cache = self.cache.clone();
        let root = self.root.clone();
        self.work(id, doing, false, move |asker| {
            let mut settings = settings::load(&path)?;
            let before = level_files(&path, &settings);
            let added = change(&mut settings, &path, asker)?;
            cache::build(&path, &settings, cache.as_deref())?;
            write_settings(&settings, &path, &|id| added.get(&id).cloned())?;
            let after = level_files(&path, &settings);
            let left = before.into_iter().filter(|file| !after.contains(file));
            // No text is left out: the model itself may name one of them by its path.
            references::delete(root.as_deref(), Path::new(""), left.collect())
        })
    }

    fn work(
        &mut self,
        id: ModelId,
        doing: String,
        choose: bool,
        work: impl FnOnce(Sender<Question>) -> Result<(), String> + Send + 'static,
    ) -> Result<(), String> {
        let (asker, questions) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("Model import".into())
            .stack_size(WORKER_STACK_BYTES)
            .spawn(move || {
                let _tag = heap::tagged(Tag::Models);
                let _zone = profiler::zone("Import a model");
                work(asker)
            })
            .map_err(|error: io::Error| error.to_string())?;
        self.job = Some(Job {
            doing,
            id,
            choose,
            worker,
            questions,
            question: None,
            called_off: false,
        });
        Ok(())
    }

    /// Takes in what the import asks, if it has just done so.
    pub fn receive_question(&mut self) -> bool {
        let Some(job) = self.job.as_mut().filter(|job| job.question.is_none()) else {
            return false;
        };
        job.question = job.questions.try_recv().ok();
        job.question.is_some()
    }

    /// What the import waits to be told, for the user to choose.
    pub fn question(&mut self) -> Option<&mut Question> {
        self.job.as_mut()?.question.as_mut()
    }

    /// Lets the import go on with the choices of its question, or calls it off.
    pub fn answer(&mut self, go_on: bool) {
        let Some(job) = &mut self.job else {
            return;
        };
        // One that is dropped calls the import off.
        if let Some(question) = job.question.take().filter(|_| go_on) {
            question.answer();
        }
        job.called_off |= !go_on;
    }

    /// Gives a model another name. The scenes know it by its identity, so they keep it.
    pub fn rename(&mut self, id: ModelId, name: &str) -> Result<(), String> {
        let name = file_name(name)?;
        let old = self.path(id).ok_or("The model is missing.")?;
        let current = self.name(id).unwrap_or_default();
        if name == current {
            return Ok(());
        }
        let new = old.with_file_name(format!("{name}{}", settings::SUFFIX));
        let cased = same_name(name, current);
        let taken = self
            .entries
            .iter()
            .any(|entry| entry.id != id && same_name(&entry.name, name));
        let is_there = || new.exists() || settings::own_source(&new).is_some();
        // Windows takes a change of letter case alone for the same file.
        if taken || (!cased && is_there()) {
            return Err(format!("There is already a model named {name}."));
        }
        // The files of its levels have its name too.
        let mut settings = settings::load(&old)?;
        let renames = renamed_levels(&mut settings, current, name);
        if !cased
            && renames
                .iter()
                .any(|(_, to)| new.with_file_name(to).exists())
        {
            return Err(format!("There are already files of a model named {name}."));
        }
        let root = self.root.as_deref();
        if !renames.is_empty() {
            write_settings(&settings, &old, &|_| None)?;
        }
        for (from, to) in &renames {
            let from = old.with_file_name(from);
            if from.is_file() {
                references::rename(root, &from, &new.with_file_name(to))?;
            }
        }
        // A file of geometry of its own has its name.
        let own = settings::own_source(&old).filter(|_| settings.source.is_none());
        if let Some(source) = own {
            let extension = source.extension().unwrap_or_default().to_string_lossy();
            references::rename(root, &source, &settings::beside(&new, &extension))?;
        }
        references::rename(root, &old, &new)?;
        self.scan();
        Ok(())
    }

    /// Adds a copy of a model, with an identity of its own. Returns that.
    pub fn duplicate(&mut self, id: ModelId) -> Result<ModelId, String> {
        let from = self.path(id).ok_or("The model is missing.")?;
        let name = self.name(id).unwrap_or_default().to_owned();
        let to = self.new_path(&name)?;
        let mut settings = settings::load(&from)?;
        settings.id = ModelId::random();
        let failed = |error| format!("Could not copy {}\n\n{error}", from.display());
        // A file that the text names by its path is shared by the two.
        if settings.source.is_none() {
            let source =
                settings::own_source(&from).ok_or("The file of its geometry is missing.")?;
            let extension = source.extension().unwrap_or_default().to_string_lossy();
            fs::copy(&source, settings::beside(&to, &extension)).map_err(failed)?;
        }
        let new_name = content::name_of(&to, settings::SUFFIX).unwrap_or_default();
        for (old, new) in renamed_levels(&mut settings, &name, new_name) {
            let old = from.with_file_name(old);
            if old.is_file() {
                fs::copy(&old, to.with_file_name(new)).map_err(failed)?;
            }
        }
        // The text is copied for its comments, then given its identity.
        fs::copy(&from, &to).map_err(failed)?;
        write_settings(&settings, &to, &|_| None)?;
        self.scan();
        Ok(settings.id)
    }

    /// The text of a new model of that name, or of the first free one after it, at the
    /// top of the content.
    fn new_path(&self, name: &str) -> Result<PathBuf, String> {
        let folder = self.root.as_ref().ok_or("There is no folder for models.")?;
        let taken = |name: &str| {
            let text = folder.join(format!("{name}{}", settings::SUFFIX));
            self.entries
                .iter()
                .any(|entry| same_name(&entry.name, name))
                || settings::own_source(&text).is_some()
        };
        free_path(folder, name, settings::SUFFIX, taken).map(|(_, path)| path)
    }

    /// The files of a model, its text first: those that are its own, not those that it
    /// names by their paths.
    pub fn files_of(&self, id: ModelId) -> Vec<PathBuf> {
        let Some(path) = self.path(id) else {
            return Vec::new();
        };
        let source =
            settings::own_source(&path).filter(|_| settings::named_source(&path).is_none());
        let levels = settings::load(&path)
            .map_or_else(|_| Vec::new(), |settings| level_files(&path, &settings));
        let mut files: Vec<PathBuf> = [Some(path), source].into_iter().flatten().collect();
        files.extend(levels);
        files
    }

    /// Deletes the files of a model.
    pub fn delete(&mut self, id: ModelId) -> Result<(), String> {
        let path = self.path(id).ok_or("The model is missing.")?;
        references::delete(self.root.as_deref(), &path, self.files_of(id))?;
        self.scan();
        Ok(())
    }

    /// Has the material at `index` of the chosen model be a material of the library.
    pub fn assign(
        &mut self,
        index: usize,
        material: MaterialId,
        materials: &MaterialLibrary,
    ) -> Result<(), String> {
        let id = self.selected().ok_or("No model is chosen.")?;
        if self.is_busy(id) {
            return Err("The model is being imported or changed.".into());
        }
        let path = self.path(id).ok_or("The model is missing.")?;
        let names: Vec<String> = match self.facts() {
            Some(Ok(facts)) => facts
                .materials
                .iter()
                .map(|(name, _)| name.clone())
                .collect(),
            _ => return Err("The model cannot be read.".into()),
        };
        let mut settings = settings::load(&path)?;
        // One entry for each material of the source, in its order.
        settings.materials = names
            .into_iter()
            .enumerate()
            .map(|(at, name)| {
                let known = settings.materials.iter().find(|worn| worn.name == name);
                let pictures = known.map(|worn| worn.pictures).unwrap_or_default();
                let material = if at == index {
                    Some(material)
                } else {
                    known.and_then(|worn| worn.material)
                };
                Worn {
                    name,
                    material,
                    pictures,
                }
            })
            .collect();
        let name_of = |id| materials.name(id).map(str::to_owned);
        write_settings(&settings, &path, &name_of)?;
        self.scan();
        Ok(())
    }

    /// The names of the models that refer to a material of the library.
    pub fn users(&self, material: MaterialId) -> Vec<String> {
        let refers = |entry: &&Entry| {
            settings::load(&entry.path).is_ok_and(|settings| {
                let mut worn = settings.materials.iter();
                worn.any(|worn| worn.material == Some(material))
            })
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

    /// What is being imported or changed, if something is.
    pub fn working(&self) -> Option<&str> {
        self.job.as_ref().map(|job| job.doing.as_str())
    }

    /// Adds the model of a USD file, under the name of the file or the first free
    /// one after it. Its materials go to `deposit`.
    pub fn import(&mut self, source: &Path, deposit: Deposit) -> Result<(), String> {
        if self.job.is_some() {
            return Err(BUSY.into());
        }
        let folder = self.root.as_ref().ok_or("There is no folder for models.")?;
        fs::create_dir_all(folder)
            .map_err(|error| format!("Could not make {}\n\n{error}", folder.display()))?;
        let stem = source.file_stem().unwrap_or_default().to_string_lossy();
        let target = self.new_path(&stem)?;
        let source = source.to_owned();
        self.start(source, target, ModelId::random(), deposit, Keep::Copy)
    }

    /// Reads the USD file of the chosen model again: the one that it names, or else
    /// the one that it was imported from, if it is still there, or else its own. It
    /// keeps its identity, its name and its distances, and the materials of the
    /// library that it refers to.
    pub fn import_again(&mut self, deposit: Deposit) -> Result<(), String> {
        let id = self.selected().ok_or("No model is chosen.")?;
        if self.job.is_some() {
            return Err(BUSY.into());
        }
        let path = self.path(id).ok_or("The model is missing.")?;
        let named = settings::named_source(&path).is_some();
        let origin = (self.origins.as_deref())
            .and_then(|folder| fs::read_to_string(origin_file(folder, id)).ok())
            .map(PathBuf::from)
            .filter(|origin| !named && origin.is_file());
        let source = origin
            .or_else(|| {
                let source = settings::source_path(&path)?;
                check_usd(&source).is_ok().then_some(source)
            })
            .ok_or("There is no USD file of this model to read again.")?;
        let keep = if named { Keep::Chosen } else { Keep::Copy };
        self.start(source, path, id, deposit, keep)
    }

    /// Has the finest level of the chosen model, and with it the levels that come from
    /// its file, be those of the USD file `source`: that file if it is in the content
    /// folder, or else a copy of it beside the model.
    pub fn set_source(&mut self, source: &Path, deposit: Deposit) -> Result<(), String> {
        let id = self.selected().ok_or("No model is chosen.")?;
        if self.job.is_some() {
            return Err(BUSY.into());
        }
        check_usd(source)?;
        let path = self.path(id).ok_or("The model is missing.")?;
        self.start(source.to_owned(), path, id, deposit, Keep::Chosen)
    }

    fn start(
        &mut self,
        source: PathBuf,
        target: PathBuf,
        id: ModelId,
        mut deposit: Deposit,
        keep: Keep,
    ) -> Result<(), String> {
        let root = self.root.clone().ok_or("There is no folder for models.")?;
        let file = source.file_name().unwrap_or_default().to_string_lossy();
        let file = file.into_owned();
        let cache = self.cache.clone();
        let origins = self.origins.clone();
        let work = move |asker: Sender<Question>| {
            // What the model referred to before an import again, if it did.
            let before = settings::load(&target).ok();
            let replaced = before.as_ref().map_or_else(Vec::new, Settings::replaced);
            let (mut model, alone) = usd::import(&source, id, replaced)
                .map_err(|error| format!("Could not import {}\n\n{error}", source.display()))?;
            let worn = before.as_ref().map(|before| before.materials.clone());
            let name = content::name_of(&target, settings::SUFFIX).unwrap_or("model");
            let asker = deposit.asks.then_some(&asker);
            let reread = Reread {
                before: worn.unwrap_or_default(),
                others: worn_by_others(&root, &target),
                // The one that is read, and the one that the model was read from.
                file_names: [Some(source.clone()), settings::source_path(&target)]
                    .into_iter()
                    .flatten()
                    .filter_map(|path| Some(path.file_name()?.to_string_lossy().into_owned()))
                    .collect(),
            };
            let pictures = share_materials(&mut model, name, reread, &mut deposit, asker)?;
            let failed = |error| format!("Could not save {}\n\n{error}", target.display());
            let extension = source.extension().unwrap_or_default().to_string_lossy();
            let extension = extension.to_ascii_lowercase();
            let inside = content::relative(&root, &source).is_some();
            // A file that was chosen in the content folder is read where it is, with
            // the files that it takes meshes from.
            let in_place = matches!(keep, Keep::Chosen) && inside;
            let whole = alone || in_place;
            if !whole {
                model.warnings.push(
                    "The file takes meshes from other files, so only what was imported \
                     is kept. A .usdz file can be kept as it is."
                        .into(),
                );
            }
            let extension = if whole { &extension } else { file::EXTENSION };
            let kept = match keep {
                // Its own file, beside its text.
                Keep::Copy => settings::beside(&target, extension),
                Keep::Chosen => {
                    let folder = target.parent().unwrap_or(&root);
                    let of_another =
                        |copy: &Path| content::is_of_another(copy, settings::SUFFIX, &target);
                    if whole {
                        content::bring_in(&root, &source, folder, of_another)?
                    } else {
                        let stem = source.file_stem().unwrap_or_default().to_string_lossy();
                        let suffix = format!(".{extension}");
                        free_path(folder, &stem, &suffix, |name| {
                            of_another(&folder.join(format!("{name}{suffix}")))
                        })?
                        .1
                    }
                }
            };
            if matches!(keep, Keep::Copy) {
                let named = references::named_by_others(&root, None);
                for extension in settings::SOURCES {
                    let other = settings::beside(&target, extension);
                    let is_named = named
                        .iter()
                        .any(|named| references::same_file(named, &other));
                    if other != kept && other != source && !is_named && other.is_file() {
                        fs::remove_file(other).map_err(failed)?;
                    }
                }
            }
            if !whole {
                file::save(&model, &kept).map_err(failed)?;
            } else if matches!(keep, Keep::Copy) && kept != source {
                fs::copy(&source, &kept).map_err(failed)?;
            }
            if let Some(folder) = origins.as_deref() {
                match keep {
                    Keep::Copy if kept != source => remember_origin(folder, id, &source),
                    Keep::Copy => {}
                    // What was chosen is what is read again.
                    Keep::Chosen => forget_origin(folder, id),
                }
            }
            if whole {
                cache::keep_model(&kept, &model, cache.as_deref());
            }
            let listed = before.as_ref().is_some_and(|b| !b.lods.is_empty());
            if let Some(before) = before.as_ref().filter(|_| !listed) {
                before.space(&mut model);
            }
            let mut settings = Settings::of(&model);
            for worn in &mut settings.materials {
                let read = pictures.iter().find(|(name, _)| *name == worn.name);
                worn.pictures = read.map_or_else(Default::default, |(_, pictures)| *pictures);
            }
            if let Some(before) = before {
                settings.billboard_lod = before.billboard_lod;
                settings.cast_shadows = before.cast_shadows;
                settings.shadow_lod_bias = before.shadow_lod_bias;
                // The list of levels stays, with its distances and with the materials
                // that only its files have.
                if listed {
                    settings.levels_end_m = before.levels_end_m;
                    settings.hide_m = before.hide_m;
                    for worn in before.materials {
                        if !settings.materials.iter().any(|w| w.name == worn.name) {
                            settings.materials.push(worn);
                        }
                    }
                    settings.lods = before.lods;
                }
            }
            // The file of its name beside the text needs no path.
            let own = settings::own_source(&target);
            if !own.is_some_and(|own| references::same_file(&own, &kept)) {
                let named = content::lexical(&root, &kept).ok_or("The file is not there.")?;
                settings.source = Some(named);
            }
            let name_of = |id| deposit.name(id);
            write_settings(&settings, &target, &name_of)
        };
        self.work(id, format!("Importing {file}..."), true, work)
    }

    /// Takes in an import that has ended, and shows its model. `None` while there is
    /// none, and for one that was called off. Call it every frame.
    pub fn finish_import(&mut self) -> Option<Result<(), String>> {
        let job = self.job.take_if(|job| job.worker.is_finished())?;
        if job.called_off {
            return None;
        }
        let failed = format!("{}\n\nThe reader failed.", job.doing);
        let result = job.worker.join().unwrap_or(Err(failed));
        if result.is_ok() {
            self.scan();
            // What changed it may not be the one that is chosen now.
            if job.choose || self.selected() == Some(job.id) {
                self.select(job.id);
            }
            self.renewed.push(job.id);
        }
        Some(result)
    }

    /// Has the renderer load the models of the library that the entities, the biomes of
    /// the map or the preview show, and let go of the others; the same for the biome of
    /// the test patch, which has models of its own, while there is one. Call it every
    /// frame.
    pub fn serve(
        &mut self,
        models: &mut Models,
        patch: Option<(&mut Models, &Biome)>,
        shown: &[ModelInstance],
        ground: &Ground,
        previewed: Option<ModelId>,
    ) {
        let renewed = std::mem::take(&mut self.renewed);
        let shown = shown.iter().map(|instance| instance.model);
        let mut wanted = std::mem::take(&mut self.wanted);
        self.load(
            models,
            shown
                .chain(ground.trees().map(|tree| tree.model))
                .chain(ground.undergrowth().map(|bush| bush.model))
                .chain(previewed),
            &renewed,
            &mut wanted,
        );
        self.failures.clear();
        let failed = (wanted.iter()).filter_map(|&id| Some((id, models.failure(id)?.to_owned())));
        self.failures.extend(failed);
        if let Some((models, biome)) = patch {
            self.load(models, biome.models(), &renewed, &mut wanted);
        }
        self.wanted = wanted;
    }

    /// Puts into `wanted` the models of `asked` that the library has, and loads them.
    fn load(
        &self,
        models: &mut Models,
        asked: impl Iterator<Item = ModelId>,
        renewed: &[ModelId],
        wanted: &mut HashSet<ModelId>,
    ) {
        wanted.clear();
        wanted.extend(asked.filter(|&id| self.name(id).is_some()));
        models.keep(|id| wanted.contains(&id));
        for &id in wanted.iter() {
            if !models.knows(id) || renewed.contains(&id) {
                if let Some(path) = self.path(id) {
                    models.load(id, path);
                }
            }
        }
        // What is being changed is not in the file.
        if let Some(Selection {
            id,
            facts: Some(Ok(facts)),
        }) = &self.selection
        {
            models.set_distances(*id, facts.distances);
            models.set_collision(*id, &facts.collision);
        }
    }

    /// Why a model of the scene is not drawn, if its file could not be read.
    pub fn failure(&self, id: ModelId) -> Option<&str> {
        let (_, why) = self.failures.iter().find(|(failed, _)| *failed == id)?;
        Some(why)
    }
}

fn write_settings(
    settings: &Settings,
    path: &Path,
    name_of: &dyn Fn(MaterialId) -> Option<String>,
) -> Result<(), String> {
    settings::save(settings, path, name_of)
        .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))
}

/// Has the text have this list of levels, drawn this far.
fn list(settings: &mut Settings, lods: Vec<Lod>, distances: Distances) {
    settings.levels_end_m = Some(distances.ends_m[..lods.len().saturating_sub(1)].to_vec());
    settings.lods = lods;
    settings.billboard_lod = None;
    settings.hide_m = Some(distances.hide_m.unwrap_or(0.0));
    settings.cast_shadows = distances.cast_shadows;
    settings.shadow_lod_bias = distances.shadow_lod_bias;
}

/// What a model said of its materials before its file is read again, if it did, and
/// what tells which of their textures take the new pictures (`import_names::refresh`).
struct Reread {
    before: Vec<Worn>,
    /// The materials that other models wear.
    others: HashSet<MaterialId>,
    file_names: Vec<String>,
}

/// The materials of the library that the models of the content folder wear, without
/// the one of `target`.
fn worn_by_others(root: &Path, target: &Path) -> HashSet<MaterialId> {
    content::files(root, settings::SUFFIX)
        .into_iter()
        .filter(|(_, path)| !references::same_file(path, target))
        .filter_map(|(_, path)| settings::load(&path).ok())
        .flat_map(|settings| settings.materials)
        .filter_map(|worn| worn.material)
        .collect()
}

/// Has each material of an imported model be a material of the library: the one that
/// the model called the same before, if the library still has it, so that what was
/// changed in it stays, with the pictures of the file that changed, or else one that
/// holds what the file says, as `share` chooses it. `name` is the one of the model, for
/// the materials that the file does not name. Returns the pictures of the file for each.
fn share_materials(
    model: &mut Model,
    name: &str,
    reread: Reread,
    deposit: &mut Deposit,
    asker: Option<&Sender<Question>>,
) -> Result<Vec<(String, Pictures)>, String> {
    let mut before = reread.before;
    let kept: Vec<Option<Worn>> = model
        .materials
        .iter()
        .map(|material| {
            before
                .iter()
                .position(|old| old.name == material.name)
                .map(|at| before.remove(at))
                .filter(|old| old.material.is_some_and(|id| deposit.has(id)))
        })
        .collect();
    let planned: Vec<Planned> = (model.materials.iter())
        .map(|material| Planned::of(material, model, name))
        .collect::<Result<_, _>>()?;
    let pictures: Vec<(String, Pictures)> = (model.materials.iter().zip(&planned).zip(&kept))
        .map(|((material, planned), kept)| {
            let mut pictures = planned.pictures();
            // What could not be read this time was read before.
            if let Some(old) = kept {
                for (picture, old) in pictures.iter_mut().zip(old.pictures) {
                    *picture = picture.or(old);
                }
            }
            (material.name.clone(), pictures)
        })
        .collect();
    let mut new = Vec::new();
    let mut old = Vec::new();
    for (planned, kept) in planned.iter().zip(&kept) {
        match kept.as_ref().and_then(|kept| Some((kept, kept.material?))) {
            Some((kept, id)) => old.push(Kept {
                id,
                planned,
                before: kept.pictures,
            }),
            None => new.push(planned),
        }
    }
    // The question about names comes first: calling the import off writes nothing.
    let mut new = import_names::share(&new, name, deposit, asker)?.into_iter();
    let (old, remarks) =
        import_names::refresh(&old, name, &reread.file_names, &reread.others, deposit)?;
    model.warnings.extend(remarks);
    let mut old = old.into_iter();
    for (index, kept) in kept.into_iter().enumerate() {
        let link = if kept.is_some() {
            old.next()
        } else {
            new.next()
        };
        model.link(index, link.ok_or("A material is missing.")?);
    }
    Ok(pictures)
}
