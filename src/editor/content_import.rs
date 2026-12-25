//! Brings the libraries of a version that kept them in the user's configuration folder
//! into the content folder, the first time that there is no content folder. Nothing of
//! the old files changes.

use super::{
    file_name::{fit_name, free_path, same_name},
    texture_library::{Deposit, TextureLibrary},
};
use crate::{
    biomes, cache, content,
    ecs::id::TextureId,
    materials::{self, Map, Pbr, Slot, SLOTS},
    models::{
        self, picture,
        settings::{self, Settings},
        usd,
    },
    textures::{self, Kind, Texture},
    trees,
};
use std::{
    collections::HashMap,
    env, fs, io,
    path::{Path, PathBuf},
};

/// Where the old libraries are.
pub struct Old {
    trees: Option<PathBuf>,
    biomes: Option<PathBuf>,
    models: Option<PathBuf>,
    materials: Option<PathBuf>,
    textures: Option<PathBuf>,
    /// The file that said which folder of the library held each asset.
    folders: Option<PathBuf>,
}

impl Old {
    /// Those of the user: what the `RG_` variable of each names, or else where the
    /// editor kept it.
    pub fn of_user() -> Self {
        let at = |variable: &str, usual: &str| {
            env::var_os(variable).map(PathBuf::from).or_else(|| {
                env::var_os("APPDATA").map(|base| PathBuf::from(base).join("Rustgine").join(usual))
            })
        };
        Self {
            trees: at("RG_TREES", "trees"),
            biomes: at("RG_BIOMES", "biomes"),
            models: at("RG_MODELS", "models"),
            materials: at("RG_MATERIALS", "materials"),
            textures: at("RG_TEXTURES", "textures"),
            folders: at("RG_FOLDERS", "library.rgfolders"),
        }
    }
}

/// Where each asset goes, as the old file of the folders says.
#[derive(Default)]
struct Places {
    /// The folders, under the content folder.
    folders: Vec<PathBuf>,
    /// The folder of an asset, by its kind and its name or identity.
    of: HashMap<(String, String), PathBuf>,
}

impl Places {
    fn parse(text: &str) -> Self {
        let mut places = Self::default();
        let mut numbers: HashMap<&str, PathBuf> = HashMap::new();
        let mut lines = text.lines().filter_map(|line| line.split_once('='));
        if lines.next() != Some(("rgfolders", "1")) {
            return places;
        }
        for (kind, rest) in lines {
            if kind == "folder" {
                let mut parts = rest.splitn(3, ' ');
                let (Some(number), Some(parent), Some(name)) =
                    (parts.next(), parts.next(), parts.next())
                else {
                    continue;
                };
                // A folder that starts with a dot would be left out of the content.
                let name = fit_name(name.trim_start_matches('.'), "Folder");
                let within = numbers.get(parent).cloned().unwrap_or_default();
                let path = within.join(name);
                numbers.insert(number, path.clone());
                places.folders.push(path);
            } else if let Some((number, value)) = rest.split_once(' ') {
                if let Some(folder) = numbers.get(number) {
                    let asset = (kind.to_owned(), value.to_owned());
                    places.of.insert(asset, folder.clone());
                }
            }
        }
        places
    }

    /// The folder of an asset under `root`.
    fn folder(&self, root: &Path, kind: &str, value: &str) -> PathBuf {
        let asset = (kind.to_owned(), value.to_owned());
        self.of
            .get(&asset)
            .map_or_else(|| root.to_owned(), |folder| root.join(folder))
    }
}

/// The files of an old library, which are all in one folder.
fn files(folder: &Option<PathBuf>, extension: &str) -> Vec<(String, PathBuf)> {
    let suffix = format!(".{extension}");
    folder
        .as_ref()
        .map_or_else(Vec::new, |folder| content::files(folder, &suffix))
}

