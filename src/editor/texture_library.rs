//! The library of textures: one `.texture.toml` file each, beside its picture, in the
//! content folder. The one that is chosen is edited in memory, and written as soon as a
//! change is made; the renderer then loads its file again.

use super::{
    file_name::{file_name, fit_name, free_path, is_named_after, same_name},
    references,
};
use crate::{
    content::{self, Stamp},
    ecs::id::TextureId,
    textures::{self, file, Kind, Texture, TextureFile, TextureFiles},
};
use std::{
    collections::HashMap,
    fs,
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
    /// The path of its picture from the content folder.
    pub picture: String,
    path: PathBuf,
    /// Its two files as they were when they were last read or written.
    stamp: Stamps,
}

/// The path of the picture of the text at `path` from the content folder `root`, as
/// the text names it or as the file beside it is.
fn picture_written(root: Option<&Path>, path: &Path) -> String {
    let own = || {
        let picture = file::picture_path(path)?;
        content::lexical(root?, &picture)
    };
    file::named_picture(path).or_else(own).unwrap_or_default()
}

/// The stamps of the text of a texture and of its picture.
type Stamps = [Stamp; 2];

fn stamps(path: &Path) -> Stamps {
    let picture = file::picture_path(path);
    let picture = picture.map_or_else(Stamp::default, |picture| content::stamp(&picture));
    [content::stamp(path), picture]
}

struct Selection {
    id: TextureId,
    /// Read when it is first asked for. Why the file could not be, if it could not.
    texture: Option<Result<Texture, String>>,
}

pub struct TextureLibrary {
    /// The content folder.
    root: Option<PathBuf>,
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
    pub choose_asked: bool,
    /// Asks for the picture of the chosen texture to be the file of this typed path,
    /// between frames.
    pub path_typed: Option<(TextureId, String)>,
}

/// Where an import puts the textures that it makes, on its own thread.
#[derive(Clone)]
pub struct Deposit {
    folder: PathBuf,
    entries: Vec<Entry>,
    /// How many of them the library had: those after are of this import.
    found: usize,
    /// What each texture of the library holds, read when the first one is added.
    contents: Option<HashMap<u64, TextureId>>,
}

impl Deposit {
    fn contents(&mut self) -> &mut HashMap<u64, TextureId> {
        let entries = &self.entries;
        self.contents.get_or_insert_with(|| {
            entries
                .iter()
                .filter_map(|entry| file::load_content(&entry.path).ok())
                .map(|(id, content)| (content, id))
                .collect()
        })
    }

    /// The name of a texture, to say it in a file that refers to it.
    pub fn name(&self, id: TextureId) -> Option<String> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(entry.name.clone())
    }

    /// The texture of the library that holds the same as this one, or else a new one
    /// under `name`, or the first free one after it.
    pub fn add(&mut self, name: &str, texture: &Texture) -> Result<TextureId, String> {
        let content = texture.content();
        match self.contents().get(&content) {
            Some(&known) => Ok(known),
            None => self.add_new(name, texture),
        }
    }

    /// The texture of that name.
    pub fn named(&self, name: &str) -> Option<TextureId> {
        let mut entries = self.entries.iter();
        let entry = entries.find(|entry| same_name(&entry.name, name))?;
        Some(entry.id)
    }

    /// What `Texture::content` says of a texture, if its files can be read.
    pub fn content_of(&self, id: TextureId) -> Option<u64> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        let (_, content) = file::load_content(&entry.path).ok()?;
        Some(content)
    }

    /// What the files of a texture hold, and whether its text names its picture, which
    /// is then not its own to write over.
    pub fn held(&self, id: TextureId) -> Option<(Texture, bool)> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        let (_, texture) = file::load(&entry.path).ok()?;
        Some((texture, file::named_picture(&entry.path).is_some()))
    }

    /// Writes over a texture, which keeps its identity and its name.
    pub fn replace(&mut self, id: TextureId, texture: &Texture) -> Result<(), String> {
        let entry = self.entries.iter_mut().find(|entry| entry.id == id);
        let entry = entry.ok_or("The texture is missing.")?;
        file::save(id, texture, &entry.path)
            .map_err(|error| format!("Could not save {}\n\n{error}", entry.path.display()))?;
        entry.kind = texture.kind;
        // Read again when a texture is next looked for by what it holds.
        self.contents = None;
        Ok(())
    }

    /// `name`, or the first after it that no texture has.
    pub fn free_name(&self, name: &str) -> String {
        let taken = |name: &str| self.named(name).is_some();
        free_path(&self.folder, name, file::SUFFIX, taken)
            .map_or_else(|_| name.to_owned(), |(name, _)| name)
    }

    /// A new texture under `name`, or the first free one after it, whatever the library
    /// holds already. One that this import has made so is not made twice.
    pub fn add_own(&mut self, name: &str, texture: &Texture) -> Result<TextureId, String> {
        let name = fit_name(name, NEW_NAME);
        let content = texture.content();
        let made = self.entries.iter().skip(self.found).find(|entry| {
            is_named_after(&entry.name, &name) && self.content_of(entry.id) == Some(content)
        });
        match made {
            Some(made) => Ok(made.id),
            None => self.add_new(&name, texture),
        }
    }

    /// A new texture under `name`, or the first free one after it.
    fn add_new(&mut self, name: &str, texture: &Texture) -> Result<TextureId, String> {
        let name = fit_name(name, NEW_NAME);
        // A picture of the user's that has the name already is not written over.
        let other_picture = |name: &str| {
            file::PICTURE_EXTENSIONS.iter().any(|extension| {
                let picture = self.folder.join(format!("{name}.{extension}"));
                fs::read(picture).is_ok_and(|there| there != *texture.picture)
            })
        };
        let taken = |name: &str| {
            self.entries
                .iter()
                .any(|entry| same_name(&entry.name, name))
                || other_picture(name)
        };
        let (name, path) = free_path(&self.folder, &name, file::SUFFIX, taken)?;
        let id = TextureId::random();
        file::save(id, texture, &path)
            .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
        if let Some(contents) = &mut self.contents {
            contents.insert(texture.content(), id);
        }
        self.entries.push(Entry {
            name,
            id,
            kind: texture.kind,
            // Read when the library looks at the files again.
            picture: String::new(),
            stamp: stamps(&path),
            path,
        });
        Ok(id)
    }
}

