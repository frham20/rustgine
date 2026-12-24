//! The library of materials: one `.rgmaterial` file each, in a folder of the user's.
//! The one that is chosen is edited in memory, where the views follow it at once, and
//! written as soon as a change is made.

use super::file_name::file_name;
use crate::{
    ecs::id::MaterialId,
    materials::{self, file, Map, Params, Pbr, Slot},
    renderer::Models,
};
use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

/// The name of a new material.
const NEW_NAME: &str = "Material";

/// The model that the preview of a material wears it on. It is in no file.
pub static PREVIEW_SPHERE: LazyLock<crate::ecs::id::ModelId> =
    LazyLock::new(crate::ecs::id::ModelId::random);

/// A material of the library.
#[derive(Clone)]
pub struct Entry {
    /// The name of the file, without its extension.
    pub name: String,
    pub id: MaterialId,
    /// What `Pbr::content` says of it.
    content: u64,
}

struct Selection {
    id: MaterialId,
    /// Read when it is first asked for. Why the file could not be, if it could not.
    material: Option<Result<Pbr, String>>,
}

pub struct MaterialLibrary {
    /// `RG_MATERIALS`, or `Rustgine\materials` in the user's configuration folder.
    folder: Option<PathBuf>,
    /// By name.
    entries: Vec<Entry>,
    /// The files of the folder that are not listed: damaged, or copies of another.
    ignored: Vec<String>,
    selection: Option<Selection>,
    /// Materials whose files changed, for the renderer to load again.
    renewed: Vec<MaterialId>,
    /// The chosen material is not in its file yet.
    pub changed: bool,
    /// Asks for it to be saved, between frames.
    pub save_asked: bool,
    /// Asks for the dialog that chooses the picture of a slot, between frames.
    pub picture_asked: Option<Slot>,
    /// Asks for the picture of a slot to be taken away, between frames.
    pub clear_asked: Option<Slot>,
}

/// Where an import puts the materials that it makes, on its own thread.
pub struct Deposit {
    folder: PathBuf,
    entries: Vec<Entry>,
}

/// The file of a new material of that name, or of the first free one after it, and the
/// name that it has.
fn free_path(folder: &Path, name: &str) -> Result<(String, PathBuf), String> {
    (1..)
        .map(|number| match number {
            1 => name.to_owned(),
            _ => format!("{name} {number}"),
        })
        .map(|name| {
            let path = folder.join(format!("{name}.{}", file::EXTENSION));
            (name, path)
        })
        .find(|(_, path)| !path.exists())
        .ok_or_else(|| "There is no free name.".into())
}

/// Whether `name` is `base`, or `base` with the number that a taken name gets.
fn is_named_after(name: &str, base: &str) -> bool {
    let (name, base) = (name.to_lowercase(), base.to_lowercase());
    name.strip_prefix(&base).is_some_and(|rest| {
        rest.is_empty()
            || rest
                .strip_prefix(' ')
                .is_some_and(|number| number.parse::<u32>().is_ok())
    })
}

/// What a model calls a material, made fit for the name of a file.
fn fit_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    file_name(name.trim_end_matches(['.', ' '])).map_or_else(|_| NEW_NAME.into(), str::to_owned)
}

impl Deposit {
    pub fn has(&self, id: MaterialId) -> bool {
        self.entries.iter().any(|entry| entry.id == id)
    }

    /// The material of the library that is the same as this one and is named after
    /// `name`, or else a new one under that name, or the first free one after it.
    pub fn add(&mut self, name: &str, material: &Pbr) -> Result<MaterialId, String> {
        let name = fit_name(name);
        let content = material.content();
        let known = self
            .entries
            .iter()
            .find(|entry| entry.content == content && is_named_after(&entry.name, &name));
        if let Some(known) = known {
            return Ok(known.id);
        }
        let (name, path) = free_path(&self.folder, &name)?;
        let id = MaterialId::random();
        file::save(id, material, &path)
            .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
        self.entries.push(Entry { name, id, content });
        Ok(id)
    }
}

