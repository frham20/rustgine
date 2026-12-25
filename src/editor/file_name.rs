//! The names that the libraries give to their files.

use std::path::{Path, PathBuf};

/// `name` without the spaces around it, if that can be the name of a file.
pub fn file_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    let forbidden = |c: char| c.is_control() || "<>:\"/\\|?*".contains(c);
    if name.is_empty() || name.ends_with('.') || name.contains(forbidden) {
        return Err(format!("\"{name}\" cannot be the name of a file."));
    }
    Ok(name)
}

/// The file of a new asset of that name, or of the first free one after it, and the
/// name that it has.
pub fn free_path(folder: &Path, name: &str, extension: &str) -> Result<(String, PathBuf), String> {
    (1..)
        .map(|number| match number {
            1 => name.to_owned(),
            _ => format!("{name} {number}"),
        })
        .map(|name| {
            let path = folder.join(format!("{name}.{extension}"));
            (name, path)
        })
        .find(|(_, path)| !path.exists())
        .ok_or_else(|| "There is no free name.".into())
}

/// What a file calls something, made fit for the name of a file, or `other` if nothing
/// of it can be.
pub fn fit_name(name: &str, other: &str) -> String {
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
    file_name(name.trim_end_matches(['.', ' '])).map_or_else(|_| other.into(), str::to_owned)
}
