//! The library of materials: one `.rgmaterial` file each, in a folder of the user's.
//! The one that is chosen is edited in memory, where the views follow it at once, and
//! written as soon as a change is made.

use super::{
    file_name::{file_name, fit_name, free_path},
    texture_library::{self, TextureLibrary},
};
use crate::{
    ecs::id::{MaterialId, TextureId},
    materials::{self, file, Map, Params, Pbr, Slot, SLOTS},
    models::picture,
    renderer::Models,
    textures::{Kind, Texture},
};
use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

/// The name of a new material.
const NEW_NAME: &str = "Material";

/// The model that the preview of a material wears it on. It is in no file.
pub static PREVIEW_SPHERE: LazyLock<crate::ecs::id::ModelId> =
    LazyLock::new(crate::ecs::id::ModelId::random);

/// A material of the library.
#[derive(Clone)]
pub struct Entry {
    /// The name of the file, without its extension.
    pub name: String,
    pub id: MaterialId,
    /// What `Pbr::content` says of it.
    content: u64,
}

struct Selection {
    id: MaterialId,
    /// Read when it is first asked for. Why the file could not be, if it could not.
    material: Option<Result<Pbr, String>>,
}

pub struct MaterialLibrary {
    /// `RG_MATERIALS`, or `Rustgine\materials` in the user's configuration folder.
    folder: Option<PathBuf>,
    /// By name.
    entries: Vec<Entry>,
    /// The files of the folder that are not listed: damaged, or copies of another.
    ignored: Vec<String>,
    selection: Option<Selection>,
    /// Materials whose files changed, for the renderer to load again.
    renewed: Vec<MaterialId>,
    /// The chosen material is not in its file yet.
    pub changed: bool,
    /// Asks for it to be saved, between frames.
    pub save_asked: bool,
    /// Asks for the dialog that chooses a picture to make the texture of a slot of,
    /// between frames.
    pub picture_asked: Option<Slot>,
}

/// Where an import puts the materials that it makes, on its own thread.
pub struct Deposit {
    folder: PathBuf,
    entries: Vec<Entry>,
    /// Where the textures of the materials go.
    pub textures: texture_library::Deposit,
}

/// Whether `name` is `base`, or `base` with the number that a taken name gets.
fn is_named_after(name: &str, base: &str) -> bool {
    let (name, base) = (name.to_lowercase(), base.to_lowercase());
    name.strip_prefix(&base).is_some_and(|rest| {
        rest.is_empty()
            || rest
                .strip_prefix(' ')
                .is_some_and(|number| number.parse::<u32>().is_ok())
    })
}

impl Deposit {
    pub fn has(&self, id: MaterialId) -> bool {
        self.entries.iter().any(|entry| entry.id == id)
    }

    /// The material of the library that is the same as this one and is named after
    /// `name`, or else a new one under that name, or the first free one after it.
    pub fn add(&mut self, name: &str, material: &Pbr) -> Result<MaterialId, String> {
        let name = fit_name(name, NEW_NAME);
        let content = material.content();
        let known = self
            .entries
            .iter()
            .find(|entry| entry.content == content && is_named_after(&entry.name, &name));
        if let Some(known) = known {
            return Ok(known.id);
        }
        let (name, path) = free_path(&self.folder, &name, file::EXTENSION)?;
        let id = MaterialId::random();
        file::save(id, material, &path)
            .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
        self.entries.push(Entry { name, id, content });
        Ok(id)
    }
}

