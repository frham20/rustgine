//! The folders of the Asset Library. They move no file: each asset stays in the folder
//! of its kind on disk, and `library.rgfolders` says which folder of the library holds
//! it. An asset that the file does not name is at the top.
//!
//! ```text
//! rgfolders=1
//! folder=1 0 Props
//! folder=2 1 Rocks
//! tree=1 Pine
//! model=2 9f3a61c2d07b4e18
//! ```
//!
//! A folder is its number, that of the folder that holds it (0 for the top) and its
//! name, and comes after the folder that holds it. An asset is the number of its folder,
//! then the name of a tree or of a biome, or the identity of a model, of a material or
//! of a texture.

use super::{assets::Asset, file_name::file_name};
use crate::ecs::id::{MaterialId, ModelId, TextureId};
use std::{collections::HashMap, env, fs, io, path::PathBuf};

const HEADER: &str = "rgfolders";
const VERSION: u32 = 1;
/// The name of a new folder.
const NEW_NAME: &str = "Folder";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FolderId(u32);

#[derive(Clone, PartialEq, Debug)]
pub struct Folder {
    pub id: FolderId,
    pub name: String,
    /// `None` at the top.
    pub parent: Option<FolderId>,
}

pub struct AssetTree {
    /// `RG_FOLDERS`, or `Rustgine\library.rgfolders` in the user's configuration folder.
    file: Option<PathBuf>,
    folders: Vec<Folder>,
    /// The folder of each asset that is not at the top.
    places: HashMap<Asset, FolderId>,
    /// Why the file could not be read. It is then not written, so that it is not lost.
    unreadable: Option<String>,
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// What an asset is called in the file.
fn key(asset: &Asset) -> (&'static str, String) {
    let value = match asset {
        Asset::Tree(name) | Asset::Biome(name) => name.clone(),
        Asset::Model(id) => format!("{:016x}", id.bits()),
        Asset::Material(id) => format!("{:016x}", id.bits()),
        Asset::Texture(id) => format!("{:016x}", id.bits()),
    };
    (asset.kind(), value)
}

fn asset(kind: &str, value: &str) -> Option<Asset> {
    let bits = || u64::from_str_radix(value, 16).ok();
    match kind {
        "tree" => Some(Asset::Tree(value.to_owned())),
        "biome" => Some(Asset::Biome(value.to_owned())),
        "model" => ModelId::from_bits(bits()?).map(Asset::Model),
        "material" => MaterialId::from_bits(bits()?).map(Asset::Material),
        "texture" => TextureId::from_bits(bits()?).map(Asset::Texture),
        _ => None,
    }
}

impl AssetTree {
    pub fn open() -> Self {
        let file = env::var_os("RG_FOLDERS").map(PathBuf::from).or_else(|| {
            env::var_os("APPDATA")
                .map(|base| PathBuf::from(base).join("Rustgine/library.rgfolders"))
        });
        Self::at(file)
    }

    fn at(file: Option<PathBuf>) -> Self {
        let mut tree = Self {
            file,
            folders: Vec::new(),
            places: HashMap::new(),
            unreadable: None,
        };
        tree.read();
        tree
    }

    pub fn file(&self) -> Option<&PathBuf> {
        self.file.as_ref()
    }

    /// Why the folders are not those of the file, if it could not be read.
    pub fn unreadable(&self) -> Option<&str> {
        self.unreadable.as_deref()
    }