impl TextureLibrary {
    pub fn open(root: Option<PathBuf>) -> Self {
        let mut library = Self {
            root,
            entries: Vec::new(),
            ignored: Vec::new(),
            selection: None,
            files: Arc::default(),
            revision: 0,
            changed: false,
            save_asked: false,
            import_asked: false,
            choose_asked: false,
            path_typed: None,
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

    /// Where the files of the textures are, for the renderer.
    pub fn files(&self) -> &Arc<TextureFiles> {
        &self.files
    }

    /// Looks for the files again. A texture whose files changed gets a new revision;
    /// one whose files can no longer be read stays as it was.
    pub fn scan(&mut self) {
        let root = self.root.as_deref();
        let found = root.map_or_else(Vec::new, |root| content::files(root, file::SUFFIX));
        let before = std::mem::take(&mut self.entries);
        self.ignored.clear();
        let mut files = TextureFiles::new();
        for (name, path) in found {
            let entry = match file::load_header(&path) {
                Ok((id, kind)) => {
                    let picture = picture_written(root, &path);
                    if file::picture_path(&path).is_none() {
                        let missing = format!("{name}: Its picture, {picture}, is missing.");
                        self.ignored.push(missing);
                    }
                    Entry {
                        name,
                        id,
                        kind,
                        picture,
                        stamp: stamps(&path),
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
            if let Some(first) = self.name(entry.id) {
                let ignored = format!("{}: a copy of {first}.", entry.name);
                self.ignored.push(ignored);
                continue;
            }
            // Files that did not change keep their revision.
            let same = before
                .iter()
                .any(|old| old.id == entry.id && old.stamp == entry.stamp);
            let known = self.files.get(&entry.id).filter(|_| same);
            let revision = match known {
                Some(known) => known.revision,
                None => {
                    self.revision += 1;
                    self.revision
                }
            };
            let file = TextureFile {
                path: entry.path.clone(),
                revision,
            };
            files.insert(entry.id, file);
            self.entries.push(entry);
        }
        // The chosen one is read again if its files changed or left.
        if let Some(id) = self.selected() {
            let revision = files.get(&id).map(|file| file.revision);
            if revision != self.files.get(&id).map(|file| file.revision) {
                self.select(id);
            }
        }
        self.files = Arc::new(files);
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

    pub fn path(&self, id: TextureId) -> Option<PathBuf> {
        self.file(id).map(Path::to_path_buf)
    }

    /// The same, without a copy of it.
    pub fn file(&self, id: TextureId) -> Option<&Path> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(&entry.path)
    }

    /// The path of the picture of a texture from the content folder.
    pub fn picture(&self, id: TextureId) -> Option<&str> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(&entry.picture)
    }

    /// The files of a texture: its text, and its picture if that is its own.
    pub fn files_of(&self, id: TextureId) -> Vec<PathBuf> {
        let Some(path) = self.path(id) else {
            return Vec::new();
        };
        let named = file::named_picture(&path);
        let picture = file::picture_path(&path).filter(|_| named.is_none());
        [Some(path), picture].into_iter().flatten().collect()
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
        let kind = texture.kind;
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.kind = kind;
            entry.stamp = stamps(&path);
        }
        self.revision += 1;
        if let Some(file) = Arc::make_mut(&mut self.files).get_mut(&id) {
            file.revision = self.revision;
        }
        Ok(())
    }

    /// Has the picture of the chosen texture be the file `source`: where it is if it is
    /// in the content folder, or else a copy of it beside the text. It keeps its
    /// identity and its settings, so the materials wear the new picture.
    pub fn set_picture(&mut self, source: &Path) -> Result<(), String> {
        let id = self.selected().ok_or("No texture is chosen.")?;
        let path = self.path(id).ok_or("The texture is missing.")?;
        let extension = source.extension().unwrap_or_default().to_string_lossy();
        if !file::PICTURE_EXTENSIONS
            .iter()
            .any(|known| known.eq_ignore_ascii_case(&extension))
        {
            return Err(format!(
                "{} is not a PNG or JPEG picture.",
                source.display()
            ));
        }
        if !source.is_file() {
            return Err(format!("There is no file {}.", source.display()));
        }
        // Nothing changes for a file that is not a picture.
        Texture::read(source, |_| Kind::Color).map_err(|error| {
            format!("Could not read the picture {}\n\n{error}", source.display())
        })?;
        let root = self
            .root
            .clone()
            .ok_or("There is no folder for textures.")?;
        let folder = path.parent().unwrap_or(&root);
        let kept = content::bring_in(&root, source, folder, |copy| {
            content::is_of_another(copy, file::SUFFIX, &path)
        })?;
        // The file of its name beside the text needs no path.
        let own = file::own_picture(&path);
        let named = if own.is_some_and(|own| references::same_file(&own, &kept)) {
            None
        } else {
            Some(content::lexical(&root, &kept).ok_or("The picture is not there.")?)
        };
        let origin = source.file_name().unwrap_or_default().to_string_lossy();
        file::name_picture(&path, named.as_deref(), Some(&origin))?;
        self.scan();
        self.select(id);
        Ok(())
    }

    /// What an import needs to add textures.
    pub fn deposit(&self) -> Result<Deposit, String> {
        let folder = self
            .root
            .clone()
            .ok_or("There is no folder for textures.")?;
        fs::create_dir_all(&folder)
            .map_err(|error| format!("Could not make {}\n\n{error}", folder.display()))?;
        Ok(Deposit {
            folder,
            found: self.entries.len(),
            entries: self.entries.clone(),
            contents: None,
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
        let current = self.name(id).unwrap_or_default().to_owned();
        if name == current {
            return Ok(());
        }
        let new = old.with_file_name(format!("{name}{}", file::SUFFIX));
        let cased = same_name(name, &current);
        let taken = self
            .entries
            .iter()
            .any(|entry| entry.id != id && same_name(&entry.name, name));
        let picture = |extension: &str| new.with_file_name(format!("{name}.{extension}"));
        let is_there = || {
            let mut pictures = file::PICTURE_EXTENSIONS.iter();
            new.exists() || pictures.any(|extension| picture(extension).exists())
        };
        if taken || (!cased && is_there()) {
            return Err(format!("There is already a texture named {name}."));
        }
        // A picture of its own has the name of its file.
        let own = file::picture_path(&old).filter(|_| file::named_picture(&old).is_none());
        if let Some(from) = own {
            let extension = from.extension().unwrap_or_default().to_string_lossy();
            references::rename(self.root.as_deref(), &from, &picture(&extension))?;
        }
        references::rename(self.root.as_deref(), &old, &new)?;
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

    /// Deletes the files of a texture. The materials that have it are then drawn
    /// without it.
    pub fn delete(&mut self, id: TextureId) -> Result<(), String> {
        let path = self.path(id).ok_or("The texture is missing.")?;
        references::delete(self.root.as_deref(), &path, self.files_of(id))?;
        self.scan();
        Ok(())
    }
}
