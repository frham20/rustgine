//! The assets of the library, whatever their kind: the trees, the biomes and the
//! materials, which the user makes here, and the models and the textures, which are
//! imported, the textures also with the materials of a model.

use super::{
    asset_tree::FolderId,
    references,
    ui::{Workspace, WORKSPACES},
    EditorState,
};
use crate::{
    biomes::biome::{Biome, BiomeTree, DEFAULT_BUSH_COVER, MAX_TREES, MAX_UNDERGROWTH},
    ecs::{
        component::{Effect, Logic, Value},
        id::{EffectId, MaterialId, ModelId, TextureId},
    },
    trees::params::TreeParams,
    vfx::templates::TEMPLATES,
};
use std::path::PathBuf;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Asset {
    /// By the name of its file.
    Tree(String),
    Biome(String),
    Model(ModelId),
    Material(MaterialId),
    Texture(TextureId),
    Effect(EffectId),
}

impl Asset {
    /// The workspace that edits it.
    pub fn workspace(&self) -> Workspace {
        match self {
            Self::Tree(_) => Workspace::Trees,
            Self::Biome(_) => Workspace::Biomes,
            Self::Model(_) => Workspace::Models,
            Self::Material(_) => Workspace::Materials,
            Self::Texture(_) => Workspace::Textures,
            Self::Effect(_) => Workspace::Effects,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Tree(_) => "tree",
            Self::Biome(_) => "biome",
            Self::Model(_) => "model",
            Self::Material(_) => "material",
            Self::Texture(_) => "texture",
            Self::Effect(_) => "effect",
        }
    }
}

impl EditorState {
    /// The asset that a workspace of the library has open.
    pub fn opened(&self, workspace: Workspace) -> Option<Asset> {
        match workspace {
            Workspace::Scene => None,
            Workspace::Trees => Some(Asset::Tree(self.tree_editor.library.opened()?.into())),
            Workspace::Biomes => Some(Asset::Biome(self.biomes.library.opened()?.into())),
            Workspace::Models => self.models.selected().map(Asset::Model),
            Workspace::Materials => self.materials.selected().map(Asset::Material),
            Workspace::Textures => self.textures.selected().map(Asset::Texture),
            Workspace::Effects => self.effects.selected().map(Asset::Effect),
        }
    }

    /// The assets of a kind, in order.
    pub fn assets(&self, workspace: Workspace) -> Vec<Asset> {
        let named = |names: &[String], of: fn(String) -> Asset| {
            names.iter().cloned().map(of).collect::<Vec<_>>()
        };
        match workspace {
            Workspace::Scene => Vec::new(),
            Workspace::Trees => named(self.tree_editor.library.names(), Asset::Tree),
            Workspace::Biomes => named(self.biomes.library.names(), Asset::Biome),
            Workspace::Models => {
                let entries = self.models.entries().iter();
                entries.map(|entry| Asset::Model(entry.id)).collect()
            }
            Workspace::Materials => {
                let entries = self.materials.entries().iter();
                entries.map(|entry| Asset::Material(entry.id)).collect()
            }
            Workspace::Textures => {
                let entries = self.textures.entries().iter();
                entries.map(|entry| Asset::Texture(entry.id)).collect()
            }
            Workspace::Effects => {
                let entries = self.effects.entries().iter();
                entries.map(|entry| Asset::Effect(entry.id)).collect()
            }
        }
    }

    /// Whether the library still has the asset.
    pub fn has_asset(&self, asset: &Asset) -> bool {
        match asset {
            Asset::Tree(name) => self.tree_editor.library.names().contains(name),
            Asset::Biome(name) => self.biomes.library.names().contains(name),
            Asset::Model(id) => self.models.entries().iter().any(|entry| entry.id == *id),
            Asset::Material(id) => self.materials.entries().iter().any(|entry| entry.id == *id),
            Asset::Texture(id) => self.textures.entries().iter().any(|entry| entry.id == *id),
            Asset::Effect(id) => self.effects.get(*id).is_some(),
        }
    }

    /// The assets of every kind, with their names, in the order of those.
    pub fn all_assets(&self) -> Vec<(Asset, String)> {
        let mut assets: Vec<_> = WORKSPACES
            .into_iter()
            .flat_map(|workspace| self.assets(workspace))
            .map(|asset| {
                let name = self.asset_name(&asset);
                (asset, name)
            })
            .collect();
        assets.sort_by_cached_key(|(_, name)| name.to_lowercase());
        assets
    }

