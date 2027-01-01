//! The library of materials: one `.material.toml` file each, in the content folder.
//! The one that is chosen is edited in memory, where the views follow it at once, and
//! written as soon as a change is made.

use super::{
    file_name::{file_name, fit_name, free_path, is_named_after, same_name},
    texture_library::{self, TextureLibrary},
};
use crate::{
    biomes::biome::GrassLook,
    content::{self, Stamp},
    ecs::id::{MaterialId, TextureId},
    materials::{self, file, Map, Params, Pbr, Slot},
    renderer::Models,
    terrain::ground::Ground,
    textures::{self, TextureFiles},
};
use std::{
    collections::HashSet,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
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
    /// The textures that it wears.
    textures: Vec<TextureId>,
    /// The texture of its base color, and the colour that multiplies it, linear.
    base_color: (Option<TextureId>, [f32; 3]),
    path: PathBuf,
    /// Its file as it was when it was last read or written.
    stamp: Stamp,
}

struct Selection {
    id: MaterialId,
    /// Read when it is first asked for. Why the file could not be, if it could not.
    material: Option<Result<Pbr, String>>,
}

pub struct MaterialLibrary {
    /// The content folder.
    root: Option<PathBuf>,
    /// By name.
    entries: Vec<Entry>,
    /// The files of the folder that are not listed: damaged, or copies of another.
    ignored: Vec<String>,
    selection: Option<Selection>,
    /// Materials whose files changed, for the renderer to load again.
    renewed: Vec<MaterialId>,
    /// Scratch of `serve`, kept from one frame to the next for its room.
    wanted: HashSet<MaterialId>,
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
    /// How many of them the library had: those after are of this import.
    found: usize,
    /// Where the textures of the materials go.
    pub textures: texture_library::Deposit,
    /// Whether the user is asked about the names that the library has already.
    pub asks: bool,
}

impl Deposit {
    /// The name of a material, to say it in a file that refers to it.
    pub fn name(&self, id: MaterialId) -> Option<String> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(entry.name.clone())
    }

    pub fn has(&self, id: MaterialId) -> bool {
        self.entries.iter().any(|entry| entry.id == id)
    }

    /// Has the import ask about the names that the library has already.
    pub fn asking(mut self) -> Self {
        self.asks = true;
        self
    }

    /// The material of that name.
    pub fn named(&self, name: &str) -> Option<MaterialId> {
        let mut entries = self.entries.iter();
        let entry = entries.find(|entry| same_name(&entry.name, name))?;
        Some(entry.id)
    }

    /// What the file of a material holds, if it can be read.
    pub fn load(&self, id: MaterialId) -> Option<Pbr> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        file::load(&entry.path).ok().map(|(_, material)| material)
    }

    /// The materials that wear a texture.
    pub fn wearers(&self, texture: TextureId) -> Vec<MaterialId> {
        let wears = |entry: &&Entry| entry.textures.contains(&texture);
        let entries = self.entries.iter().filter(wears);
        entries.map(|entry| entry.id).collect()
    }

    /// Writes over a material, which keeps its identity and its name.
    pub fn replace(&mut self, id: MaterialId, material: &Pbr) -> Result<(), String> {
        let entry = self.entries.iter_mut().find(|entry| entry.id == id);
        let entry = entry.ok_or("The material is missing.")?;
        let name_of = |texture| self.textures.name(texture);
        file::save(id, material, &entry.path, &name_of)
            .map_err(|error| format!("Could not save {}\n\n{error}", entry.path.display()))?;
        entry.content = material.content();
        entry.textures = worn(material);
        entry.base_color = base_color(material);
        entry.stamp = content::stamp(&entry.path);
        Ok(())
    }

    /// `name`, or the first after it that no material has.
    pub fn free_name(&self, name: &str) -> String {
        let taken = |name: &str| self.named(name).is_some();
        free_path(&self.folder, name, file::SUFFIX, taken)
            .map_or_else(|_| name.to_owned(), |(name, _)| name)
    }

    /// The material of the library that is the same as this one and is named after
    /// `name`, or else a new one under that name, or the first free one after it.
    pub fn add(&mut self, name: &str, material: &Pbr) -> Result<MaterialId, String> {
        self.add_among(name, material, 0)
    }

    /// A new material under `name`, or the first free one after it, whatever the library
    /// holds already. One that this import has made so is not made twice.
    pub fn add_own(&mut self, name: &str, material: &Pbr) -> Result<MaterialId, String> {
        self.add_among(name, material, self.found)
    }

    /// The same as `add`, where only the materials from `first` on can be that one.
    fn add_among(
        &mut self,
        name: &str,
        material: &Pbr,
        first: usize,
    ) -> Result<MaterialId, String> {
        let name = fit_name(name, NEW_NAME);
        let content = material.content();
        let known = self
            .entries
            .iter()
            .skip(first)
            .find(|entry| entry.content == content && is_named_after(&entry.name, &name));
        if let Some(known) = known {
            return Ok(known.id);
        }
        let taken = |name: &str| {
            self.entries
                .iter()
                .any(|entry| same_name(&entry.name, name))
        };
        let (name, path) = free_path(&self.folder, &name, file::SUFFIX, taken)?;
        let id = MaterialId::random();
        file::save(id, material, &path, &|texture| self.textures.name(texture))
            .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
        self.entries.push(Entry {
            name,
            id,
            content,
            textures: worn(material),
            base_color: base_color(material),
            stamp: content::stamp(&path),
            path,
        });
        Ok(id)
    }
}

