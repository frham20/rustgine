//! The saved biomes: one `.rgbiome` file each, in a folder of the user's.

use crate::biomes::{biome::Biome, file};
use std::{env, fs, path::PathBuf};

pub struct BiomeLibrary {
    /// `RG_BIOMES`, or `Rustgine\biomes` in the user's configuration folder.
    folder: Option<PathBuf>,
    /// The saved biomes, in order.
    names: Vec<String>,
}

impl BiomeLibrary {
    pub fn open() -> Self {
        let folder = env::var_os("RG_BIOMES").map(PathBuf::from).or_else(|| {
            env::var_os("APPDATA").map(|base| PathBuf::from(base).join("Rustgine/biomes"))
        });
        let mut library = Self {
            folder,
            names: Vec::new(),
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

    /// Reads the folder again. There is none until a first biome is saved.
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

    /// Whether a biome of this name is saved, whatever its letter case.
    pub fn holds(&self, name: &str) -> bool {
        self.names
            .iter()
            .any(|saved| saved.to_lowercase() == name.trim().to_lowercase())
    }

    /// The file of the biome called `name`, if that can be the name of a file.
    fn path(&self, name: &str) -> Result<PathBuf, String> {
        let folder = self
            .folder
            .as_ref()
            .ok_or("There is no folder for biomes.")?;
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

    /// Saves `biome` under its own name.
    pub fn save(&mut self, biome: &Biome) -> Result<(), String> {
        let path = self.path(&biome.name)?;
        let failed = |error| format!("Could not save {}\n\n{error}", path.display());
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        file::save(biome, &path).map_err(failed)?;
        self.scan();
        Ok(())
    }

    /// The biome saved as `name`.
    pub fn load(&self, name: &str) -> Result<Biome, String> {
        let path = self.path(name)?;
        file::load(&path).map_err(|error| format!("Could not open {}\n\n{error}", path.display()))
    }
}
