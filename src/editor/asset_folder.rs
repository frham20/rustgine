//! The assets of a kind that each have a file of their own name in a folder of the
//! user's: the trees and the biomes. One of them can be open, to be edited.

use super::file_name::file_name;
use crate::{
    biomes::{self, biome::Biome},
    trees::{self, file::Tree},
};
use std::{env, fs, io, marker::PhantomData, path::Path, path::PathBuf};

/// The longest name, which a biome also keeps for each of its trees.
const MAX_NAME_BYTES: usize = biomes::biome::MAX_NAME_BYTES;

/// What such a file holds.
pub trait Saved: Clone + PartialEq {
    /// The kind in the messages: "tree".
    const KIND: &'static str;
    const EXTENSION: &'static str;
    /// The environment variable that names the folder, and the folder without it, in the
    /// user's configuration folder.
    const FOLDER: (&'static str, &'static str);

    fn load(path: &Path) -> Result<Self, String>;
    fn save(&self, path: &Path) -> io::Result<()>;
    /// The same under another name, for a kind that holds its name.
    fn named(self, name: &str) -> Self;
}

impl Saved for Tree {
    const KIND: &'static str = "tree";
    const EXTENSION: &'static str = trees::file::EXTENSION;
    const FOLDER: (&'static str, &'static str) = ("RG_TREES", "Rustgine/trees");

    fn load(path: &Path) -> Result<Self, String> {
        trees::file::load(path)
    }

    fn save(&self, path: &Path) -> io::Result<()> {
        trees::file::save(self, path)
    }

    fn named(self, _: &str) -> Self {
        self
    }
}

impl Saved for Biome {
    const KIND: &'static str = "biome";
    const EXTENSION: &'static str = biomes::file::EXTENSION;
    const FOLDER: (&'static str, &'static str) = ("RG_BIOMES", "Rustgine/biomes");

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
    folder: Option<PathBuf>,
    /// The names of the files, in order.
    names: Vec<String>,
    open: Option<Open<T>>,
    kind: PhantomData<T>,
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

impl<T: Saved> AssetFolder<T> {
    pub fn new() -> Self {
        let (variable, usual) = T::FOLDER;
        let folder = env::var_os(variable)
            .map(PathBuf::from)
            .or_else(|| env::var_os("APPDATA").map(|base| PathBuf::from(base).join(usual)));
        let mut assets = Self {
            folder,
            names: Vec::new(),
            open: None,
            kind: PhantomData,
        };
        assets.scan();
        assets
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn folder(&self) -> Option<&PathBuf> {
        self.folder.as_ref()
    }

    /// Reads the folder again. There is none until a first asset is saved.
    pub fn scan(&mut self) {
        let entries = self
            .folder
            .as_ref()
            .and_then(|folder| fs::read_dir(folder).ok());
        self.names = entries
            .into_iter()
            .flatten()
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case(T::EXTENSION))
            })
            .filter_map(|path| Some(path.file_stem()?.to_str()?.to_string()))
            .collect();
        self.names.sort_by_key(|name| name.to_lowercase());
    }

    /// The name of the file that is called so, whatever its letter case.
    pub fn find(&self, name: &str) -> Option<&str> {
        let mut names = self.names.iter();
        names
            .find(|saved| same_name(saved, name))
            .map(String::as_str)
    }

    fn path(&self, name: &str) -> Result<PathBuf, String> {
        let folder = self
            .folder
            .as_ref()
            .ok_or_else(|| format!("There is no folder for the {}s.", T::KIND))?;
        Ok(folder.join(format!("{}.{}", file_name(name)?, T::EXTENSION)))
    }

    /// What the file called `name` holds.
    pub fn read(&self, name: &str) -> Result<T, String> {
        let path = self.path(name)?;
        T::load(&path).map_err(|error| format!("Could not open {}\n\n{error}", path.display()))
    }

    fn write(&self, name: &str, asset: &T) -> Result<(), String> {
        let path = self.path(name)?;
        let failed = |error| format!("Could not save {}\n\n{error}", path.display());
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        asset.save(&path).map_err(failed)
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
        self.write(&name, edited)?;
        self.open = Some(Open {
            name,
            saved: edited.clone(),
        });
        self.scan();
        Ok(())
    }

    /// Adds an asset, under `name` or the first free one after it. Returns its name.
    pub fn add(&mut self, name: &str, asset: T) -> Result<String, String> {
        self.scan();
        let name = (1..)
            .map(|number| match number {
                1 => name.trim().to_owned(),
                _ => format!("{} {number}", name.trim()),
            })
            .find(|name| self.find(name).is_none())
            .ok_or("There is no free name.")?;
        self.write(&name, &asset.named(&name))?;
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
        let (from, to) = (self.path(old)?, self.path(new)?);
        fs::rename(&from, &to)
            .map_err(|error| format!("Could not rename {}\n\n{error}", from.display()))?;
        self.write(new, &asset)?;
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

    #[test]
    fn a_renamed_asset_stays_open_with_its_edits() {
        let folder = env::temp_dir().join(format!("rustgine-assets-{}", std::process::id()));
        let mut biomes = AssetFolder::<Biome> {
            folder: Some(folder.clone()),
            names: Vec::new(),
            open: None,
            kind: PhantomData,
        };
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
}