    pub fn asset_name(&self, asset: &Asset) -> String {
        match asset {
            Asset::Tree(name) | Asset::Biome(name) => name.clone(),
            Asset::Model(id) => self.models.name(*id).unwrap_or("Missing model").to_owned(),
            Asset::Material(id) => {
                let name = self.materials.name(*id);
                name.unwrap_or("Missing material").to_owned()
            }
            Asset::Texture(id) => {
                let name = self.textures.name(*id);
                name.unwrap_or("Missing texture").to_owned()
            }
            Asset::Effect(id) => {
                let name = self.effects.name(*id);
                name.unwrap_or("Missing effect").to_owned()
            }
        }
    }

    /// Whether the asset is open and has edits that its file does not have. Those of a
    /// model, of a material, of a texture and of an effect are saved as they are made.
    pub fn is_asset_unsaved(&self, asset: &Asset) -> bool {
        let trees = &self.tree_editor;
        match asset {
            Asset::Tree(name) => {
                trees.library.opened() == Some(name) && trees.library.is_unsaved(&trees.tree())
            }
            Asset::Biome(name) => {
                self.biomes.library.opened() == Some(name)
                    && self.biomes.library.is_unsaved(&self.biomes.edited)
            }
            Asset::Model(_) | Asset::Material(_) | Asset::Texture(_) | Asset::Effect(_) => false,
        }
    }

    /// Opens an asset in the workspace that edits it. The edits of the one that was open
    /// there are lost, unless it is the same.
    pub fn open_asset(&mut self, asset: &Asset) -> Result<(), String> {
        if self.opened(asset.workspace()).as_ref() == Some(asset) {
            return Ok(());
        }
        match asset {
            Asset::Tree(name) => {
                let tree = self.tree_editor.library.open(name)?;
                self.tree_editor.show(tree);
            }
            Asset::Biome(name) => {
                self.biomes.edited = self.biomes.library.open(name)?;
                self.biomes.selected = 0;
            }
            Asset::Model(id) => self.models.select(*id),
            Asset::Material(id) => self.materials.select(*id),
            Asset::Texture(id) => self.textures.select(*id),
            Asset::Effect(id) => self.effects.select(*id),
        }
        Ok(())
    }

    /// Writes the edits of the asset that a workspace has open.
    pub fn save_asset(&mut self, workspace: Workspace) -> Result<(), String> {
        match workspace {
            Workspace::Trees => {
                let tree = self.tree_editor.tree();
                self.tree_editor.library.save(&tree)
            }
            Workspace::Biomes => {
                self.biomes.library.save(&self.biomes.edited)?;
                self.update_map_biome(&self.biomes.edited.clone());
                Ok(())
            }
            Workspace::Scene
            | Workspace::Models
            | Workspace::Materials
            | Workspace::Textures
            | Workspace::Effects => Ok(()),
        }
    }

    /// Writes a tree of the library, open or not. The one that is open shows what was
    /// written.
    pub fn write_tree(&mut self, name: &str, tree: TreeParams) -> Result<(), String> {
        self.tree_editor.library.replace(name, &tree)?;
        if self.tree_editor.library.opened() == Some(name) {
            self.tree_editor.show(tree);
        }
        Ok(())
    }

    /// The same for a biome.
    pub fn write_biome(&mut self, name: &str, biome: Biome) -> Result<(), String> {
        self.biomes.library.replace(name, &biome)?;
        self.update_map_biome(&biome);
        if self.biomes.library.opened() == Some(name) {
            self.biomes.edited = biome;
            self.biomes.clamp_selection();
        }
        Ok(())
    }

    /// Gives the copy that the map has of the biome of this name what was just saved in
    /// the library, as an undo step of its own.
    fn update_map_biome(&mut self, biome: &Biome) {
        let mut ground = self.map.ground.clone();
        for kept in ground.biomes.iter_mut().flatten() {
            if kept.name.eq_ignore_ascii_case(&biome.name) {
                kept.clone_from(biome);
            }
        }
        self.edit_ground(ground);
        self.history.commit_ground(&self.map);
    }

