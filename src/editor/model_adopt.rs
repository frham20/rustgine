//! Gives their `.model.toml` to the models of the content folder that are only an
//! `.rgmodel`, the file that a model was before it had a text.

use super::{model_library::remember_origin, references};
use crate::{
    content, materials,
    models::{
        self,
        lods::Lod,
        settings::{self, Settings},
        usd,
    },
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

/// Why the USD file of a model cannot be kept in the place of its `.rgmodel`, or else
/// nothing, once it is.
fn keep_usd(model: &models::model::Model, text: &Path) -> Result<(), String> {
    let source = Path::new(&model.source);
    let extension = source
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|extension| usd::EXTENSIONS.contains(&extension.as_str()))
        .ok_or("it did not come from a USD file")?;
    if !source.is_file() {
        return Err(format!("its USD file, {}, is gone", model.source));
    }
    let (read, alone) = usd::import(source, model.id, Settings::of(model).replaced())?;
    if !alone {
        return Err("its USD file takes meshes from other files".into());
    }
    let shape = |model: &models::model::Model| {
        let materials: Vec<String> = model.materials.iter().map(|m| m.name.clone()).collect();
        (model.levels[0].triangles(), materials)
    };
    if shape(&read) != shape(model) {
        return Err("its USD file has changed since it was imported".into());
    }
    fs::copy(source, settings::beside(text, &extension)).map_err(|error| error.to_string())?;
    Ok(())
}

/// Gives each `.rgmodel` of the content that has no text its `.model.toml`, and keeps
/// its USD file in its place when that one gives the same model. Where that file was is
/// remembered in `origins`. Returns what to say of those that stay as they were.
pub fn adopt_models(root: &Path, origins: Option<&Path>) -> Vec<String> {
    let suffix = format!(".{}", models::file::EXTENSION);
    let materials: HashMap<_, String> = content::files(root, materials::file::SUFFIX)
        .into_iter()
        .filter_map(|(name, path)| Some((materials::file::load(&path).ok()?.0, name)))
        .collect();
    // The files of the levels of the models that have their text.
    let levels: HashSet<PathBuf> = content::files(root, settings::SUFFIX)
        .into_iter()
        .filter_map(|(_, text)| Some((settings::load(&text).ok()?, text)))
        .flat_map(|(settings, text)| {
            let files = settings.lods.iter().filter_map(Lod::file);
            files
                .map(|file| text.with_file_name(file))
                .collect::<Vec<_>>()
        })
        .collect();
    let named = references::named_by_others(root, None);
    let mut notes = Vec::new();
    for (name, path) in content::files(root, &suffix) {
        let text = path.with_file_name(format!("{name}{}", settings::SUFFIX));
        // One that has its text, or a USD file beside it, is not looked at.
        let looked_at = !levels.contains(&path)
            && !text.exists()
            && !named
                .iter()
                .any(|named| references::same_file(named, &path));
        if !looked_at || settings::source_path(&text).as_ref() != Some(&path) {
            continue;
        }
        let adopted = models::file::load(&path).and_then(|model| {
            let kept = keep_usd(&model, &text);
            let name_of = |id| materials.get(&id).cloned();
            settings::save(&Settings::of(&model), &text, &name_of)
                .map_err(|error| error.to_string())?;
            match kept {
                Ok(()) => {
                    if let Some(folder) = origins {
                        remember_origin(folder, model.id, Path::new(&model.source));
                    }
                    fs::remove_file(&path).map_err(|error| error.to_string())
                }
                Err(why) => {
                    notes.push(format!("{name}: kept as {name}{suffix}, as {why}."));
                    Ok(())
                }
            }
        });
        if let Err(error) = adopted {
            notes.push(format!("{}: {error}", path.display()));
        }
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cache, ecs::id::ModelId};
    use std::env;

    /// A model of an older version takes its text. Its USD file takes its place in the
    /// content when it is still there and gives the same model.
    #[test]
    fn an_old_model_keeps_its_usd_file_when_it_can() {
        let at = env::temp_dir().join(format!("rustgine-adopt-{}", std::process::id()));
        let (root, art) = (at.join("content"), at.join("art"));
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&art).unwrap();
        let usd_file = art.join("tri.usda");
        let text = r#"#usda 1.0
(
    upAxis = "Y"
    metersPerUnit = 1
)
def Mesh "Tri"
{
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
}
"#;
        fs::write(&usd_file, text).unwrap();
        let (mut model, _) = usd::import(&usd_file, ModelId::random(), Vec::new()).unwrap();
        models::file::save(&model, &root.join("Kept.rgmodel")).unwrap();
        model.id = ModelId::random();
        model.source = art.join("gone.usda").to_string_lossy().into_owned();
        models::file::save(&model, &root.join("Alone.rgmodel")).unwrap();

        let notes = adopt_models(&root, Some(&at.join("origins")));
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(root.join("Kept.usda").is_file() && !root.join("Kept.rgmodel").exists());
        // Importing again reads the file that it came from, not its copy.
        let origins = fs::read_dir(at.join("origins")).unwrap().flatten();
        let origins: Vec<String> = origins
            .map(|file| fs::read_to_string(file.path()).unwrap())
            .collect();
        assert_eq!(origins, [usd_file.to_string_lossy()]);
        assert!(root.join("Alone.rgmodel").is_file());
        let cache = at.join("cache");
        for name in ["Kept", "Alone"] {
            let text = root.join(format!("{name}{}", settings::SUFFIX));
            let (read, _) = cache::model(&text, Some(&cache)).unwrap();
            assert_eq!(read.levels[0].triangles(), 1);
        }
        // Once they have their text, there is nothing more to do.
        assert_eq!(
            adopt_models(&root, Some(&at.join("origins"))),
            Vec::<String>::new()
        );
        fs::remove_dir_all(at).unwrap();
    }
}