impl MaterialLibrary {
    pub fn open() -> Self {
        let folder = env::var_os("RG_MATERIALS").map(PathBuf::from).or_else(|| {
            env::var_os("APPDATA").map(|base| PathBuf::from(base).join("Rustgine/materials"))
        });
        let mut library = Self {
            folder,
            entries: Vec::new(),
            ignored: Vec::new(),
            selection: None,
            renewed: Vec::new(),
            changed: false,
            save_asked: false,
            picture_asked: None,
        };
        library.scan();
        library
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn ignored(&self) -> &[String] {
        &self.ignored
    }

    pub fn folder(&self) -> Option<&PathBuf> {
        self.folder.as_ref()
    }

    /// Reads the folder again. There is none until a first material is made.
    pub fn scan(&mut self) {
        let files = self
            .folder
            .as_ref()
            .and_then(|folder| fs::read_dir(folder).ok());
        let mut found: Vec<(String, PathBuf)> = files
            .into_iter()
            .flatten()
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case(file::EXTENSION))
            })
            .filter_map(|path| Some((path.file_stem()?.to_str()?.to_owned(), path)))
            .collect();
        found.sort_by_key(|(name, _)| name.to_lowercase());
        self.entries.clear();
        self.ignored.clear();
        for (name, path) in found {
            match file::load_header(&path) {
                Ok(header) if header.embedded => {
                    self.ignored.push(format!(
                        "{name}: it holds its pictures, which could not be made textures."
                    ));
                }
                Ok(header) => match self.name(header.id) {
                    Some(first) => {
                        let ignored = format!("{name}: a copy of {first}.");
                        self.ignored.push(ignored);
                    }
                    None => self.entries.push(Entry {
                        name,
                        id: header.id,
                        content: header.content,
                    }),
                },
                Err(error) => self.ignored.push(format!("{name}: {error}")),
            }
        }
        if let Some(id) = self.selection.take().map(|selection| selection.id) {
            self.select(id);
        }
    }

    /// Reads the folder and every file that is drawn again.
    pub fn read_again(&mut self) {
        self.renewed
            .extend(self.entries.iter().map(|entry| entry.id));
        self.scan();
    }

    /// The name of a material, `None` if the library does not have it.
    pub fn name(&self, id: MaterialId) -> Option<&str> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(&entry.name)
    }

    fn path(&self, id: MaterialId) -> Option<PathBuf> {
        let file = format!("{}.{}", self.name(id)?, file::EXTENSION);
        Some(self.folder.as_ref()?.join(file))
    }

    /// Chooses the material that the interface shows, if the library has it.
    pub fn select(&mut self, id: MaterialId) {
        let known = self.name(id).is_some();
        self.selection = known.then_some(Selection { id, material: None });
        self.changed = false;
    }

    pub fn selected(&self) -> Option<MaterialId> {
        self.selection.as_ref().map(|selection| selection.id)
    }

    /// The chosen material. The first call reads its file.
    pub fn material(&mut self) -> Option<Result<&Pbr, &str>> {
        let path = self.path(self.selected()?)?;
        let selection = self.selection.as_mut()?;
        let read = || file::load(&path).map(|(_, material)| material);
        let material = selection.material.get_or_insert_with(read);
        Some(material.as_ref().map_err(|error| error.as_str()))
    }

    fn edited(&mut self) -> Option<&mut Pbr> {
        self.selection.as_mut()?.material.as_mut()?.as_mut().ok()
    }

    /// Changes the numbers of the chosen material. The views follow at once, the file
    /// once `save` is called.
    pub fn set_params(&mut self, params: Params) {
        if let Some(material) = self.edited() {
            material.params = params.clamped();
            self.changed = true;
        }
    }

    /// Chooses the channel that a slot of one value reads.
    pub fn set_channel(&mut self, slot: Slot, channel: u8) {
        let map = self
            .edited()
            .and_then(|material| material.maps[slot as usize].as_mut());
        if let Some(map) = map {
            map.channel = channel;
            self.changed = true;
            self.save_asked = true;
        }
    }

    /// Gives a slot of the chosen material a texture of the library, or takes it away.
    pub fn set_texture(&mut self, slot: Slot, texture: Option<TextureId>) -> Result<(), String> {
        // It is read before it is changed.
        self.material();
        if let Some(material) = self.edited() {
            let channel = material.map(slot).map_or(0, |map| map.channel);
            material.set_map(slot, texture.map(|texture| Map { texture, channel }));
            self.save()?;
        }
        Ok(())
    }

    /// The names of the materials that wear a texture.
    pub fn users(&self, texture: TextureId) -> Vec<String> {
        let wears = |entry: &&Entry| {
            self.path(entry.id)
                .and_then(|path| file::load(&path).ok())
                .is_some_and(|(_, material)| {
                    material
                        .maps
                        .iter()
                        .flatten()
                        .any(|map| map.texture == texture)
                })
        };
        self.entries
            .iter()
            .filter(wears)
            .map(|entry| entry.name.clone())
            .collect()
    }

    /// Makes textures of the pictures that the files of version 1 hold, and has those
    /// materials refer to them. A copy of each old file is left beside it, as
    /// `name.rgmaterial.v1`.
    pub fn convert_embedded(&mut self, textures: &mut TextureLibrary) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let old: Vec<(String, PathBuf)> = fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case(file::EXTENSION))
                    && file::load_header(path).is_ok_and(|header| header.embedded)
            })
            .filter_map(|path| Some((path.file_stem()?.to_str()?.to_owned(), path)))
            .collect();
        if old.is_empty() {
            return;
        }
        match textures.deposit() {
            Ok(mut deposit) => {
                for (name, path) in old {
                    if let Err(error) = convert(&name, &path, &mut deposit) {
                        eprintln!("The material {name} could not be converted: {error}");
                    }
                }
            }
            Err(error) => eprintln!("The materials could not be converted: {error}"),
        }
        textures.scan();
        self.scan();
    }

    /// Writes the chosen material, and has the views load its file again.
    pub fn save(&mut self) -> Result<(), String> {
        self.changed = false;
        let Some(Selection {
            id,
            material: Some(Ok(material)),
        }) = &self.selection
        else {
            return Ok(());
        };
        let id = *id;
        let path = self.path(id).ok_or("The material is missing.")?;
        file::save(id, material, &path)
            .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
        let content = material.content();
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.content = content;
        }
        self.renewed.push(id);
        Ok(())
    }

    /// Adds a material without pictures. Returns its identity.
    pub fn add(&mut self) -> Result<MaterialId, String> {
        self.write_new(NEW_NAME, &Pbr::default())
    }

    fn write_new(&mut self, name: &str, material: &Pbr) -> Result<MaterialId, String> {
        let folder = self.made_folder()?;
        let (_, path) = free_path(&folder, name, file::EXTENSION)?;
        let id = MaterialId::random();
        file::save(id, material, &path)
            .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
        self.scan();
        Ok(id)
    }

    fn made_folder(&self) -> Result<PathBuf, String> {
        let folder = self
            .folder
            .clone()
            .ok_or("There is no folder for materials.")?;
        fs::create_dir_all(&folder)
            .map_err(|error| format!("Could not make {}\n\n{error}", folder.display()))?;
        Ok(folder)
    }

    /// What an import needs to add materials.
    pub fn deposit(&self, textures: &TextureLibrary) -> Result<Deposit, String> {
        Ok(Deposit {
            folder: self.made_folder()?,
            entries: self.entries.clone(),
            textures: textures.deposit()?,
        })
    }

    /// Gives a material another name. The models know it by its identity, so they keep it.
    pub fn rename(&mut self, id: MaterialId, name: &str) -> Result<(), String> {
        let name = file_name(name)?;
        let old = self.path(id).ok_or("The material is missing.")?;
        let current = self.name(id).unwrap_or_default();
        if name == current {
            return Ok(());
        }
        let new = old.with_file_name(format!("{name}.{}", file::EXTENSION));
        // Windows takes a change of letter case alone for the same file.
        if new.exists() && name.to_lowercase() != current.to_lowercase() {
            return Err(format!("There is already a material named {name}."));
        }
        fs::rename(&old, &new)
            .map_err(|error| format!("Could not rename {}\n\n{error}", old.display()))?;
        self.scan();
        Ok(())
    }

    /// Adds a copy of a material, with an identity of its own. Returns that.
    pub fn duplicate(&mut self, id: MaterialId) -> Result<MaterialId, String> {
        let from = self.path(id).ok_or("The material is missing.")?;
        let name = self.name(id).unwrap_or_default().to_owned();
        let (_, material) = file::load(&from)
            .map_err(|error| format!("Could not open {}\n\n{error}", from.display()))?;
        self.write_new(&name, &material)
    }

    /// Deletes the file of a material. The models that have it are then drawn plain.
    pub fn delete(&mut self, id: MaterialId) -> Result<(), String> {
        let path = self.path(id).ok_or("The material is missing.")?;
        fs::remove_file(&path)
            .map_err(|error| format!("Could not delete {}\n\n{error}", path.display()))?;
        self.renewed.push(id);
        self.scan();
        Ok(())
    }

    /// Has the renderer load the materials that its models refer to and the one that the
    /// preview shows, with their textures, and let go of the others; the same for the
    /// models of the test patch of the biome editor, while there is one. Call it every
    /// frame, after the models.
    pub fn serve(
        &mut self,
        models: &mut Models,
        patch: Option<&mut Models>,
        previewed: Option<MaterialId>,
        textures: &TextureLibrary,
    ) {
        if previewed.is_some() && !models.knows(*PREVIEW_SPHERE) {
            models.add(materials::preview_sphere(*PREVIEW_SPHERE));
        }
        let renewed = std::mem::take(&mut self.renewed);
        models.use_textures(textures.files());
        self.load(models, previewed, &renewed);
        if let Some(patch) = patch {
            patch.use_textures(textures.files());
            self.load(patch, None, &renewed);
        }
    }

    fn load(&self, models: &mut Models, previewed: Option<MaterialId>, renewed: &[MaterialId]) {
        let mut wanted: HashSet<MaterialId> = models.linked_materials().collect();
        wanted.extend(previewed);
        models.keep_materials(|id| wanted.contains(&id));
        for &id in &wanted {
            let path = self.path(id);
            let stale = !models.knows_material(id)
                || renewed.contains(&id)
                || models.material_outdated(id)
                || (path.is_some() && models.lacks_material(id));
            if stale {
                match path {
                    Some(path) => models.load_material(id, path),
                    None => models.miss_material(id),
                }
            }
        }
        // The numbers that are being changed are not in the file.
        if let Some(Selection {
            id,
            material: Some(Ok(material)),
        }) = &self.selection
        {
            models.set_params(*id, material.params);
        }
    }
}