fn convert_textures(
    old: &Old,
    places: &Places,
    root: &Path,
    problems: &mut Vec<String>,
) -> HashMap<TextureId, String> {
    let mut names = HashMap::new();
    for (name, path) in files(&old.textures, textures::old::EXTENSION) {
        let converted = textures::old::load(&path).and_then(|(id, texture)| {
            let value = format!("{:016x}", id.bits());
            let folder = places.folder(root, "texture", &value);
            let file = folder.join(format!("{name}{}", textures::file::SUFFIX));
            textures::file::save(id, &texture, &file).map_err(|error| error.to_string())?;
            names.insert(id, name.clone());
            Ok(())
        });
        if let Err(error) = converted {
            problems.push(format!("{}: {error}", path.display()));
        }
    }
    names
}

/// The material of the pictures that a file of version 1 holds, which become textures.
fn of_pictures(
    name: &str,
    params: materials::Params,
    pictures: [Option<materials::old::Embedded>; 4],
    textures: &mut Deposit,
) -> Result<Pbr, String> {
    let mut material = Pbr {
        params,
        ..Pbr::default()
    };
    for (slot, embedded) in SLOTS.into_iter().zip(pictures) {
        let Some(embedded) = embedded else {
            continue;
        };
        let decoded = picture::decode(&embedded.png)?;
        let kind = slot.kind_of(&decoded);
        let mut texture = Texture::new(&embedded.source, &decoded, kind)?;
        if slot == Slot::Color {
            texture.coverage = params.cutoff;
        }
        material.maps[slot as usize] = Some(Map {
            texture: textures.add(&format!("{name} {}", slot.suffix()), &texture)?,
            // A grey picture has the same in every channel.
            channel: if kind == Kind::Packed {
                embedded.channel
            } else {
                0
            },
        });
    }
    Ok(material)
}

fn convert_materials(
    old: &Old,
    places: &Places,
    root: &Path,
    names: &HashMap<TextureId, String>,
    problems: &mut Vec<String>,
) {
    let library = TextureLibrary::open(Some(root.to_owned()));
    let mut deposit = library.deposit();
    let mut taken: Vec<String> = Vec::new();
    for (name, path) in files(&old.materials, materials::old::EXTENSION) {
        let converted = materials::old::load(&path).and_then(|(id, maps)| {
            let material = match maps {
                materials::old::Maps::Textures(material) => material,
                materials::old::Maps::Pictures(params, pictures) => {
                    let textures = deposit.as_mut().map_err(|error| error.clone())?;
                    of_pictures(&name, params, pictures, textures)?
                }
            };
            let value = format!("{:016x}", id.bits());
            let folder = places.folder(root, "material", &value);
            let is_taken = |name: &str| taken.iter().any(|other| same_name(other, name));
            let (name, file) = free_path(&folder, &name, materials::file::SUFFIX, is_taken)?;
            let name_of = |texture: TextureId| {
                let made = || deposit.as_ref().ok()?.name(texture);
                names.get(&texture).cloned().or_else(made)
            };
            materials::file::save(id, &material, &file, &name_of)
                .map_err(|error| error.to_string())?;
            taken.push(name);
            Ok(())
        });
        if let Err(error) = converted {
            problems.push(format!("{}: {error}", path.display()));
        }
    }
}

