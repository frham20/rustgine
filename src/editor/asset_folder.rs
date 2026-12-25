//! The assets of a kind that each have a text file of their name in the content folder:
//! the trees and the biomes. They are known by those names, which no two of a kind
//! share, whatever folders hold them. One of them can be open, to be edited.

use super::file_name::{file_name, free_path, same_name};
use crate::{
    biomes::{self, biome::Biome},
    content,
    ecs::id::TreeId,
    trees::{self, file::Tree},
};
use std::{fs, io, path::Path, path::PathBuf};

/// The longest name, which a biome also keeps for each of its trees.
const MAX_NAME_BYTES: usize = biomes::biome::MAX_NAME_BYTES;

/// What such a file holds.
pub trait Saved: Clone + PartialEq {
    /// The kind in the messages: "tree".
    const KIND: &'static str;
    /// What the name of a file of this kind ends with.
    const SUFFIX: &'static str;

    fn load(path: &Path) -> Result<Self, String>;
    fn save(&self, path: &Path) -> io::Result<()>;
    /// The same under another name, for a kind that holds its name.
    fn named(self, name: &str) -> Self;
    /// The identity of the asset of a file, for a kind whose assets have one. A file
    /// without one, or with one that is `taken`, gets a new one.
    fn identify(_path: &Path, _taken: impl Fn(u64) -> bool) -> Option<u64> {
        None
    }
}

impl Saved for Tree {
    const KIND: &'static str = "tree";
    const SUFFIX: &'static str = trees::file::SUFFIX;

    fn load(path: &Path) -> Result<Self, String> {
        trees::file::load(path)
    }

    fn save(&self, path: &Path) -> io::Result<()> {
        trees::file::save(self, path)
    }

    fn named(self, _: &str) -> Self {
        self
    }

    fn identify(path: &Path, taken: impl Fn(u64) -> bool) -> Option<u64> {
        trees::file::identify(path, |id| taken(id.bits())).map(TreeId::bits)
    }
}

impl Saved for Biome {
    const KIND: &'static str = "biome";
    const SUFFIX: &'static str = biomes::file::SUFFIX;

    fn load(path: &Path) -> Result<Self, String> {
        biomes::file::load(path)
    }

    fn save(&self, path: &Path) -> io::Result<()> {
        biomes::file::save(self, path)
    }

    fn named(mut self, name: &str) -> Self {
        name.clone_into(&mut self.name);
        self
    }
}

/// The asset that is open.
struct Open<T> {
    name: String,
    /// What its file holds.
    saved: T,
}

pub struct AssetFolder<T> {
    /// The content folder.
    root: Option<PathBuf>,
    /// The names of the assets, in order.
    names: Vec<String>,
    /// The file of each, in the same order.
    paths: Vec<PathBuf>,
    /// What is wrong with files: one that another has the name of is not listed, and
    /// one that cannot be read cannot be opened.
    ignored: Vec<String>,
    /// The assets that have an identity, with it, as their files hold them, or held
    /// them before they got a mistake.
    identified: Vec<(u64, String, T)>,
    open: Option<Open<T>>,
}