/// Turns the file of a material of version 1 into one that refers to textures.
fn convert(name: &str, path: &Path, textures: &mut texture_library::Deposit) -> Result<(), String> {
    let (id, params, embedded) = file::load_embedded(path)?;
    let mut material = Pbr {
        params,
        ..Pbr::default()
    };
    for (slot, picture) in SLOTS.into_iter().zip(embedded) {
        let Some(embedded) = picture else {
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
    let mut old = path.as_os_str().to_owned();
    old.push(".v1");
    fs::copy(path, old).map_err(|error| error.to_string())?;
    file::save(id, &material, path).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        file::{checksum, Writer},
        model::Picture,
    };

    /// A file of version 1, which holds its pictures, as that version wrote it.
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

    /// The pictures that a file of version 1 holds become textures, one for those that
    /// two slots read, and the old file stays beside the new one.
    #[test]
    fn a_material_that_holds_its_pictures_is_converted() {
        let root = env::temp_dir().join(format!("rustgine-convert-{}", std::process::id()));
        fs::create_dir_all(root.join("materials")).unwrap();
        let png = |rgba: [u8; 4]| {
            let size = [4, 4];
            let rgba = rgba.repeat(16);
            picture::encode(&Picture { size, rgba }).unwrap()
        };
        // An ORM picture, whose green and blue the material reads.
        let (color, orm) = (png([200, 90, 10, 0]), png([255, 80, 0, 255]));
        let id = MaterialId::random();
        let path = root.join("materials/Rock.rgmaterial");
        let pictures = [
            Some((0, &color[..])),
            None,
            Some((1, &orm[..])),
            Some((2, &orm[..])),
        ];
        let old = embedded_file(id, pictures);
        fs::write(&path, &old).unwrap();

        let textures = root.join("textures");
        fs::create_dir_all(&textures).unwrap();
        let mut deposit = texture_library::Deposit::in_folder(textures);
        convert("Rock", &path, &mut deposit).unwrap();

        let (read_id, material) = file::load(&path).unwrap();
        let [color, normal, roughness, metal] = material.maps;
        assert_eq!(read_id, id);
        assert_eq!(material.params.tiling, [2.0, 2.0]);
        assert!(color.is_some() && normal.is_none());
        let (roughness, metal) = (roughness.unwrap(), metal.unwrap());
        assert_eq!(roughness.texture, metal.texture);
        assert_eq!((roughness.channel, metal.channel), (1, 2));
        assert_eq!(
            fs::read(root.join("materials/Rock.rgmaterial.v1")).unwrap(),
            old
        );
        assert_eq!(fs::read_dir(root.join("textures")).unwrap().count(), 2);
        fs::remove_dir_all(root).unwrap();
    }
}