/// Fills `root`, which is there and empty.
fn fill(old: &Old, root: &Path, problems: &mut Vec<String>) {
    let text = old
        .folders
        .as_ref()
        .and_then(|file| fs::read_to_string(file).ok());
    let places = Places::parse(&text.unwrap_or_default());
    for folder in &places.folders {
        if let Err(error) = fs::create_dir_all(root.join(folder)) {
            problems.push(format!("{}: {error}", folder.display()));
        }
    }
    let names = convert_textures(old, &places, root, problems);
    convert_materials(old, &places, root, &names, problems);
    for (name, path) in files(&old.trees, trees::file::OLD_EXTENSION) {
        let file = places
            .folder(root, "tree", &name)
            .join(format!("{name}{}", trees::file::SUFFIX));
        let converted = trees::file::load_old(&path)
            .and_then(|tree| trees::file::save(&tree, &file).map_err(|error| error.to_string()));
        if let Err(error) = converted {
            problems.push(format!("{}: {error}", path.display()));
        }
    }
    for (name, path) in files(&old.biomes, biomes::file::OLD_EXTENSION) {
        let file = places
            .folder(root, "biome", &name)
            .join(format!("{name}{}", biomes::file::SUFFIX));
        let converted = biomes::file::load(&path)
            .and_then(|biome| biomes::file::save(&biome, &file).map_err(|error| error.to_string()));
        if let Err(error) = converted {
            problems.push(format!("{}: {error}", path.display()));
        }
    }
    for (name, path) in files(&old.models, models::file::EXTENSION) {
        let copied = models::file::load_id(&path).and_then(|id| {
            let value = format!("{:016x}", id.bits());
            let file = places
                .folder(root, "model", &value)
                .join(format!("{name}.{}", models::file::EXTENSION));
            fs::copy(&path, file).map_err(|error| error.to_string())
        });
        if let Err(error) = copied {
            problems.push(format!("{}: {error}", path.display()));
        }
    }
}

