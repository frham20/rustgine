//! The assets of the library, whatever their kind: the trees, the biomes and the
//! materials, which the user makes here, and the models and the textures, which are
//! imported, the textures also with the materials of a model.

use super::{
    asset_folder::AssetFolder,
    asset_tree::{move_path, FolderId},
    ui::{Workspace, WORKSPACES},
    EditorState,
};
use crate::{
    biomes::biome::{Biome, BiomeTree, Source, TreeKind, MAX_TREES},
    ecs::id::{MaterialId, ModelId, TextureId, TreeId},
    terrain::ground::MAX_BIOMES,
    trees::{
        file::Tree,
        params::{MAX_HEIGHT_M, MIN_HEIGHT_M},
    },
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
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Tree(_) => "tree",
            Self::Biome(_) => "biome",
            Self::Model(_) => "model",
            Self::Material(_) => "material",
            Self::Texture(_) => "texture",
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
        }
    }

    /// Whether the asset is open and has edits that its file does not have. Those of a
    /// model, of a material and of a texture are saved as they are made.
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
            Asset::Model(_) | Asset::Material(_) | Asset::Texture(_) => false,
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
                self.follow_trees();
            }
            Asset::Model(id) => self.models.select(*id),
            Asset::Material(id) => self.materials.select(*id),
            Asset::Texture(id) => self.textures.select(*id),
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
                self.biomes.edited = self.referred(self.biomes.edited.clone());
                self.biomes.library.save(&self.biomes.edited)?;
                self.update_map_biome(&self.biomes.edited.clone());
                Ok(())
            }
            Workspace::Scene | Workspace::Models | Workspace::Materials | Workspace::Textures => {
                Ok(())
            }
        }
    }

    /// Writes a tree of the library, open or not. The one that is open shows what was
    /// written.
    pub fn write_tree(&mut self, name: &str, tree: Tree) -> Result<(), String> {
        self.tree_editor.library.replace(name, &tree)?;
        if self.tree_editor.library.opened() == Some(name) {
            self.tree_editor.show(tree);
        }
        Ok(())
    }

    /// The same for a biome.
    pub fn write_biome(&mut self, name: &str, biome: Biome) -> Result<(), String> {
        let biome = self.referred(biome);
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
                let tree = Tree::default();
                let name = tree.params.preset_name().unwrap_or("Tree");
                Some(Asset::Tree(self.tree_editor.library.add(name, tree)?))
            }
            Workspace::Biomes => {
                let biome = Biome::default();
                Some(Asset::Biome(self.biomes.library.add("Biome", biome)?))
            }
            Workspace::Materials => Some(Asset::Material(self.materials.add()?)),
            Workspace::Scene | Workspace::Models | Workspace::Textures => None,
        })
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
                let biome = self.referred(biome);
                Asset::Biome(self.biomes.library.add(name, biome)?)
            }
            Asset::Model(id) => Asset::Model(self.models.duplicate(*id)?),
            Asset::Material(id) => Asset::Material(self.materials.duplicate(*id)?),
            Asset::Texture(id) => Asset::Texture(self.textures.duplicate(*id)?),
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
        };
        Ok(renamed)
    }

    /// The names of the trees of the library that have the material on their bark.
    pub fn trees_wearing(&self, material: MaterialId) -> Vec<String> {
        let library = &self.tree_editor.library;
        let wears = |name: &&String| {
            library
                .saved(name)
                .is_some_and(|(_, tree)| tree.params.materials().contains(&Some(material)))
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
        }
    }

    /// The files of an asset, the one of its text first.
    fn asset_files(&self, asset: &Asset) -> Vec<PathBuf> {
        let file = match asset {
            Asset::Tree(name) => self.tree_editor.library.path_of(name).map(PathBuf::from),
            Asset::Biome(name) => self.biomes.library.path_of(name).map(PathBuf::from),
            Asset::Model(id) => return self.models.files_of(*id),
            Asset::Material(id) => self.materials.path(*id),
            Asset::Texture(id) => return self.textures.files_of(*id),
        };
        file.into_iter().collect()
    }

    /// The folder that holds an asset, `None` if it is at the top.
    pub fn folder_of(&self, asset: &Asset) -> Option<FolderId> {
        let file = match asset {
            Asset::Texture(id) => self.textures.path(*id),
            _ => self.asset_files(asset).into_iter().next(),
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
            move_path(from, to)?;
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
                self.tree_editor.params = tree.params;
                self.tree_editor.lod = tree.lod;
            }
        }
        let library = &mut self.biomes.library;
        if let Some(name) = library
            .opened()
            .map(str::to_owned)
            .filter(|_| biome_follows)
        {
            if let Ok(biome) = library.open(&name) {
                self.biomes.selected = self
                    .biomes
                    .selected
                    .min(biome.trees.len().saturating_sub(1));
                self.biomes.edited = biome;
            }
        }
        self.follow_trees();
    }

    /// Reads the content folder and every file that is drawn again.
    pub fn scan_assets(&mut self) {
        self.folders.read();
        self.tree_editor.library.scan();
        self.biomes.library.scan();
        self.models.scan();
        self.textures.read_again();
        self.materials.read_again();
    }

    /// A tree of the library, with the edits that it has if it is open.
    pub fn current_tree(&self, name: &str) -> Result<Tree, String> {
        let editor = &self.tree_editor;
        if editor.library.opened() == Some(name) {
            return Ok(editor.tree());
        }
        editor.library.read(name)
    }

    /// The same for a biome, with its trees as the library has them.
    pub fn current_biome(&self, name: &str) -> Result<Biome, String> {
        let mut biome = if self.biomes.library.opened() == Some(name) {
            self.biomes.edited.clone()
        } else {
            self.biomes.library.read(name)?
        };
        resolve(&self.tree_editor.library, &mut biome);
        Ok(biome)
    }

    /// The identity of a tree of the library and the tree as it is saved, which is what
    /// a biome grows.
    pub fn saved_tree(&self, name: &str) -> Result<(TreeId, Tree), String> {
        let saved = self.tree_editor.library.saved(name);
        saved
            .and_then(|(id, tree)| Some((TreeId::from_bits(id)?, *tree)))
            .ok_or_else(|| format!("The file of the tree {name} cannot be read or written."))
    }

    /// Gives the trees of the biomes in memory what their trees are in the library, and
    /// says which trees of the map have just gone from it.
    pub fn follow_trees(&mut self) {
        let library = &self.tree_editor.library;
        let gone: Vec<String> = (self.map.ground.biomes.iter_mut().flatten())
            .flat_map(|biome| resolve(library, biome))
            .collect();
        resolve(library, &mut self.biomes.edited);
        self.biomes.library.amend(|biome| {
            resolve(library, biome);
        });
        if !gone.is_empty() {
            self.files.report(format!(
                "The library no longer has these trees of the map, so the forest grows \
                 nothing of them: {}.",
                gone.join(", ")
            ));
        }
    }

    /// `biome` with each tree that it holds itself made a tree of the library, so that
    /// its file only names it. One that the library has no tree of the shape of is added
    /// to it, and one that cannot be added stays in the biome.
    pub fn referred(&mut self, mut biome: Biome) -> Biome {
        resolve(&self.tree_editor.library, &mut biome);
        let mut added = Vec::new();
        let mut failed = None;
        for entry in &mut biome.trees {
            let TreeKind::Conifer {
                source,
                params,
                lod,
                ..
            } = &mut entry.kind
            else {
                continue;
            };
            if *source != Source::Own {
                continue;
            }
            // One that an earlier entry has just added serves the next one.
            let same = |tree: &Tree| tree.params == params.clamped();
            if self.tree_editor.library.identity_of_one(same).is_none() {
                let tree = Tree {
                    params: params.clamped(),
                    lod: *lod,
                };
                match self.tree_editor.library.add(&entry.name, tree) {
                    Ok(name) => added.push(name),
                    Err(error) => failed = Some(error),
                }
            }
            let found = self.tree_editor.library.identity_of_one(same);
            if let Some(id) = found.and_then(TreeId::from_bits) {
                *source = Source::Library(id);
            }
        }
        if let Some(error) = failed {
            self.files.report(error);
        } else if !added.is_empty() {
            self.files.report(format!(
                "The library had no tree of the shape of some trees of the biome {}. They \
                 were added to it: {}.",
                biome.name,
                added.join(", ")
            ));
        }
        biome
    }

    /// The asset of the biome of the map at `slot`: the one of its name, or else a new
    /// one that holds it.
    pub fn asset_of_biome(&mut self, slot: u8) -> Result<Asset, String> {
        let kept = self.map.ground.biomes.get(usize::from(slot));
        let biome = (kept.and_then(Option::as_ref))
            .ok_or("The layer has no biome.")?
            .clone();
        if let Some(name) = self.biomes.library.find(&biome.name) {
            return Ok(Asset::Biome(name.to_owned()));
        }
        let biome = self.referred(biome);
        let name = self.biomes.library.add(&biome.name, biome.clone())?;
        self.map.ground.biomes[usize::from(slot)] = Some(biome);
        Ok(Asset::Biome(name))
    }

    /// Makes each tree that a biome of the map holds itself a tree of the library: see
    /// `referred`.
    pub fn refer_biomes(&mut self) {
        for slot in 0..MAX_BIOMES {
            if let Some(biome) = self.map.ground.biomes[slot].take() {
                self.map.ground.biomes[slot] = Some(self.referred(biome));
            }
        }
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

/// Gives each conifer of `biome` what its tree is in `library`: see `Biome::resolve`.
fn resolve(library: &AssetFolder<Tree>, biome: &mut Biome) -> Vec<String> {
    biome.resolve(
        |id| library.identified(id.bits()).copied(),
        |params| {
            let same = |tree: &Tree| tree.params == params.clamped();
            library.identity_of_one(same).and_then(TreeId::from_bits)
        },
    )
}

/// A tree of the library as `biome` takes it in: under a name that none of its trees has,
/// and at about the height that it has in the library. At a density of 0, the forest never
/// grows it.
pub fn tree_for(
    biome: &Biome,
    name: &str,
    (id, tree): (TreeId, Tree),
    density: f32,
) -> Result<BiomeTree, String> {
    let height = tree.params.clamped().height_m;
    Ok(BiomeTree {
        name: name_in(biome, name)?,
        kind: TreeKind::Conifer {
            source: Source::Library(id),
            params: tree.params,
            lod: tree.lod,
            height_min_m: (height * 0.7).clamp(MIN_HEIGHT_M, MAX_HEIGHT_M),
            height_max_m: (height * 1.3).clamp(MIN_HEIGHT_M, MAX_HEIGHT_M),
        },
        density,
    })
}

/// The same for a model of the library, at about the size that it has.
pub fn model_for(
    biome: &Biome,
    name: &str,
    id: ModelId,
    density: f32,
) -> Result<BiomeTree, String> {
    Ok(BiomeTree {
        density,
        ..BiomeTree::model(&name_in(biome, name)?, id)
    })
}

/// The name under which `biome` can take in one more tree or model called `name`:
/// "Pine", then "Pine 2".
fn name_in(biome: &Biome, name: &str) -> Result<String, String> {
    if biome.trees.len() >= MAX_TREES {
        return Err(format!(
            "The biome {} already has {MAX_TREES} trees and models, which is the most that a \
             biome can have.",
            biome.name
        ));
    }
    let free = (1..)
        .map(|number| match number {
            1 => name.to_owned(),
            _ => format!("{name} {number}"),
        })
        .find(|name| biome.trees.iter().all(|tree| tree.name != *name));
    Ok(free.unwrap_or_default())
}