impl MaterialLibrary {
    pub fn open() -> Self {
        let folder = env::var_os("RG_MATERIALS").map(PathBuf::from).or_else(|| {
            env::var_os("APPDATA").map(|base| PathBuf::from(base).join("Rustgine/materials"))
        });
        let mut library = Self {
            folder,
            entries: Vec::new(),
            ignored: Vec::new(),
            selection: None,
            renewed: Vec::new(),
            changed: false,
            save_asked: false,
            picture_asked: None,
            clear_asked: None,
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

    /// Reads the folder again. There is none until a first material is made.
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
        for (name, path) in found {
            match file::load_header(&path) {
                Ok(header) => match self.name(header.id) {
                    Some(first) => {
                        let ignored = format!("{name}: a copy of {first}.");
                        self.ignored.push(ignored);
                    }
                    None => self.entries.push(Entry {
                        name,
                        id: header.id,
                        content: header.content,
                    }),
                },
                Err(error) => self.ignored.push(format!("{name}: {error}")),
            }
        }
        if let Some(id) = self.selection.take().map(|selection| selection.id) {
            self.select(id);
        }
    }

    /// Reads the folder and every file that is drawn again.
    pub fn read_again(&mut self) {
        self.renewed
            .extend(self.entries.iter().map(|entry| entry.id));
        self.scan();
    }

    /// The name of a material, `None` if the library does not have it.
    pub fn name(&self, id: MaterialId) -> Option<&str> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(&entry.name)
    }

    fn path(&self, id: MaterialId) -> Option<PathBuf> {
        let file = format!("{}.{}", self.name(id)?, file::EXTENSION);
        Some(self.folder.as_ref()?.join(file))
    }

    /// Chooses the material that the interface shows, if the library has it.
    pub fn select(&mut self, id: MaterialId) {
        let known = self.name(id).is_some();
        self.selection = known.then_some(Selection { id, material: None });
        self.changed = false;
    }

    pub fn selected(&self) -> Option<MaterialId> {
        self.selection.as_ref().map(|selection| selection.id)
    }

    /// The chosen material. The first call reads its file.
    pub fn material(&mut self) -> Option<Result<&Pbr, &str>> {
        let path = self.path(self.selected()?)?;
        let selection = self.selection.as_mut()?;
        let read = || file::load(&path).map(|(_, material)| material);
        let material = selection.material.get_or_insert_with(read);
        Some(material.as_ref().map_err(|error| error.as_str()))
    }

    fn edited(&mut self) -> Option<&mut Pbr> {
        self.selection.as_mut()?.material.as_mut()?.as_mut().ok()
    }

    /// Changes the numbers of the chosen material. The views follow at once, the file
    /// once `save` is called.
    pub fn set_params(&mut self, params: Params) {
        if let Some(material) = self.edited() {
            material.params = params.clamped();
            self.changed = true;
        }
    }

    /// Chooses the channel that a slot of one value reads.
    pub fn set_channel(&mut self, slot: Slot, channel: u8) {
        let map = self
            .edited()
            .and_then(|material| material.maps[slot as usize].as_mut());
        if let Some(map) = map {
            map.channel = channel;
            self.changed = true;
            self.save_asked = true;
        }
    }

    /// Gives a slot of the chosen material the picture of a file, or takes it away.
    pub fn set_picture(&mut self, slot: Slot, path: Option<&Path>) -> Result<(), String> {
        let map = match path {
            Some(path) => Some(Map::read(path, slot).map_err(|error| {
                format!("Could not read the picture {}\n\n{error}", path.display())
            })?),
            None => None,
        };
        // It is read before it is changed.
        self.material();
        if let Some(material) = self.edited() {
            material.set_map(slot, map);
            self.save()?;
        }
        Ok(())
    }