    /// Reads the file again. There is none until a first folder is made.
    pub fn read(&mut self) {
        self.folders.clear();
        self.places.clear();
        self.unreadable = None;
        let Some(file) = self.file.clone() else {
            return;
        };
        let failed = match fs::read_to_string(&file) {
            Ok(text) => self.parse(&text).err(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => Some(error.to_string()),
        };
        self.unreadable = failed.map(|error| format!("{}: {error}", file.display()));
    }

    /// Takes what it can from the text of the file. A line that makes no sense is left out.
    fn parse(&mut self, text: &str) -> Result<(), String> {
        let mut lines = text.lines().filter_map(|line| line.split_once('='));
        match lines.next() {
            Some((HEADER, version)) if version.parse() == Ok(VERSION) => {}
            _ => return Err("It is not a list of folders that this program reads.".into()),
        }
        let number = |text: &str| text.parse::<u32>().ok();
        for (kind, rest) in lines {
            if kind == "folder" {
                let mut parts = rest.splitn(3, ' ');
                let (Some(id), Some(parent), Some(name)) = (
                    parts.next().and_then(number).filter(|&id| id != 0),
                    parts.next().and_then(number),
                    parts.next(),
                ) else {
                    continue;
                };
                let id = FolderId(id);
                if !self.contains(id) {
                    // Only a folder that is already there holds it, so there is no cycle.
                    let parent = Some(FolderId(parent)).filter(|&parent| self.contains(parent));
                    let name = name.to_owned();
                    self.folders.push(Folder { id, name, parent });
                }
            } else if let Some((folder, value)) = rest.split_once(' ') {
                let folder = number(folder).map(FolderId);
                let folder = folder.filter(|&folder| self.contains(folder));
                if let (Some(folder), Some(asset)) = (folder, asset(kind, value)) {
                    self.places.insert(asset, folder);
                }
            }
        }
        Ok(())
    }

    fn text(&self) -> String {
        let mut out = format!("{HEADER}={VERSION}\n");
        self.write_folders(None, &mut out);
        let mut places: Vec<_> = self
            .places
            .iter()
            .map(|(asset, folder)| (key(asset), folder.0))
            .collect();
        places.sort();
        for ((kind, value), folder) in places {
            out += &format!("{kind}={folder} {value}\n");
        }
        out
    }

    /// The folders under `parent`, each before its own.
    fn write_folders(&self, parent: Option<FolderId>, out: &mut String) {
        for folder in self.children(parent) {
            let above = parent.map_or(0, |parent| parent.0);
            *out += &format!("folder={} {above} {}\n", folder.id.0, folder.name);
            self.write_folders(Some(folder.id), out);
        }
    }

    /// Writes beside the file first, so that a failure does not lose the old one.
    fn write(&self) -> Result<(), String> {
        if let Some(why) = &self.unreadable {
            return Err(format!(
                "The folders are not saved, to keep the file.\n\n{why}"
            ));
        }
        let file = self
            .file
            .as_ref()
            .ok_or("There is no file for the folders.")?;
        let save = || {
            if let Some(folder) = file.parent() {
                fs::create_dir_all(folder)?;
            }
            let partial = file.with_extension("partial");
            fs::write(&partial, self.text())?;
            fs::rename(&partial, file)
        };
        save().map_err(|error| format!("Could not save {}\n\n{error}", file.display()))
    }

    fn folder(&self, id: FolderId) -> Option<&Folder> {
        self.folders.iter().find(|folder| folder.id == id)
    }

    pub fn contains(&self, id: FolderId) -> bool {
        self.folder(id).is_some()
    }

    pub fn name(&self, id: FolderId) -> Option<&str> {
        Some(&self.folder(id)?.name)
    }

    pub fn parent(&self, id: FolderId) -> Option<FolderId> {
        self.folder(id)?.parent
    }

    /// The folders of a folder, or those of the top, by name.
    pub fn children(&self, parent: Option<FolderId>) -> Vec<&Folder> {
        let mut children: Vec<_> = self
            .folders
            .iter()
            .filter(|folder| folder.parent == parent)
            .collect();
        children.sort_by_key(|folder| folder.name.to_lowercase());
        children
    }

    /// The folder that holds an asset, `None` if it is at the top.
    pub fn folder_of(&self, asset: &Asset) -> Option<FolderId> {
        self.places.get(asset).copied()
    }

    /// Whether a folder of `parent`, other than `but`, is called so.
    fn has_name(&self, parent: Option<FolderId>, name: &str, but: Option<FolderId>) -> bool {
        self.folders.iter().any(|folder| {
            folder.parent == parent && Some(folder.id) != but && same_name(&folder.name, name)
        })
    }

    /// `name`, or the first free one after it among the folders of `parent`.
    fn free_name(&self, parent: Option<FolderId>, name: &str, but: Option<FolderId>) -> String {
        (1..)
            .map(|number| match number {
                1 => name.to_owned(),
                _ => format!("{name} {number}"),
            })
            .find(|name| !self.has_name(parent, name, but))
            .unwrap_or_default()
    }

    /// Makes a folder in `parent`, or at the top.
    pub fn create(&mut self, parent: Option<FolderId>) -> Result<FolderId, String> {
        let parent = parent.filter(|&parent| self.contains(parent));
        let last = self.folders.iter().map(|folder| folder.id.0).max();
        let id = FolderId(
            last.unwrap_or(0)
                .checked_add(1)
                .ok_or("Too many folders.")?,
        );
        let name = self.free_name(parent, NEW_NAME, None);
        self.folders.push(Folder { id, name, parent });
        self.write()?;
        Ok(id)
    }

    pub fn rename(&mut self, id: FolderId, name: &str) -> Result<(), String> {
        let name = file_name(name)?.to_owned();
        let parent = self.parent(id);
        if self.has_name(parent, &name, Some(id)) {
            return Err(format!("There is already a folder named {name} there."));
        }
        let folder = self.folders.iter_mut().find(|folder| folder.id == id);
        folder.ok_or("The folder is missing.")?.name = name;
        self.write()
    }

    /// Whether `id` is `within` or is somewhere in it.
    fn is_within(&self, id: FolderId, within: FolderId) -> bool {
        let mut up = Some(id);
        while let Some(folder) = up {
            if folder == within {
                return true;
            }
            up = self.parent(folder);
        }
        false
    }

    /// Puts a folder, with all that it holds, in `parent` or at the top.
    pub fn move_folder(&mut self, id: FolderId, parent: Option<FolderId>) -> Result<(), String> {
        let parent = parent.filter(|&parent| self.contains(parent));
        let Some(folder) = self.folder(id) else {
            return Ok(());
        };
        if folder.parent == parent {
            return Ok(());
        }
        if parent.is_some_and(|parent| self.is_within(parent, id)) {
            return Err("A folder cannot go into itself.".into());
        }
        if self.has_name(parent, &folder.name, Some(id)) {
            let name = &folder.name;
            return Err(format!("There is already a folder named {name} there."));
        }
        if let Some(folder) = self.folders.iter_mut().find(|folder| folder.id == id) {
            folder.parent = parent;
        }
        self.write()
    }

    /// Removes a folder. What it holds goes to the folder that held it: no asset is
    /// deleted.
    pub fn remove(&mut self, id: FolderId) -> Result<(), String> {
        let Some(at) = self.folders.iter().position(|folder| folder.id == id) else {
            return Ok(());
        };
        let parent = self.folders.remove(at).parent;
        let children: Vec<_> = self
            .folders
            .iter()
            .filter(|folder| folder.parent == Some(id))
            .map(|folder| (folder.id, folder.name.clone()))
            .collect();
        for (child, name) in children {
            let name = self.free_name(parent, &name, Some(child));
            if let Some(folder) = self.folders.iter_mut().find(|folder| folder.id == child) {
                (folder.name, folder.parent) = (name, parent);
            }
        }
        match parent {
            Some(parent) => {
                for folder in self.places.values_mut().filter(|folder| **folder == id) {
                    *folder = parent;
                }
            }
            None => self.places.retain(|_, folder| *folder != id),
        }
        self.write()
    }

    /// Puts an asset in `folder`, or at the top.
    pub fn place(&mut self, asset: &Asset, folder: Option<FolderId>) -> Result<(), String> {
        let folder = folder.filter(|&folder| self.contains(folder));
        if self.folder_of(asset) == folder {
            return Ok(());
        }
        match folder {
            Some(folder) => self.places.insert(asset.clone(), folder),
            None => self.places.remove(asset),
        };
        self.write()
    }

    /// Follows an asset that is known under another name from now on.
    pub fn renamed(&mut self, old: &Asset, new: &Asset) -> Result<(), String> {
        if old == new {
            return Ok(());
        }
        // Nothing is left of what the new name had before.
        let folder = self.places.remove(old);
        let stale = match folder {
            Some(folder) => self.places.insert(new.clone(), folder),
            None => self.places.remove(new),
        };
        if folder.is_none() && stale.is_none() {
            return Ok(());
        }
        self.write()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The folders come back from their file, a folder cannot go into itself, and what a
    /// removed folder held goes up without losing anything.
    #[test]
    fn folders_keep_their_assets_through_the_file() {
        let folder = env::temp_dir().join(format!("rustgine-folders-{}", std::process::id()));
        let file = folder.join("library.rgfolders");
        let mut tree = AssetTree::at(Some(file.clone()));
        let props = tree.create(None).unwrap();
        tree.rename(props, "Props").unwrap();
        let rocks = tree.create(Some(props)).unwrap();
        let other = tree.create(None).unwrap();
        tree.rename(other, "Other").unwrap();
        let pine = Asset::Tree("Old pine".into());
        let model = Asset::Model(ModelId::from_bits(7).unwrap());
        tree.place(&pine, Some(props)).unwrap();
        tree.place(&model, Some(rocks)).unwrap();
        assert!(tree.move_folder(props, Some(rocks)).is_err());
        // A folder that was made before the one that takes it in.
        tree.move_folder(props, Some(other)).unwrap();

        let mut read = AssetTree::at(Some(file));
        assert_eq!(read.unreadable(), None);
        assert_eq!(read.parent(props), Some(other));
        assert_eq!(read.parent(rocks), Some(props));
        assert_eq!(read.folder_of(&pine), Some(props));
        assert_eq!(read.folder_of(&model), Some(rocks));

        read.remove(props).unwrap();
        assert_eq!(read.folder_of(&pine), Some(other));
        assert_eq!(read.parent(rocks), Some(other));
        assert_eq!(read.folder_of(&model), Some(rocks));
        fs::remove_dir_all(folder).unwrap();
    }
}
