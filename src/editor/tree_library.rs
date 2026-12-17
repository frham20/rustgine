//! The saved trees: one `.rgtree` file each, in a folder of the user's.

use crate::trees::{file, params::ConiferParams};
use std::{env, fs, path::PathBuf};

pub struct TreeLibrary {
    /// `RG_TREES`, or `Rustgine\trees` in the user's configuration folder.
    folder: Option<PathBuf>,
    /// The saved trees, in order.
    names: Vec<String>,
    /// The name in the box, under which Save writes.
    pub name: String,
}

impl TreeLibrary {
    pub fn open() -> Self {
        let folder = env::var_os("RG_TREES").map(PathBuf::from).or_else(|| {
            env::var_os("APPDATA").map(|base| PathBuf::from(base).join("Rustgine/trees"))
        });
        let mut library = Self {
            folder,
            names: Vec::new(),
            name: String::new(),
        };
        library.scan();
        library
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn folder(&self) -> Option<&PathBuf> {
        self.folder.as_ref()
    }

    /// Reads the folder again. There is none until a first tree is saved.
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
                    .is_some_and(|extension| extension.eq_ignore_ascii_case(file::EXTENSION))
            })
            .filter_map(|path| Some(path.file_stem()?.to_str()?.to_string()))
            .collect();
        self.names.sort_by_key(|name| name.to_lowercase());
    }

    /// Whether a tree of this name is saved, whatever its letter case.
    pub fn holds(&self, name: &str) -> bool {
        self.names
            .iter()
            .any(|saved| saved.to_lowercase() == name.trim().to_lowercase())
    }

    /// The file of the tree called `name`, if that can be the name of a file.
    fn path(&self, name: &str) -> Result<PathBuf, String> {
        let folder = self
            .folder
            .as_ref()
            .ok_or("There is no folder for trees.")?;
        let name = name.trim();
        let forbidden = |c: char| c.is_control() || "<>:\"/\\|?*".contains(c);
        if name.is_empty() || name.ends_with('.') || name.contains(forbidden) {
            return Err(format!("\"{name}\" cannot be the name of a file."));
        }
        Ok(folder.join(format!("{name}.{}", file::EXTENSION)))
    }

    /// Whether `name` can be saved under.
    pub fn accepts(&self, name: &str) -> bool {
        self.path(name).is_ok()
    }

    /// Saves `params` under the name in the box.
    pub fn save(&mut self, params: &ConiferParams) -> Result<(), String> {
        let path = self.path(&self.name)?;
        let failed = |error| format!("Could not save {}\n\n{error}", path.display());
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        file::save(params, &path).map_err(failed)?;
        self.scan();
        Ok(())
    }

    /// The tree saved as `name`.
    pub fn read(&self, name: &str) -> Result<ConiferParams, String> {
        let path = self.path(name)?;
        file::load(&path).map_err(|error| format!("Could not open {}\n\n{error}", path.display()))
    }

    /// The tree saved as `name`, which goes into the box.
    pub fn load(&mut self, name: &str) -> Result<ConiferParams, String> {
        let params = self.read(name)?;
        self.name = name.to_string();
        Ok(params)
    }
}