    /// Takes off the layers the biomes that the library does not have: the only biomes
    /// are those of the library.
    pub fn drop_unlisted_biomes(&mut self) {
        let library = &self.biomes.library;
        let ground = &mut self.map.ground;
        let mut gone: Vec<String> = Vec::new();
        for layer in &mut ground.layers {
            let kept = layer.biome.map(usize::from);
            let Some(biome) = kept.and_then(|kept| ground.biomes[kept].as_ref()) else {
                continue;
            };
            if library.find(&biome.name).is_none() {
                if !gone.contains(&biome.name) {
                    gone.push(biome.name.clone());
                }
                layer.biome = None;
            }
        }
        if !gone.is_empty() {
            ground.drop_unused_biomes(&self.map.trees.placed);
            self.files.report(format!(
                "The Asset Library has none of these biomes of the map, so their layers have \
                 no biome: {}.",
                gone.join(", ")
            ));
        }
    }

    /// Takes the biome of this name off the layers that have it, as an undo step.
    fn remove_map_biome(&mut self, name: &str) {
        let mut ground = self.map.ground.clone();
        for layer in &mut ground.layers {
            let kept = layer
                .biome
                .and_then(|kept| ground.biomes[usize::from(kept)].as_ref());
            if kept.is_some_and(|biome| biome.name.eq_ignore_ascii_case(name)) {
                layer.biome = None;
            }
        }
        ground.drop_unused_biomes(&self.map.trees.placed);
        self.edit_ground(ground);
        self.history.commit_ground(&self.map);
    }

    /// Adds a new tree, biome or material.
    pub fn new_asset(&mut self, workspace: Workspace) -> Result<Option<Asset>, String> {
        Ok(match workspace {
            Workspace::Trees => {
                let tree = TreeParams::default();
                let name = tree.preset_name().unwrap_or("Tree");
                Some(Asset::Tree(self.tree_editor.library.add(name, tree)?))
            }
            Workspace::Biomes => {
                let biome = Biome::default();
                Some(Asset::Biome(self.biomes.library.add("Biome", biome)?))
            }
            Workspace::Materials => Some(Asset::Material(self.materials.add()?)),
            Workspace::Effects => Some(self.new_effect(0)?),
            Workspace::Scene | Workspace::Models | Workspace::Textures => None,
        })
    }

    /// Adds an effect that starts from the template at `template` of `TEMPLATES`.
    pub fn new_effect(&mut self, template: usize) -> Result<Asset, String> {
        let template = TEMPLATES
            .get(template)
            .ok_or("There is no such template.")?;
        let (id, _) = self.effects.write_new(template.name, (template.make)())?;
        Ok(Asset::Effect(id))
    }

    /// Adds a copy of an asset, with the edits that it has, in the folder of the original.
    pub fn duplicate_asset(&mut self, asset: &Asset) -> Result<Asset, String> {
        let copy = match asset {
            Asset::Tree(name) => {
                let tree = self.current_tree(name)?;
                Asset::Tree(self.tree_editor.library.add(name, tree)?)
            }
            Asset::Biome(name) => {
                let biome = self.current_biome(name)?;
                Asset::Biome(self.biomes.library.add(name, biome)?)
            }
            Asset::Model(id) => Asset::Model(self.models.duplicate(*id)?),
            Asset::Material(id) => Asset::Material(self.materials.duplicate(*id)?),
            Asset::Texture(id) => Asset::Texture(self.textures.duplicate(*id)?),
            Asset::Effect(id) => Asset::Effect(self.effects.duplicate(*id)?),
        };
        self.place_asset(&copy, self.folder_of(asset))?;
        Ok(copy)
    }

    /// Gives an asset another name. Returns it as it is known then.
    pub fn rename_asset(&mut self, asset: &Asset, name: &str) -> Result<Asset, String> {
        let renamed = match asset {
            Asset::Tree(old) => Asset::Tree(self.tree_editor.library.rename(old, name)?),
            Asset::Biome(old) => {
                let name = self.biomes.library.rename(old, name)?;
                // The copy that the map has follows.
                for kept in self.map.ground.biomes.iter_mut().flatten() {
                    if kept.name.eq_ignore_ascii_case(old) {
                        kept.name.clone_from(&name);
                        self.unsaved = true;
                    }
                }
                if self.biomes.library.opened() == Some(&name) {
                    self.biomes.edited.name.clone_from(&name);
                }
                Asset::Biome(name)
            }
            Asset::Model(id) => {
                self.models.rename(*id, name)?;
                asset.clone()
            }
            Asset::Material(id) => {
                self.materials.rename(*id, name)?;
                asset.clone()
            }
            Asset::Texture(id) => {
                self.textures.rename(*id, name)?;
                asset.clone()
            }
            Asset::Effect(id) => {
                self.effects.rename(*id, name)?;
                asset.clone()
            }
        };
        Ok(renamed)
    }