/// The textures that a material wears.
fn worn(material: &Pbr) -> Vec<TextureId> {
    material
        .maps
        .iter()
        .flatten()
        .map(|map| map.texture)
        .collect()
}

/// The texture of the base color of a material, and the colour that multiplies it.
fn base_color(material: &Pbr) -> (Option<TextureId>, [f32; 3]) {
    let map = material.map(Slot::Color).map(|map| map.texture);
    (map, material.params.color)
}

/// What the texture `id` of the content is called.
fn texture_name(root: &Option<PathBuf>, id: TextureId) -> Option<String> {
    content::files(root.as_deref()?, textures::file::SUFFIX)
        .into_iter()
        .find(|(_, path)| textures::file::load_header(path).is_ok_and(|(found, _)| found == id))
        .map(|(name, _)| name)
}

impl MaterialLibrary {
    pub fn open(root: Option<PathBuf>) -> Self {
        let mut library = Self {
            root,
            entries: Vec::new(),
            ignored: Vec::new(),
            selection: None,
            renewed: Vec::new(),
            wanted: HashSet::new(),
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

    /// A number that changes when what a material looks like does: its numbers, its
    /// textures or their files. 0 for one that the library does not have.
    pub fn look(&self, id: MaterialId, textures: &TextureFiles) -> u64 {
        let Some(entry) = self.entries.iter().find(|entry| entry.id == id) else {
            return 0;
        };
        let mut hasher = DefaultHasher::new();
        entry.content.hash(&mut hasher);
        for texture in &entry.textures {
            textures
                .get(texture)
                .map(|file| file.revision)
                .hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Looks for the files again. A material whose file changed is renewed; one whose
    /// file can no longer be read stays as it was.
    pub fn scan(&mut self) {
        let root = self.root.as_deref();
        let found = root.map_or_else(Vec::new, |root| content::files(root, file::SUFFIX));
        let before = std::mem::take(&mut self.entries);
        self.ignored.clear();
        for (name, path) in found {
            let stamp = content::stamp(&path);
            match file::load(&path) {
                Ok((id, material)) => match self.name(id) {
                    Some(first) => {
                        let ignored = format!("{name}: a copy of {first}.");
                        self.ignored.push(ignored);
                    }
                    None => self.entries.push(Entry {
                        name,
                        id,
                        content: material.content(),
                        textures: worn(&material),
                        base_color: base_color(&material),
                        path,
                        stamp,
                    }),
                },
                Err(error) => {
                    self.ignored.push(format!("{name}: {error}"));
                    let kept = before.iter().find(|entry| entry.path == path);
                    if let Some(kept) = kept.filter(|kept| self.name(kept.id).is_none()) {
                        self.entries.push(kept.clone());
                    }
                }
            }
        }
        let changed: Vec<MaterialId> = self
            .entries
            .iter()
            .filter(|entry| {
                before
                    .iter()
                    .any(|old| old.id == entry.id && old.stamp != entry.stamp)
            })
            .map(|entry| entry.id)
            .collect();
        // The chosen one is read again if its file changed or left.
        if let Some(id) = self.selected() {
            if changed.contains(&id) || self.name(id).is_none() {
                self.select(id);
            }
        }
        self.renewed.extend(changed);
    }

    /// Reads the folder and every file that is drawn again.
    pub fn read_again(&mut self) {
        self.scan();
        self.renewed
            .extend(self.entries.iter().map(|entry| entry.id));
        if let Some(id) = self.selected() {
            self.select(id);
        }
    }

    /// The name of a material, `None` if the library does not have it.
    pub fn name(&self, id: MaterialId) -> Option<&str> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(&entry.name)
    }

    /// The texture of the base color of a material, and the colour that multiplies it.
    pub fn base_color(&self, id: MaterialId) -> Option<(Option<TextureId>, [f32; 3])> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(entry.base_color)
    }

    pub fn path(&self, id: MaterialId) -> Option<PathBuf> {
        self.file(id).map(Path::to_path_buf)
    }

    /// The same, without a copy of it.
    pub fn file(&self, id: MaterialId) -> Option<&Path> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(&entry.path)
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
        file::save(id, material, &path, &|texture| {
            texture_name(&self.root, texture)
        })
        .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
        let (content, textures) = (material.content(), worn(material));
        let base_color = base_color(material);
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.content = content;
            entry.textures = textures;
            entry.base_color = base_color;
            entry.stamp = content::stamp(&path);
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
        let taken = |name: &str| {
            self.entries
                .iter()
                .any(|entry| same_name(&entry.name, name))
        };
        let (_, path) = free_path(&folder, name, file::SUFFIX, taken)?;
        let id = MaterialId::random();
        file::save(id, material, &path, &|texture| {
            texture_name(&self.root, texture)
        })
        .map_err(|error| format!("Could not save {}\n\n{error}", path.display()))?;
        self.scan();
        Ok(id)
    }

    fn made_folder(&self) -> Result<PathBuf, String> {
        let folder = self
            .root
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
            found: self.entries.len(),
            entries: self.entries.clone(),
            textures: textures.deposit()?,
            asks: false,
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
        let new = old.with_file_name(format!("{name}{}", file::SUFFIX));
        let taken = self
            .entries
            .iter()
            .any(|entry| entry.id != id && same_name(&entry.name, name));
        // Windows takes a change of letter case alone for the same file.
        if taken || (new.exists() && !same_name(name, current)) {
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

    /// Has the renderer load the materials that its models refer to, those of the layers
    /// of the ground, of the grass and the one that the preview shows, with their textures,
    /// and let go of the others; the same for the models and the grass of the test patch of
    /// the biome editor, while there is one. Call it every frame, after the models.
    pub fn serve(
        &mut self,
        models: &mut Models,
        patch: Option<(&mut Models, &GrassLook)>,
        ground: &Ground,
        previewed: Option<MaterialId>,
        textures: &TextureLibrary,
    ) {
        if previewed.is_some() && !models.knows(*PREVIEW_SPHERE) {
            models.add(materials::preview_sphere(*PREVIEW_SPHERE));
        }
        let renewed = std::mem::take(&mut self.renewed);
        models.use_textures(textures.files());
        let looks = ground.grass_looks();
        let grass = (looks.iter().flatten()).flat_map(GrassLook::materials);
        let others = ground.materials().chain(grass);
        let mut wanted = std::mem::take(&mut self.wanted);
        self.load(models, others.chain(previewed), &renewed, &mut wanted);
        if let Some((patch, grass)) = patch {
            patch.use_textures(textures.files());
            // The patch has the ground of a new map.
            self.load(patch, grass.materials(), &renewed, &mut wanted);
        }
        self.wanted = wanted;
    }

    fn load(
        &self,
        models: &mut Models,
        others: impl Iterator<Item = MaterialId>,
        renewed: &[MaterialId],
        wanted: &mut HashSet<MaterialId>,
    ) {
        wanted.clear();
        wanted.extend(models.linked_materials());
        wanted.extend(others);
        models.keep_materials(|id| wanted.contains(&id));
        for &id in wanted.iter() {
            let stale = !models.knows_material(id)
                || renewed.contains(&id)
                || models.material_outdated(id)
                || (models.lacks_material(id) && self.entries.iter().any(|entry| entry.id == id));
            if stale {
                match self.path(id) {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A file changed by another program renews its material, and one that can no
    /// longer be read leaves the material as it was.
    #[test]
    fn a_material_follows_its_file_while_it_can_be_read() {
        let folder = format!("rustgine-materials-{:x}", MaterialId::random().bits());
        let root = std::env::temp_dir().join(folder);
        let mut library = MaterialLibrary::open(Some(root.clone()));
        let id = library.add().unwrap();
        let path = library.path(id).unwrap();
        let text = fs::read_to_string(&path).unwrap();

        fs::write(&path, format!("{text}roughness = \n")).unwrap();
        library.scan();
        assert!(library.path(id).is_some() && library.renewed.is_empty());
        assert_eq!(library.ignored().len(), 1);

        fs::write(&path, format!("{text}# Another length.\n")).unwrap();
        library.scan();
        assert_eq!(library.renewed, [id]);
        assert!(library.ignored().is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
