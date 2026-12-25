//! The content folder: the assets of a project as files, which Git can keep, in the
//! folders that the user makes. The end of the name of a file says what it holds. CPU
//! only, no Direct3D.

use std::{
    env, fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

const FOLDER: &str = "content";

/// The folder of the content: `RG_CONTENT`, or else `content` in the project that the
/// program was started from, or else next to the program.
pub fn root() -> Option<PathBuf> {
    if let Some(folder) = env::var_os("RG_CONTENT") {
        return Some(folder.into());
    }
    let program = env::current_exe().ok();
    let started = env::current_dir().ok();
    // The program of a build stands somewhere under the folder of its project.
    let project = [program.as_deref(), started.as_deref()]
        .into_iter()
        .flatten()
        .flat_map(Path::ancestors)
        .find(|folder| folder.join("Cargo.toml").is_file());
    match project {
        Some(project) => Some(project.join(FOLDER)),
        None => Some(program?.parent()?.join(FOLDER)),
    }
}

/// Whether a file or a folder is one that the content leaves out.
fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_none_or(|name| name.starts_with('.'))
}

/// The name of the file without `suffix`, if it ends with it, whatever the letter case.
pub fn name_of<'a>(path: &'a Path, suffix: &str) -> Option<&'a str> {
    let name = path.file_name()?.to_str()?;
    let at = name.len().checked_sub(suffix.len())?;
    let ends = name.get(at..)?.eq_ignore_ascii_case(suffix);
    (ends && at > 0).then(|| &name[..at])
}

fn walk(folder: &Path, found: &mut impl FnMut(PathBuf, bool)) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if is_hidden(&path) {
            continue;
        }
        // Not through a link, which could lead back up.
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_folder {
            walk(&path, found);
        }
        found(path, is_folder);
    }
}

/// The files of the content whose names end with `suffix`, with what comes before it,
/// by name and then by path.
pub fn files(root: &Path, suffix: &str) -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    walk(root, &mut |path, is_folder| {
        if let Some(name) = name_of(&path, suffix).filter(|_| !is_folder) {
            files.push((name.to_owned(), path));
        }
    });
    files.sort_by_cached_key(|(name, path)| (name.to_lowercase(), path.clone()));
    files
}

/// What tells a file from what it was before: when it was written, and its length.
pub type Stamp = (Option<SystemTime>, u64);

/// The stamp of the file at `path`, that of no file if there is none.
pub fn stamp(path: &Path) -> Stamp {
    fs::metadata(path).map_or_else(
        |_| Stamp::default(),
        |file| (file.modified().ok(), file.len()),
    )
}

/// The files and the folders of the content, each with its stamp, by path. Two that
/// are the same say that nothing changed in between.
pub fn snapshot(root: &Path) -> Vec<(PathBuf, Stamp)> {
    let mut all = Vec::new();
    walk(root, &mut |path, is_folder| {
        // A folder is written to when what it holds is, which its files say.
        let stamp = if is_folder {
            Stamp::default()
        } else {
            stamp(&path)
        };
        all.push((path, stamp));
    });
    all.sort();
    all
}

/// The folders of the content, those that hold others before them.
pub fn folders(root: &Path) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    walk(root, &mut |path, is_folder| {
        if is_folder {
            folders.push(path);
        }
    });
    folders.sort();
    folders
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_of_a_name_says_the_kind() {
        let path = Path::new("a/Old rock.Material.TOML");
        assert_eq!(name_of(path, ".material.toml"), Some("Old rock"));
        assert_eq!(name_of(path, ".texture.toml"), None);
        assert_eq!(name_of(Path::new(".material.toml"), ".material.toml"), None);
    }
}