    /// The names of the trees of the library that have the material on their bark.
    pub fn trees_wearing(&self, material: MaterialId) -> Vec<String> {
        let library = &self.tree_editor.library;
        let wears = |name: &&String| {
            library
                .read(name)
                .is_ok_and(|tree| tree.materials().contains(&Some(material)))
        };
        library.names().iter().filter(wears).cloned().collect()
    }

    pub fn delete_asset(&mut self, asset: &Asset) -> Result<(), String> {
        match asset {
            Asset::Tree(name) => self.tree_editor.library.delete(name),
            Asset::Biome(name) => {
                self.biomes.library.delete(name)?;
                self.remove_map_biome(name);
                Ok(())
            }
            Asset::Model(id) => self.models.delete(*id),
            Asset::Material(id) => self.materials.delete(*id),
            Asset::Texture(id) => self.textures.delete(*id),
            Asset::Effect(id) => self.effects.delete(*id),
        }
    }

    /// The names of the entities of the open scene that play the effect.
    pub fn effect_users(&self, effect: EffectId) -> Vec<String> {
        let biomes = (self.map.ground.biomes.iter().flatten())
            .filter(|biome| biome.ambiance == Some(effect))
            .map(|biome| format!("biome {}", biome.name));
        let wanted = Value::Effect(Some(effect));
        let logics = (self.entities.components::<Logic>())
            .filter(move |(_, logic)| logic.params.iter().any(|(_, value)| *value == wanted))
            .map(|(id, _)| id);
        (self.entities.components::<Effect>())
            .filter(|(_, component)| component.effect == Some(effect))
            .map(|(id, _)| id)
            .chain(logics)
            .filter_map(|id| self.entities.name(id).map(str::to_owned))
            .chain(biomes)
            .collect()
    }

    /// The files of an asset, the one of its text first.
    fn asset_files(&self, asset: &Asset) -> Vec<PathBuf> {
        let file = match asset {
            Asset::Tree(name) => self.tree_editor.library.path_of(name).map(PathBuf::from),
            Asset::Biome(name) => self.biomes.library.path_of(name).map(PathBuf::from),
            Asset::Model(id) => return self.models.files_of(*id),
            Asset::Material(id) => self.materials.path(*id),
            Asset::Texture(id) => return self.textures.files_of(*id),
            Asset::Effect(id) => self.effects.file(*id).map(PathBuf::from),
        };
        file.into_iter().collect()
    }

    /// The folder that holds an asset, `None` if it is at the top.
    pub fn folder_of(&self, asset: &Asset) -> Option<FolderId> {
        // The text of the asset is enough: listing all of its files reads them, and the
        // tree of the library asks this for every asset each time it is built.
        let file = match asset {
            Asset::Tree(name) => self.tree_editor.library.path_of(name),
            Asset::Biome(name) => self.biomes.library.path_of(name),
            Asset::Model(id) => self.models.file(*id),
            Asset::Material(id) => self.materials.file(*id),
            Asset::Texture(id) => self.textures.file(*id),
            Asset::Effect(id) => self.effects.file(*id),
        };
        self.folders.at(file?.parent()?)
    }

    /// Moves the files of an asset to `folder`, or to the top.
    pub fn place_asset(&mut self, asset: &Asset, folder: Option<FolderId>) -> Result<(), String> {
        let within = self
            .folders
            .path(folder)
            .ok_or("There is no folder for the assets.")?;
        let moves: Vec<(PathBuf, PathBuf)> = self
            .asset_files(asset)
            .into_iter()
            .filter_map(|from| {
                let to = within.join(from.file_name()?);
                (to != from).then_some((from, to))
            })
            .collect();
        if moves.is_empty() {
            return Ok(());
        }
        // Nothing moves if something could not.
        if let Some((_, to)) = moves.iter().find(|(_, to)| to.exists()) {
            return Err(format!("{} is there already.", to.display()));
        }
        for (from, to) in &moves {
            references::rename(self.folders.root(), from, to)?;
        }
        self.scan_libraries();
        Ok(())
    }

    /// Looks for the files of the libraries again, after some have moved.
    pub fn scan_libraries(&mut self) {
        self.folders.read();
        self.tree_editor.library.scan();
        self.biomes.library.scan();
        self.models.scan();
        self.textures.scan();
        self.materials.scan();
        self.effects.scan();
    }

