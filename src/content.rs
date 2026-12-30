//! The content folder: the assets of the owner as files, which Git ignores, in the
//! folders that the user makes. The end of the name of a file says what it holds. CPU
//! only, no Direct3D.

use std::{
    env, fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

const FOLDER: &str = "content";

/// The most names that are tried for a copy of a file.
const COPIES: usize = 1000;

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

/// The parts of a path that a text file of the content writes, or `None` for one that
/// could leave the content folder.
fn parts(written: &str) -> Option<Vec<&str>> {
    let parts: Vec<&str> = written.split(['/', '\\']).collect();
    parts
        .iter()
        .all(|part| !matches!(*part, "" | "." | "..") && !part.contains(':'))
        .then_some(parts)
}

/// Whether `written` can be the path of a file of the content.
pub fn is_written(written: &str) -> bool {
    parts(written).is_some()
}

/// Where the path that a text file writes leads: a file under `root`.
pub fn within(root: &Path, written: &str) -> Option<PathBuf> {
    let mut path = root.to_owned();
    path.extend(parts(written)?);
    Some(path)
}

/// The same under the folder of the content.
pub fn file_of(written: &str) -> Option<PathBuf> {
    within(&root()?, written)
}

/// The path of `file` as the text files write it: from `root`, with `/`. `None` if the
/// file is not there or is not under it.
pub fn relative(root: &Path, file: &Path) -> Option<String> {
    // Both in the letter case of the disk, and without links or `..`.
    let (root, file) = (root.canonicalize().ok()?, file.canonicalize().ok()?);
    let inside = file.strip_prefix(root).ok()?;
    let parts: Option<Vec<&str>> = inside.iter().map(|part| part.to_str()).collect();
    Some(parts?.join("/")).filter(|path| !path.is_empty())
}

/// The same for a path that was made from `root`, whether or not the file is there.
pub fn lexical(root: &Path, file: &Path) -> Option<String> {
    let inside = file.strip_prefix(root).ok()?;
    let parts: Option<Vec<&str>> = inside.iter().map(|part| part.to_str()).collect();
    Some(parts?.join("/")).filter(|path| !path.is_empty())
}

/// The file that a path typed in a field means: from `root`, unless it says where it
/// starts.
pub fn typed(root: &Path, text: &str) -> PathBuf {
    let text = text.trim().trim_matches('"');
    let path = Path::new(text);
    if path.is_absolute() {
        path.to_owned()
    } else {
        root.join(text)
    }
}

/// `file` as a file of the content under `root`: where it is if it is in it already, or
/// else a copy of it in `folder`, under its own name or the first one after it that no
/// other file has and that `taken` does not keep for another asset. Nothing is written
/// over.
pub fn bring_in(
    root: &Path,
    file: &Path,
    folder: &Path,
    taken: impl Fn(&Path) -> bool,
) -> Result<PathBuf, String> {
    if let Some(inside) = relative(root, file).and_then(|path| within(root, &path)) {
        return Ok(inside);
    }
    let failed = |error| format!("Could not copy {}\n\n{error}", file.display());
    let bytes = fs::read(file).map_err(failed)?;
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let extension = file.extension().unwrap_or_default().to_string_lossy();
    let extension = extension.to_ascii_lowercase();
    fs::create_dir_all(folder).map_err(failed)?;
    for number in 1..COPIES {
        let name = match number {
            1 => format!("{stem}.{extension}"),
            _ => format!("{stem}-{number}.{extension}"),
        };
        let copy = folder.join(name);
        match fs::read(&copy) {
            Ok(there) if there == bytes => return Ok(copy),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && !taken(&copy) => {
                fs::write(&copy, &bytes).map_err(failed)?;
                return Ok(copy);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(failed(error)),
        }
    }
    Err(format!(
        "There are too many files named {stem} in {}.",
        folder.display()
    ))
}

/// Whether a text of the kind `suffix` other than `text` would take `file` for its own,
/// as it has the name of that text. A copy under such a name would change that asset.
pub fn is_of_another(file: &Path, suffix: &str, text: &Path) -> bool {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let other = file.with_file_name(format!("{stem}{suffix}"));
    other.is_file() && !other.as_os_str().eq_ignore_ascii_case(text)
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

    /// A file of the content is referred to where it is, another one is copied in
    /// without writing over anything, and no written path leaves the content.
    #[test]
    fn referenced_files_stay_in_the_content() {
        let folder = env::temp_dir().join(format!("rustgine-paths-{}", std::process::id()));
        let root = folder.join("content");
        fs::create_dir_all(root.join("Props")).unwrap();
        fs::write(root.join("Props/rock.png"), "inside").unwrap();
        fs::write(folder.join("rock.png"), "outside").unwrap();

        let inside = bring_in(&root, &root.join("Props/rock.png"), &root, |_| false).unwrap();
        assert_eq!(relative(&root, &inside).as_deref(), Some("Props/rock.png"));
        let into = root.join("Props");
        let copy = bring_in(&root, &folder.join("rock.png"), &into, |_| false).unwrap();
        assert_eq!(relative(&root, &copy).as_deref(), Some("Props/rock-2.png"));
        assert_eq!(
            fs::read_to_string(root.join("Props/rock.png")).unwrap(),
            "inside"
        );
        // The same file again is the same copy.
        assert_eq!(
            bring_in(&root, &folder.join("rock.png"), &into, |_| false).unwrap(),
            copy
        );

        // A name that another asset would take for its own file is passed over.
        fs::write(into.join("moss.texture.toml"), "").unwrap();
        fs::write(folder.join("moss.png"), "outside").unwrap();
        let moss = |text: &Path| {
            bring_in(&root, &folder.join("moss.png"), &into, |copy| {
                is_of_another(copy, ".texture.toml", text)
            })
        };
        let other = moss(&into.join("rock.texture.toml")).unwrap();
        assert_eq!(relative(&root, &other).as_deref(), Some("Props/moss-2.png"));
        let own = moss(&into.join("Moss.texture.toml")).unwrap();
        assert_eq!(relative(&root, &own).as_deref(), Some("Props/moss.png"));

        assert_eq!(
            within(&root, "Props\\rock.png"),
            Some(root.join("Props").join("rock.png"))
        );
        for outside in [
            "../rock.png",
            "/rock.png",
            "C:/rock.png",
            "Props//rock.png",
            "",
        ] {
            assert_eq!(within(&root, outside), None, "{outside}");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_end_of_a_name_says_the_kind() {
        let path = Path::new("a/Old rock.Material.TOML");
        assert_eq!(name_of(path, ".material.toml"), Some("Old rock"));
        assert_eq!(name_of(path, ".texture.toml"), None);
        assert_eq!(name_of(Path::new(".material.toml"), ".material.toml"), None);
    }
}