/// Makes the content folder `root` from the old libraries, if it is not there. It is
/// made aside and takes its place once it is whole. Returns what could not be brought.
pub fn import(old: &Old, root: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    if root.exists() {
        return problems;
    }
    let mut aside = root.as_os_str().to_owned();
    aside.push(".importing");
    let aside = PathBuf::from(aside);
    // What an import that did not end left goes first.
    let made = match fs::remove_dir_all(&aside) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => fs::create_dir_all(&aside),
    };
    match made {
        Ok(()) => {
            fill(old, &aside, &mut problems);
            if let Err(error) = fs::rename(&aside, root) {
                problems.push(format!("{}: {error}", root.display()));
            }
        }
        Err(error) => problems.push(format!("{}: {error}", aside.display())),
    }
    problems
}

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
/// remembered in `cache`. Returns what to say of those that stay as they were.
pub fn adopt_models(root: &Path, cache: Option<&Path>) -> Vec<String> {
    let suffix = format!(".{}", models::file::EXTENSION);
    let materials: HashMap<_, String> = content::files(root, materials::file::SUFFIX)
        .into_iter()
        .filter_map(|(name, path)| Some((materials::file::load(&path).ok()?.0, name)))
        .collect();
    let mut notes = Vec::new();
    for (name, path) in content::files(root, &suffix) {
        let text = path.with_file_name(format!("{name}{}", settings::SUFFIX));
        // One that has its text, or a USD file beside it, is not looked at.
        if text.exists() || settings::source_path(&text).as_ref() != Some(&path) {
            continue;
        }
        let adopted = models::file::load(&path).and_then(|model| {
            let kept = keep_usd(&model, &text);
            let name_of = |id| materials.get(&id).cloned();
            settings::save(&Settings::of(&model), &text, &name_of)
                .map_err(|error| error.to_string())?;
            match kept {
                Ok(()) => {
                    if let Some(cache) = cache {
                        cache::remember_origin(cache, model.id, Path::new(&model.source));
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
    use crate::{
        ecs::id::{MaterialId, ModelId},
        models::{
            file::{checksum, Writer},
            model::Picture,
        },
    };

    /// A material of version 1, which holds its pictures, as that version wrote it.
    fn embedded_file(id: MaterialId, pictures: [Option<(u32, &[u8])>; 4]) -> Vec<u8> {
        let mut body = Writer::default();
        body.word(0);
        // The colour, metal, roughness, relief, tiling, cutoff and flags.
        body.floats(&[1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 0.5]);
        body.word(0);
        for picture in pictures {
            body.word(u32::from(picture.is_some()));
            if let Some((channel, png)) = picture {
                body.text("rock.png");
                body.word(channel);
                body.word(4);
                body.word(4);
                body.count(png.len());
                body.0.extend_from_slice(png);
            }
        }
        let mut out = Writer::default();
        out.0.extend(*b"RGMATER\0");
        out.word(1);
        out.long(id.bits());
        out.long(0);
        out.long(body.0.len() as u64);
        out.long(checksum(&body.0));
        out.0.extend(body.0);
        out.0
    }

    /// The old libraries come into the content folder, in their folders, and stay as
    /// they were. The pictures that a material held become textures, one for those
    /// that two slots read.
    #[test]
    fn the_old_libraries_come_into_the_content() {
        let at = env::temp_dir().join(format!("rustgine-import-{}", std::process::id()));
        for folder in ["materials", "trees"] {
            fs::create_dir_all(at.join(folder)).unwrap();
        }
        let png = |rgba: [u8; 4]| {
            let size = [4, 4];
            let rgba = rgba.repeat(16);
            picture::encode(&Picture { size, rgba }).unwrap()
        };
        // An ORM picture, whose green and blue the material reads.
        let (color, orm) = (png([200, 90, 10, 0]), png([255, 80, 0, 255]));
        let id = MaterialId::random();
        let pictures = [
            Some((0, &color[..])),
            None,
            Some((1, &orm[..])),
            Some((2, &orm[..])),
        ];
        let material = embedded_file(id, pictures);
        fs::write(at.join("materials/Rock.rgmaterial"), &material).unwrap();
        fs::write(at.join("trees/Old pine.rgtree"), "rgtree=1\nseed=9\n").unwrap();
        let folders = format!(
            "rgfolders=1\nfolder=1 0 Props\nmaterial=1 {:016x}\ntree=1 Old pine\n",
            id.bits()
        );
        fs::write(at.join("library.rgfolders"), folders).unwrap();

        let old = Old {
            trees: Some(at.join("trees")),
            biomes: None,
            models: None,
            materials: Some(at.join("materials")),
            textures: None,
            folders: Some(at.join("library.rgfolders")),
        };
        let root = at.join("content");
        assert_eq!(import(&old, &root), Vec::<String>::new());

        let (read_id, read) =
            materials::file::load(&root.join("Props/Rock.material.toml")).unwrap();
        let [color, normal, roughness, metal] = read.maps;
        assert_eq!(read_id, id);
        assert_eq!(read.params.tiling, [2.0, 2.0]);
        assert!(color.is_some() && normal.is_none());
        let (roughness, metal) = (roughness.unwrap(), metal.unwrap());
        assert_eq!(roughness.texture, metal.texture);
        assert_eq!((roughness.channel, metal.channel), (1, 2));
        assert_eq!(content::files(&root, textures::file::SUFFIX).len(), 2);
        let tree = trees::file::load(&root.join("Props/Old pine.tree.toml")).unwrap();
        assert_eq!(tree.params.seed, 9);
        assert_eq!(
            fs::read(at.join("materials/Rock.rgmaterial")).unwrap(),
            material
        );
        // Once there is content, nothing more comes.
        fs::write(at.join("trees/Late.rgtree"), "rgtree=1\n").unwrap();
        assert_eq!(import(&old, &root), Vec::<String>::new());
        assert!(!root.join("Late.tree.toml").exists());
        fs::remove_dir_all(at).unwrap();
    }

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

        let notes = adopt_models(&root, Some(&at.join("cache")));
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(root.join("Kept.usda").is_file() && !root.join("Kept.rgmodel").exists());
        // Import again reads the file that it came from, not its copy.
        let origins = fs::read_dir(at.join("cache")).unwrap().flatten();
        let origins: Vec<String> = origins
            .filter(|file| file.path().extension().is_some_and(|end| end == "origin"))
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
            adopt_models(&root, Some(&at.join("cache"))),
            Vec::<String>::new()
        );
        fs::remove_dir_all(at).unwrap();
    }
}