    /// Writes the chosen material, and has the views load its file again.
    pub fn save(&mut self) -> Result<(), String> {
        self.changed = false;
        let Some(Selection {
            id,
            material: Some(Ok(material)),
        }) = &self.selection
        else {
            return Ok(());
        };
        let id = *id;
        let path = self.path(id).ok_or("The material is missing.")?;
        file::save(id, material, &path)
            .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
        let content = material.content();
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.content = content;
        }
        self.renewed.push(id);
        Ok(())
    }

    /// Adds a material without pictures. Returns its identity.
    pub fn add(&mut self) -> Result<MaterialId, String> {
        self.write_new(NEW_NAME, &Pbr::default())
    }

    fn write_new(&mut self, name: &str, material: &Pbr) -> Result<MaterialId, String> {
        let folder = self.made_folder()?;
        let (_, path) = free_path(&folder, name)?;
        let id = MaterialId::random();
        file::save(id, material, &path)
            .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
        self.scan();
        Ok(id)
    }

    fn made_folder(&self) -> Result<PathBuf, String> {
        let folder = self
            .folder
            .clone()
            .ok_or("There is no folder for materials.")?;
        fs::create_dir_all(&folder)
            .map_err(|error| format!("Could not make {}\n\n{error}", folder.display()))?;
        Ok(folder)
    }

    /// What an import needs to add materials.
    pub fn deposit(&self) -> Result<Deposit, String> {
        Ok(Deposit {
            folder: self.made_folder()?,
            entries: self.entries.clone(),
        })
    }

    /// Gives a material another name. The models know it by its identity, so they keep it.
    pub fn rename(&mut self, id: MaterialId, name: &str) -> Result<(), String> {
        let name = file_name(name)?;
        let old = self.path(id).ok_or("The material is missing.")?;
        let current = self.name(id).unwrap_or_default();
        if name == current {
            return Ok(());
        }
        let new = old.with_file_name(format!("{name}.{}", file::EXTENSION));
        // Windows takes a change of letter case alone for the same file.
        if new.exists() && name.to_lowercase() != current.to_lowercase() {
            return Err(format!("There is already a material named {name}."));
        }
        fs::rename(&old, &new)
            .map_err(|error| format!("Could not rename {}\n\n{error}", old.display()))?;
        self.scan();
        Ok(())
    }

    /// Adds a copy of a material, with an identity of its own. Returns that.
    pub fn duplicate(&mut self, id: MaterialId) -> Result<MaterialId, String> {
        let from = self.path(id).ok_or("The material is missing.")?;
        let name = self.name(id).unwrap_or_default().to_owned();
        let (_, material) = file::load(&from)
            .map_err(|error| format!("Could not open {}\n\n{error}", from.display()))?;
        self.write_new(&name, &material)
    }

    /// Deletes the file of a material. The models that have it are then drawn plain.
    pub fn delete(&mut self, id: MaterialId) -> Result<(), String> {
        let path = self.path(id).ok_or("The material is missing.")?;
        fs::remove_file(&path)
            .map_err(|error| format!("Could not delete {}\n\n{error}", path.display()))?;
        self.renewed.push(id);
        self.scan();
        Ok(())
    }

    /// Has the renderer load the materials that its models refer to and the one that the
    /// preview shows, and let go of the others; the same for the models of the test patch
    /// of the biome editor, while there is one. Call it every frame, after the models.
    pub fn serve(
        &mut self,
        models: &mut Models,
        patch: Option<&mut Models>,
        previewed: Option<MaterialId>,
    ) {
        if previewed.is_some() && !models.knows(*PREVIEW_SPHERE) {
            models.add(materials::preview_sphere(*PREVIEW_SPHERE));
        }
        let renewed = std::mem::take(&mut self.renewed);
        self.load(models, previewed, &renewed);
        if let Some(patch) = patch {
            self.load(patch, None, &renewed);
        }
    }

    fn load(&self, models: &mut Models, previewed: Option<MaterialId>, renewed: &[MaterialId]) {
        let mut wanted: HashSet<MaterialId> = models.linked_materials().collect();
        wanted.extend(previewed);
        models.keep_materials(|id| wanted.contains(&id));
        for &id in &wanted {
            let path = self.path(id);
            let stale = !models.knows_material(id)
                || renewed.contains(&id)
                || (path.is_some() && models.lacks_material(id));
            if stale {
                match path {
                    Some(path) => models.load_material(id, path),
                    None => models.miss_material(id),
                }
            }
        }
        // The numbers that are being changed are not in the file.
        if let Some(Selection {
            id,
            material: Some(Ok(material)),
        }) = &self.selection
        {
            models.set_params(*id, material.params);
        }
    }
}