    /// Takes in what another program changed in the content folder. The tree and the
    /// biome that are open follow their files, unless they have edits of their own.
    pub fn reload_content(&mut self) {
        let tree = self.tree_editor.tree();
        let tree_follows = !self.tree_editor.library.is_unsaved(&tree);
        let biome_follows = !self.biomes.library.is_unsaved(&self.biomes.edited);
        self.scan_libraries();
        // One whose file cannot be read stays as it was.
        let library = &mut self.tree_editor.library;
        if let Some(name) = library.opened().map(str::to_owned).filter(|_| tree_follows) {
            if let Ok(tree) = library.open(&name) {
                self.tree_editor.params = tree;
            }
        }
        let library = &mut self.biomes.library;
        if let Some(name) = library
            .opened()
            .map(str::to_owned)
            .filter(|_| biome_follows)
        {
            if let Ok(biome) = library.open(&name) {
                self.biomes.edited = biome;
                self.biomes.clamp_selection();
            }
        }
    }

    /// Reads the content folder and every file that is drawn again.
    pub fn scan_assets(&mut self) {
        self.folders.read();
        self.tree_editor.library.scan();
        self.biomes.library.scan();
        self.models.scan();
        self.textures.read_again();
        self.materials.read_again();
        self.effects.scan();
    }

    /// A tree of the library, with the edits that it has if it is open.
    pub fn current_tree(&self, name: &str) -> Result<TreeParams, String> {
        let editor = &self.tree_editor;
        if editor.library.opened() == Some(name) {
            return Ok(editor.tree());
        }
        editor.library.read(name)
    }

    /// The same for a biome.
    pub fn current_biome(&self, name: &str) -> Result<Biome, String> {
        if self.biomes.library.opened() == Some(name) {
            return Ok(self.biomes.edited.clone());
        }
        self.biomes.library.read(name)
    }

    /// The asset of the biome of the map at `slot`: the one of its name, or else a new
    /// one that holds it.
    pub fn asset_of_biome(&mut self, slot: u8) -> Result<Asset, String> {
        let kept = self.map.ground.biomes.get(usize::from(slot));
        let biome = (kept.and_then(Option::as_ref)).ok_or("The layer has no biome.")?;
        if let Some(name) = self.biomes.library.find(&biome.name) {
            return Ok(Asset::Biome(name.to_owned()));
        }
        let name = self.biomes.library.add(&biome.name, biome.clone())?;
        Ok(Asset::Biome(name))
    }

    /// The trees and the biomes that have edits which are not in their files.
    pub fn unsaved_assets(&self) -> Vec<Asset> {
        [Workspace::Trees, Workspace::Biomes]
            .into_iter()
            .filter_map(|workspace| self.opened(workspace))
            .filter(|asset| self.is_asset_unsaved(asset))
            .collect()
    }
}

/// A model of the library as `biome` takes it in: under a name that none of its models has,
/// and at about the size that it has. At a density of 0, the forest never grows it.
pub fn model_for(
    biome: &Biome,
    name: &str,
    id: ModelId,
    density: f32,
) -> Result<BiomeTree, String> {
    let name = name_in(biome, &biome.trees, MAX_TREES, "models", name)?;
    Ok(BiomeTree {
        density,
        ..BiomeTree::new(&name, id)
    })
}

/// A model of the library as the undergrowth of `biome` takes it in.
pub fn bush_for(biome: &Biome, name: &str, id: ModelId) -> Result<BiomeTree, String> {
    let bushes = &biome.undergrowth;
    let what = "models in its undergrowth";
    let name = name_in(biome, bushes, MAX_UNDERGROWTH, what, name)?;
    Ok(BiomeTree {
        density: DEFAULT_BUSH_COVER,
        ..BiomeTree::new(&name, id)
    })
}

/// The name under which the list `taken` of `biome`, of at most `most` `what`, can take
/// in one more model called `name`: "Pine", then "Pine 2".
fn name_in(
    biome: &Biome,
    taken: &[BiomeTree],
    most: usize,
    what: &str,
    name: &str,
) -> Result<String, String> {
    if taken.len() >= most {
        return Err(format!(
            "The biome {} already has {most} {what}, which is the most that a biome can have.",
            biome.name
        ));
    }
    let free = (1..)
        .map(|number| match number {
            1 => name.to_owned(),
            _ => format!("{name} {number}"),
        })
        .find(|name| taken.iter().all(|tree| tree.name != *name));
    Ok(free.unwrap_or_default())
}
