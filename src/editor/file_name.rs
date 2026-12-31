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
/// name that it has. `suffix` ends the name of the file, and `taken` says which names
/// other assets of its kind have, wherever they are.
pub fn free_path(
    folder: &Path,
    name: &str,
    suffix: &str,
    taken: impl Fn(&str) -> bool,
) -> Result<(String, PathBuf), String> {
    (1..)
        .map(|number| match number {
            1 => name.to_owned(),
            _ => format!("{name} {number}"),
        })
        .map(|name| {
            let path = folder.join(format!("{name}{suffix}"));
            (name, path)
        })
        .find(|(name, path)| !taken(name) && !path.exists())
        .ok_or_else(|| "There is no free name.".into())
}

/// Whether two names are the same one for Windows.
pub fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Whether `name` is `base`, or `base` with the number that a taken name gets.
pub fn is_named_after(name: &str, base: &str) -> bool {
    let (name, base) = (name.to_lowercase(), base.to_lowercase());
    name.strip_prefix(&base).is_some_and(|rest| {
        rest.is_empty()
            || rest
                .strip_prefix(' ')
                .is_some_and(|number| number.parse::<u32>().is_ok())
    })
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
