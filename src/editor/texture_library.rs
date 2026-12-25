//! The library of textures: one `.rgtexture` file each, in a folder of the user's. The
//! one that is chosen is edited in memory, and written as soon as a change is made; the
//! renderer then loads its file again.

use super::file_name::{file_name, fit_name, free_path};
use crate::{
    ecs::id::TextureId,
    textures::{self, file, Kind, Texture, TextureFile, TextureFiles},
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The name of a texture whose own cannot name a file.
const NEW_NAME: &str = "Texture";

/// A texture of the library.
#[derive(Clone)]
pub struct Entry {
    /// The name of the file, without its extension.
    pub name: String,
    pub id: TextureId,
    pub kind: Kind,
    /// What `Texture::content` says of it.
    content: u64,
}

struct Selection {
    id: TextureId,
    /// Read when it is first asked for. Why the file could not be, if it could not.
    texture: Option<Result<Texture, String>>,
}

pub struct TextureLibrary {
    /// `RG_TEXTURES`, or `Rustgine\textures` in the user's configuration folder.
    folder: Option<PathBuf>,
    /// By name.
    entries: Vec<Entry>,
    /// The files of the folder that are not listed: damaged, or copies of another.
    ignored: Vec<String>,
    selection: Option<Selection>,
    /// Where the files are, as the renderer takes them.
    files: Arc<TextureFiles>,
    /// The last revision that was given to a file.
    revision: u64,
    /// The chosen texture is not in its file yet.
    pub changed: bool,
    /// Asks for it to be saved, between frames.
    pub save_asked: bool,
    /// Asks for the dialog that chooses a picture to make a texture of, between frames.
    pub import_asked: bool,
    /// Asks for the dialog that chooses another picture for the chosen texture.
    pub replace_asked: bool,
}

/// Where an import puts the textures that it makes, on its own thread.
#[derive(Clone)]
pub struct Deposit {
    folder: PathBuf,
    entries: Vec<Entry>,
}

impl Deposit {
    /// One of an empty folder.
    #[cfg(test)]
    pub fn in_folder(folder: PathBuf) -> Self {
        Self {
            folder,
            entries: Vec::new(),
        }
    }

    /// The texture of the library that holds the same as this one, or else a new one
    /// under `name`, or the first free one after it.
    pub fn add(&mut self, name: &str, texture: &Texture) -> Result<TextureId, String> {
        let content = texture.content();
        match self.entries.iter().find(|entry| entry.content == content) {
            Some(known) => Ok(known.id),
            None => self.add_new(name, texture),
        }
    }

    /// A new texture under `name`, or the first free one after it.
    fn add_new(&mut self, name: &str, texture: &Texture) -> Result<TextureId, String> {
        let name = fit_name(name, NEW_NAME);
        let (name, path) = free_path(&self.folder, &name, file::EXTENSION)?;
        let id = TextureId::random();
        file::save(id, texture, &path)
            .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
        self.entries.push(Entry {
            name,
            id,
            kind: texture.kind,
            content: texture.content(),
        });
        Ok(id)
    }
}

impl TextureLibrary {
    pub fn open() -> Self {
        let folder = env::var_os("RG_TEXTURES").map(PathBuf::from).or_else(|| {
            env::var_os("APPDATA").map(|base| PathBuf::from(base).join("Rustgine/textures"))
        });
        let mut library = Self {
            folder,
            entries: Vec::new(),
            ignored: Vec::new(),
            selection: None,
            files: Arc::default(),
            revision: 0,
            changed: false,
            save_asked: false,
            import_asked: false,
            replace_asked: false,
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

    /// Where the files of the textures are, for the renderer.
    pub fn files(&self) -> &Arc<TextureFiles> {
        &self.files
    }

    /// Reads the folder again. There is none until a first texture is made.
    pub fn scan(&mut self) {
        let found = self
            .folder
            .as_ref()
            .and_then(|folder| fs::read_dir(folder).ok());
        let mut found: Vec<(String, PathBuf)> = found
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
        let mut files = TextureFiles::new();
        for (name, path) in found {
            match file::load_header(&path) {
                Ok(header) => match self.name(header.id) {
                    Some(first) => {
                        let ignored = format!("{name}: a copy of {first}.");
                        self.ignored.push(ignored);
                    }
                    None => {
                        // A file that was there keeps its revision.
                        let revision = match self.files.get(&header.id) {
                            Some(known) => known.revision,
                            None => {
                                self.revision += 1;
                                self.revision
                            }
                        };
                        files.insert(header.id, TextureFile { path, revision });
                        self.entries.push(Entry {
                            name,
                            id: header.id,
                            kind: header.kind,
                            content: header.content,
                        });
                    }
                },
                Err(error) => self.ignored.push(format!("{name}: {error}")),
            }
        }
        self.files = Arc::new(files);
        if let Some(id) = self.selection.take().map(|selection| selection.id) {
            self.select(id);
        }
    }

    /// Reads the folder and every file that is drawn again.
    pub fn read_again(&mut self) {
        self.files = Arc::default();
        self.scan();
    }

    /// The name of a texture, `None` if the library does not have it.
    pub fn name(&self, id: TextureId) -> Option<&str> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(&entry.name)
    }

    fn path(&self, id: TextureId) -> Option<PathBuf> {
        let file = format!("{}.{}", self.name(id)?, file::EXTENSION);
        Some(self.folder.as_ref()?.join(file))
    }

    /// Chooses the texture that the interface shows, if the library has it.
    pub fn select(&mut self, id: TextureId) {
        let known = self.name(id).is_some();
        self.selection = known.then_some(Selection { id, texture: None });
        self.changed = false;
    }

    pub fn selected(&self) -> Option<TextureId> {
        self.selection.as_ref().map(|selection| selection.id)
    }

    /// The chosen texture. The first call reads its file.
    pub fn texture(&mut self) -> Option<Result<&Texture, &str>> {
        let path = self.path(self.selected()?)?;
        let selection = self.selection.as_mut()?;
        let read = || file::load(&path).map(|(_, texture)| texture);
        let texture = selection.texture.get_or_insert_with(read);
        Some(texture.as_ref().map_err(|error| error.as_str()))
    }

    /// The chosen texture, if it was read.
    pub fn facts(&self) -> Option<&Texture> {
        self.selection.as_ref()?.texture.as_ref()?.as_ref().ok()
    }

    /// Changes the chosen texture, which `save` then writes. `texture` is the one that
    /// `texture()` gave, with other settings.
    pub fn set(&mut self, texture: Texture) {
        if let Some(selection) = &mut self.selection {
            selection.texture = Some(Ok(texture));
            self.changed = true;
        }
    }

    /// Writes the chosen texture, and has the renderer load its file again.
    pub fn save(&mut self) -> Result<(), String> {
        self.changed = false;
        let Some(Selection {
            id,
            texture: Some(Ok(texture)),
        }) = &self.selection
        else {
            return Ok(());
        };
        let id = *id;
        let path = self.path(id).ok_or("The texture is missing.")?;
        file::save(id, texture, &path)
            .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
        let (kind, content) = (texture.kind, texture.content());
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            (entry.kind, entry.content) = (kind, content);
        }
        self.revision += 1;
        if let Some(file) = Arc::make_mut(&mut self.files).get_mut(&id) {
            file.revision = self.revision;
        }
        Ok(())
    }

    /// Gives the chosen texture the picture of another file. It keeps its identity and
    /// its settings, so the materials wear the new picture.
    pub fn replace(&mut self, source: &Path) -> Result<(), String> {
        let Some(Ok(old)) = self.texture() else {
            return Ok(());
        };
        let (kind, compression) = (old.kind, old.compression);
        let (mipmaps, coverage) = (old.mipmaps, old.coverage);
        let mut texture = Texture::read(source, |_| kind).map_err(|error| {
            format!("Could not read the picture {}\n\n{error}", source.display())
        })?;
        texture.compression = compression;
        texture.mipmaps = mipmaps;
        texture.coverage = coverage;
        self.set(texture);
        self.save()
    }

    /// What an import needs to add textures.
    pub fn deposit(&self) -> Result<Deposit, String> {
        let folder = self
            .folder
            .clone()
            .ok_or("There is no folder for textures.")?;
        fs::create_dir_all(&folder)
            .map_err(|error| format!("Could not make {}\n\n{error}", folder.display()))?;
        Ok(Deposit {
            folder,
            entries: self.entries.clone(),
        })
    }

    /// Makes a texture of a picture, under the name of its file, or finds the one that
    /// holds the same. Its kind is the one that `kind` finds for the picture.
    pub fn import(
        &mut self,
        source: &Path,
        kind: impl FnOnce(&str, &crate::models::model::Picture) -> Kind,
    ) -> Result<TextureId, String> {
        let stem = source.file_stem().unwrap_or_default().to_string_lossy();
        let texture = Texture::read(source, |picture| kind(&stem, picture)).map_err(|error| {
            format!("Could not read the picture {}\n\n{error}", source.display())
        })?;
        let id = self.deposit()?.add(&stem, &texture)?;
        self.scan();
        Ok(id)
    }

    /// The same with the kind that the name and the picture suggest.
    pub fn import_guessed(&mut self, source: &Path) -> Result<TextureId, String> {
        self.import(source, textures::guess_kind)
    }

    /// Gives a texture another name. The materials know it by its identity, so they
    /// keep it.
    pub fn rename(&mut self, id: TextureId, name: &str) -> Result<(), String> {
        let name = file_name(name)?;
        let old = self.path(id).ok_or("The texture is missing.")?;
        let current = self.name(id).unwrap_or_default();
        if name == current {
            return Ok(());
        }
        let new = old.with_file_name(format!("{name}.{}", file::EXTENSION));
        // Windows takes a change of letter case alone for the same file.
        if new.exists() && name.to_lowercase() != current.to_lowercase() {
            return Err(format!("There is already a texture named {name}."));
        }
        fs::rename(&old, &new)
            .map_err(|error| format!("Could not rename {}\n\n{error}", old.display()))?;
        // The renderer finds the file under its new name.
        Arc::make_mut(&mut self.files).remove(&id);
        self.scan();
        Ok(())
    }

    /// Adds a copy of a texture, with an identity of its own. Returns that.
    pub fn duplicate(&mut self, id: TextureId) -> Result<TextureId, String> {
        let from = self.path(id).ok_or("The texture is missing.")?;
        let name = self.name(id).unwrap_or_default().to_owned();
        let (_, texture) = file::load(&from)
            .map_err(|error| format!("Could not open {}\n\n{error}", from.display()))?;
        let id = self.deposit()?.add_new(&name, &texture)?;
        self.scan();
        Ok(id)
    }

    /// Deletes the file of a texture. The materials that have it are then drawn
    /// without it.
    pub fn delete(&mut self, id: TextureId) -> Result<(), String> {
        let path = self.path(id).ok_or("The texture is missing.")?;
        fs::remove_file(&path)
            .map_err(|error| format!("Could not delete {}\n\n{error}", path.display()))?;
        self.scan();
        Ok(())
    }
}