impl<T: Saved> AssetFolder<T> {
    pub fn new(root: Option<PathBuf>) -> Self {
        let mut assets = Self {
            root,
            names: Vec::new(),
            paths: Vec::new(),
            ignored: Vec::new(),
            identified: Vec::new(),
            open: None,
        };
        assets.scan();
        assets
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn ignored(&self) -> &[String] {
        &self.ignored
    }

    /// Looks for the files again.
    pub fn scan(&mut self) {
        let root = self.root.as_deref();
        let files = root.map_or_else(Vec::new, |root| content::files(root, T::SUFFIX));
        self.names.clear();
        self.paths.clear();
        self.ignored.clear();
        let mut held = std::mem::take(&mut self.identified);
        for (name, path) in files {
            if self.find(&name).is_some() {
                let kind = T::KIND;
                let why = format!("{}: another {kind} has its name.", path.display());
                self.ignored.push(why);
            } else {
                // It stays in the list, to be fixed.
                match T::load(&path) {
                    Ok(asset) => {
                        let taken = |id| self.identified.iter().any(|(other, ..)| *other == id);
                        if let Some(id) = T::identify(&path, taken) {
                            self.identified.push((id, name.clone(), asset));
                        }
                    }
                    Err(error) => {
                        // What it held before stays, until the file reads again.
                        if let Some(at) = held.iter().position(|(_, other, _)| *other == name) {
                            self.identified.push(held.swap_remove(at));
                        }
                        self.ignored.push(format!("{name}: {error}"));
                    }
                }
                self.names.push(name);
                self.paths.push(path);
            }
        }
    }

    /// The asset with this identity, as its file holds it.
    pub fn identified(&self, id: u64) -> Option<&T> {
        let mut assets = self.identified.iter();
        assets
            .find(|(other, ..)| *other == id)
            .map(|(.., asset)| asset)
    }

    /// The identity of the asset of this name, and the asset as its file holds it.
    pub fn saved(&self, name: &str) -> Option<(u64, &T)> {
        let mut assets = self.identified.iter();
        assets
            .find(|(_, other, _)| other == name)
            .map(|(id, _, asset)| (*id, asset))
    }

    /// The identity of the first asset that `matches`.
    pub fn identity_of_one(&self, matches: impl Fn(&T) -> bool) -> Option<u64> {
        let mut assets = self.identified.iter();
        assets
            .find(|(.., asset)| matches(asset))
            .map(|(id, ..)| *id)
    }

    /// Changes what is held of the file of the open asset, for a change that the program
    /// makes to the asset itself not to count as an edit.
    pub fn amend(&mut self, change: impl FnOnce(&mut T)) {
        if let Some(open) = &mut self.open {
            change(&mut open.saved);
        }
    }

    /// The name of the asset that is called so, whatever its letter case.
    pub fn find(&self, name: &str) -> Option<&str> {
        let mut names = self.names.iter();
        names
            .find(|saved| same_name(saved, name))
            .map(String::as_str)
    }

    /// The file of an asset.
    pub fn path_of(&self, name: &str) -> Option<&Path> {
        let at = self.names.iter().position(|saved| saved == name)?;
        Some(&self.paths[at])
    }

    fn path(&self, name: &str) -> Result<PathBuf, String> {
        self.path_of(name)
            .map(Path::to_owned)
            .ok_or_else(|| format!("There is no {} named {name}.", T::KIND))
    }

    /// What the file of `name` holds.
    pub fn read(&self, name: &str) -> Result<T, String> {
        let path = self.path(name)?;
        T::load(&path).map_err(|error| format!("Could not open {}\n\n{error}", path.display()))
    }

    fn write(path: &Path, asset: &T) -> Result<(), String> {
        let failed = |error| format!("Could not save {}\n\n{error}", path.display());
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        asset.save(path).map_err(failed)
    }

    /// The name of the asset that is open.
    pub fn opened(&self) -> Option<&str> {
        self.open.as_ref().map(|open| open.name.as_str())
    }

    /// Opens an asset, and returns what its file holds.
    pub fn open(&mut self, name: &str) -> Result<T, String> {
        let saved = self.read(name)?.named(name);
        self.open = Some(Open {
            name: name.to_owned(),
            saved: saved.clone(),
        });
        Ok(saved)
    }

    /// Whether `edited`, which the open asset has become, is not in its file.
    pub fn is_unsaved(&self, edited: &T) -> bool {
        self.open.as_ref().is_some_and(|open| open.saved != *edited)
    }

    /// Writes what the open asset has become.
    pub fn save(&mut self, edited: &T) -> Result<(), String> {
        let Some(name) = self.opened().map(str::to_owned) else {
            return Ok(());
        };
        Self::write(&self.path(&name)?, edited)?;
        self.open = Some(Open {
            name,
            saved: edited.clone(),
        });
        self.scan();
        Ok(())
    }

    /// Writes the file of an asset, open or not. The one that is open then has no edit
    /// that its file does not have.
    pub fn replace(&mut self, name: &str, asset: &T) -> Result<(), String> {
        Self::write(&self.path(name)?, asset)?;
        if let Some(open) = self.open.as_mut().filter(|open| open.name == name) {
            open.saved = asset.clone();
        }
        self.scan();
        Ok(())
    }

    /// Adds an asset at the top of the content, under `name` or the first free one after
    /// it. Returns its name.
    pub fn add(&mut self, name: &str, asset: T) -> Result<String, String> {
        self.scan();
        let root = self
            .root
            .as_ref()
            .ok_or_else(|| format!("There is no folder for the {}s.", T::KIND))?;
        let name = file_name(name)?;
        let taken = |name: &str| self.find(name).is_some();
        let (name, path) = free_path(root, name, T::SUFFIX, taken)?;
        Self::write(&path, &asset.named(&name))?;
        self.scan();
        Ok(name)
    }

    /// Gives an asset another name. Returns it without the spaces around it.
    pub fn rename(&mut self, old: &str, new: &str) -> Result<String, String> {
        let new = file_name(new)?;
        if new == old {
            return Ok(new.to_owned());
        }
        if new.len() > MAX_NAME_BYTES {
            return Err(format!("\"{new}\" is too long for a name."));
        }
        if !same_name(old, new) && self.find(new).is_some() {
            return Err(format!("There is already a {} named {new}.", T::KIND));
        }
        // The file moves first, so that no failure leaves two of them.
        let asset = self.read(old)?.named(new);
        let from = self.path(old)?;
        let to = from.with_file_name(format!("{new}{}", T::SUFFIX));
        if to.exists() && !same_name(old, new) {
            return Err(format!("There is already a file {}.", to.display()));
        }
        fs::rename(&from, &to)
            .map_err(|error| format!("Could not rename {}\n\n{error}", from.display()))?;
        Self::write(&to, &asset)?;
        if let Some(open) = self.open.as_mut().filter(|open| open.name == old) {
            new.clone_into(&mut open.name);
            open.saved = open.saved.clone().named(new);
        }
        self.scan();
        Ok(new.to_owned())
    }

    /// Deletes the file of an asset, which is no longer open if it was.
    pub fn delete(&mut self, name: &str) -> Result<(), String> {
        let path = self.path(name)?;
        fs::remove_file(&path)
            .map_err(|error| format!("Could not delete {}\n\n{error}", path.display()))?;
        if self.opened() == Some(name) {
            self.open = None;
        }
        self.scan();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn a_renamed_asset_stays_open_with_its_edits() {
        let folder = env::temp_dir().join(format!("rustgine-assets-{}", std::process::id()));
        let mut biomes = AssetFolder::<Biome>::new(Some(folder.clone()));
        let first = biomes.add("Taiga", Biome::default()).unwrap();
        let second = biomes.add("taiga", Biome::default()).unwrap();
        assert_eq!((first.as_str(), second.as_str()), ("Taiga", "taiga 2"));

        let mut edited = biomes.open(&first).unwrap();
        assert!(!biomes.is_unsaved(&edited));
        edited.forest_density *= 0.5;
        assert!(biomes.is_unsaved(&edited));

        assert!(biomes.rename(&first, "TAIGA 2").is_err());
        let name = biomes.rename(&first, " Tundra ").unwrap();
        edited = edited.named(&name);
        assert_eq!(biomes.opened(), Some("Tundra"));
        assert!(biomes.is_unsaved(&edited));
        biomes.save(&edited).unwrap();
        assert!(!biomes.is_unsaved(&edited));
        assert_eq!(biomes.read("Tundra").unwrap(), edited);

        biomes.delete("Tundra").unwrap();
        assert_eq!(biomes.opened(), None);
        assert_eq!(biomes.names(), ["taiga 2"]);
        fs::remove_dir_all(folder).unwrap();
    }

    /// A tree file that gets a mistake is still the tree that it held.
    #[test]
    fn a_broken_tree_file_keeps_its_tree() {
        let folder = env::temp_dir().join(format!("rustgine-held-{}", std::process::id()));
        let mut trees = AssetFolder::<Tree>::new(Some(folder.clone()));
        let name = trees.add("Pine", Tree::default()).unwrap();
        let (id, tree) = trees.saved(&name).map(|(id, tree)| (id, *tree)).unwrap();
        fs::write(trees.path_of(&name).unwrap(), "version = 1\nseed = = 3\n").unwrap();
        trees.scan();
        assert_eq!(trees.identified(id), Some(&tree));
        assert_eq!(trees.ignored().len(), 1);
        fs::remove_dir_all(folder).unwrap();
    }
}
