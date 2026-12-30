//! The folders of the Asset Library, which are those of the content folder on disk: an
//! asset is in the folder that holds its files. A folder is known by a number that stays
//! while the program runs, whatever is renamed or moved through here.

use super::{
    file_name::{file_name, same_name},
    references,
};
use crate::content;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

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
    path: PathBuf,
}

pub struct AssetTree {
    /// The content folder.
    root: Option<PathBuf>,
    /// Those that hold others before them.
    folders: Vec<Folder>,
    /// The number of the last folder that was numbered.
    last: u32,
}

impl AssetTree {
    pub fn open(root: Option<PathBuf>) -> Self {
        let mut tree = Self {
            root,
            folders: Vec::new(),
            last: 0,
        };
        tree.read();
        tree
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Looks for the folders again. One that is where it was keeps its number.
    pub fn read(&mut self) {
        let root = self.root.as_deref();
        let paths = root.map_or_else(Vec::new, content::folders);
        let before = std::mem::take(&mut self.folders);
        for path in paths {
            let id = before
                .iter()
                .find(|folder| folder.path == path)
                .map(|folder| folder.id)
                .unwrap_or_else(|| {
                    self.last += 1;
                    FolderId(self.last)
                });
            let name = path.file_name().unwrap_or_default();
            let name = name.to_string_lossy().into_owned();
            // The one that holds it came before it.
            let parent = path.parent().and_then(|parent| self.at(parent));
            self.folders.push(Folder {
                id,
                name,
                parent,
                path,
            });
        }
    }

    /// The folder at `path`, `None` if that is the top or no folder of the content.
    pub fn at(&self, path: &Path) -> Option<FolderId> {
        let folder = self.folders.iter().find(|folder| folder.path == path)?;
        Some(folder.id)
    }

    /// Where a folder is on disk, the top being the content folder.
    pub fn path(&self, id: Option<FolderId>) -> Option<PathBuf> {
        match id.and_then(|id| self.folder(id)) {
            Some(folder) => Some(folder.path.clone()),
            None => self.root.clone(),
        }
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
        let within = self
            .path(parent)
            .ok_or("There is no folder for the assets.")?;
        let name = self.free_name(parent, NEW_NAME, None);
        let path = within.join(name);
        fs::create_dir_all(&path)
            .map_err(|error| format!("Could not make {}\n\n{error}", path.display()))?;
        self.read();
        self.at(&path)
            .ok_or_else(|| "The folder is missing.".into())
    }

    /// Renames or moves the folder `id` to `path`, with all that it holds, and keeps
    /// the numbers of the folders.
    fn relocate(&mut self, id: FolderId, path: PathBuf) -> Result<(), String> {
        let from = self
            .folder(id)
            .ok_or("The folder is missing.")?
            .path
            .clone();
        references::rename(self.root.as_deref(), &from, &path)?;
        for folder in &mut self.folders {
            if let Ok(inside) = folder.path.strip_prefix(&from) {
                folder.path = if inside.as_os_str().is_empty() {
                    path.clone()
                } else {
                    path.join(inside)
                };
            }
        }
        self.read();
        Ok(())
    }

    pub fn rename(&mut self, id: FolderId, name: &str) -> Result<(), String> {
        let name = file_name(name)?.to_owned();
        if name.starts_with('.') {
            return Err("The name of a folder cannot start with a dot.".into());
        }
        let parent = self.parent(id);
        if self.has_name(parent, &name, Some(id)) {
            return Err(format!("There is already a folder named {name} there."));
        }
        if self.name(id) == Some(&name) {
            return Ok(());
        }
        let within = self.path(parent).ok_or("The folder is missing.")?;
        self.relocate(id, within.join(name))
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
        let name = folder.name.clone();
        if self.has_name(parent, &name, Some(id)) {
            return Err(format!("There is already a folder named {name} there."));
        }
        let within = self.path(parent).ok_or("The folder is missing.")?;
        self.relocate(id, within.join(name))
    }

    /// Removes a folder. What it holds goes to the folder that held it: no asset is
    /// deleted.
    pub fn remove(&mut self, id: FolderId) -> Result<(), String> {
        let Some(folder) = self.folder(id) else {
            return Ok(());
        };
        let (path, parent) = (folder.path.clone(), folder.parent);
        let within = self.path(parent).ok_or("The folder is missing.")?;
        let failed = |error: io::Error| format!("Could not remove {}\n\n{error}", path.display());
        let held: Vec<PathBuf> = fs::read_dir(&path)
            .map_err(failed)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<_>>()
            .map_err(failed)?;
        // Nothing moves if something could not.
        for from in held.iter().filter(|from| !from.is_dir()) {
            let name = from.file_name().unwrap_or_default();
            if within.join(name).exists() {
                return Err(format!(
                    "The folder above already has a file named {}.",
                    name.to_string_lossy()
                ));
            }
        }
        for from in held {
            let name = from.file_name().unwrap_or_default().to_string_lossy();
            match self.at(&from) {
                Some(child) => {
                    let name = self.free_name(parent, &name, Some(child));
                    self.relocate(child, within.join(name))?;
                }
                None => {
                    let to = within.join(name.as_ref());
                    references::rename(self.root.as_deref(), &from, &to)?;
                }
            }
        }
        fs::remove_dir(&path).map_err(failed)?;
        self.read();
        Ok(())
    }
}

/// Renames a file or a folder, unless something else is there already.
pub fn move_path(from: &Path, to: &Path) -> Result<(), String> {
    // Windows takes two names that differ by their letter case alone for one.
    let cased = from.as_os_str().eq_ignore_ascii_case(to);
    if to.exists() && !cased {
        return Err(format!("{} is there already.", to.display()));
    }
    fs::rename(from, to).map_err(|error| format!("Could not move {}\n\n{error}", from.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    /// The folders are those of the disk, a folder cannot go into itself, and what a
    /// removed folder held goes up without losing anything.
    #[test]
    fn folders_keep_what_they_hold() {
        let root = env::temp_dir().join(format!("rustgine-folders-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let mut tree = AssetTree::open(Some(root.clone()));
        let props = tree.create(None).unwrap();
        tree.rename(props, "Props").unwrap();
        let rocks = tree.create(Some(props)).unwrap();
        tree.rename(rocks, "Rocks").unwrap();
        let other = tree.create(None).unwrap();
        tree.rename(other, "Other").unwrap();
        fs::write(root.join("Props/Old pine.tree.toml"), "version = 1\n").unwrap();
        assert!(tree.move_folder(props, Some(rocks)).is_err());
        tree.move_folder(props, Some(other)).unwrap();

        let mut read = AssetTree::open(Some(root.clone()));
        let at = |tree: &AssetTree, path: &str| tree.at(&root.join(path)).unwrap();
        assert_eq!(
            read.parent(at(&read, "Other/Props")),
            Some(at(&read, "Other"))
        );
        assert_eq!(tree.parent(rocks), Some(props));

        read.remove(at(&read, "Other/Props")).unwrap();
        assert!(root.join("Other/Old pine.tree.toml").is_file());
        assert_eq!(
            read.parent(at(&read, "Other/Rocks")),
            Some(at(&read, "Other"))
        );
        fs::remove_dir_all(root).unwrap();
    }
}
