//! The files that the texts of textures and models name by their path from the content
//! folder. What the editor moves keeps being named where it goes.

use super::asset_tree::move_path;
use crate::{
    content,
    models::{lods::Origin, settings},
    textures::file,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Each file that a text names, with the text.
fn named(root: &Path) -> Vec<(PathBuf, PathBuf)> {
    let textures = content::files(root, file::SUFFIX)
        .into_iter()
        .filter_map(|(_, text)| {
            let file = content::within(root, &file::named_picture(&text)?)?;
            Some((text, file))
        });
    let models = content::files(root, settings::SUFFIX)
        .into_iter()
        .filter_map(|(_, text)| Some((settings::load(&text).ok()?, text)))
        .flat_map(|(settings, text)| {
            let levels = settings.lods.iter().filter_map(|lod| match &lod.origin {
                Origin::Path(path) => Some(path),
                Origin::None | Origin::Level(_) | Origin::File(_) => None,
            });
            let named: Vec<(PathBuf, PathBuf)> = levels
                .chain(&settings.source)
                .filter_map(|path| Some((text.clone(), content::within(root, path)?)))
                .collect();
            named
        });
    textures.chain(models).collect()
}

/// The files that the texts other than `but` name, which are not to be deleted.
pub fn named_by_others(root: &Path, but: Option<&Path>) -> Vec<PathBuf> {
    named(root)
        .into_iter()
        .filter(|(text, _)| Some(text.as_path()) != but)
        .map(|(_, file)| file)
        .collect()
}

/// Whether two paths are the same for Windows.
pub fn same_file(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b)
}

/// Where `file` is once `from`, a file or a folder, is at `to`. `None` if that does not
/// move it.
fn moved_to(file: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let mut rest = file.components();
    for part in from.components() {
        if !rest.next()?.as_os_str().eq_ignore_ascii_case(part) {
            return None;
        }
    }
    let rest = rest.as_path();
    Some(if rest.as_os_str().is_empty() {
        to.to_owned()
    } else {
        to.join(rest)
    })
}

/// Has the texts that name `from`, or a file in it, name it at `to`.
fn follow(root: &Path, from: &Path, to: &Path) -> Result<(), String> {
    let written = |old: &str| {
        let new = moved_to(&content::within(root, old)?, from, to)?;
        content::lexical(root, &new)
    };
    for (_, text) in content::files(root, file::SUFFIX) {
        if let Some(new) = file::named_picture(&text).and_then(|old| written(&old)) {
            file::name_picture(&text, Some(&new), None)?;
        }
    }
    for (_, text) in content::files(root, settings::SUFFIX) {
        let Ok(mut settings) = settings::load(&text) else {
            continue;
        };
        let before = settings.clone();
        if let Some(new) = settings.source.as_deref().and_then(written) {
            settings.source = Some(new);
        }
        for lod in &mut settings.lods {
            if let Origin::Path(path) = &mut lod.origin {
                if let Some(new) = written(path) {
                    *path = new;
                }
            }
        }
        if settings != before {
            // The materials do not change, so the comments that name them stay.
            settings::save(&settings, &text, &|_| None)
                .map_err(|error| format!("Could not save {}\n\n{error}", text.display()))?;
        }
    }
    Ok(())
}

/// Renames or moves a file or a folder of the content, and has the texts that named it
/// follow.
pub fn rename(root: Option<&Path>, from: &Path, to: &Path) -> Result<(), String> {
    move_path(from, to)?;
    match root {
        Some(root) => follow(root, from, to),
        None => Ok(()),
    }
}

/// Removes the files of an asset whose text is `text`, but for those that another text
/// names.
pub fn delete(root: Option<&Path>, text: &Path, files: Vec<PathBuf>) -> Result<(), String> {
    let kept = root.map_or_else(Vec::new, |root| named_by_others(root, Some(text)));
    for file in files {
        if !kept.iter().any(|kept| same_file(kept, &file)) {
            fs::remove_file(&file)
                .map_err(|error| format!("Could not delete {}\n\n{error}", file.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    /// A folder that moves takes the paths that lead into it along.
    #[test]
    fn what_moves_is_still_named() {
        let folder = env::temp_dir().join(format!("rustgine-references-{}", std::process::id()));
        let root = folder.join("content");
        fs::create_dir_all(root.join("Old")).unwrap();
        fs::write(root.join("Old/rock.usdz"), "usd").unwrap();
        let text = root.join("Rock.model.toml");
        let id = "4be1c07a99d2305f";
        let source = "source = \"Old/rock.usdz\" # the one\n";
        fs::write(&text, format!("version = 1\nid = \"{id}\"\n{source}")).unwrap();

        rename(Some(&root), &root.join("Old"), &root.join("New")).unwrap();
        let read = settings::load(&text).unwrap();
        assert_eq!(read.source.as_deref(), Some("New/rock.usdz"));
        assert_eq!(
            named_by_others(&root, None),
            [root.join("New").join("rock.usdz")]
        );
        assert!(named_by_others(&root, Some(&text)).is_empty());
        fs::remove_dir_all(folder).unwrap();
    }
}
