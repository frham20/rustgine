//! The Asset Library, a window of its own: the tree of the assets of every kind, in the
//! folders that the user makes, and around it the view and the panels that edit the one
//! that is open.

use super::{
    biome_panel, biome_preview,
    form::{ContextEntry, ContextMenu, Drag, Line, Panel, Picture, Takes, Ui},
    material_panel, material_preview, model_panel, model_preview, orbit, scene_panel,
    texture_panel, texture_preview, tree_export, tree_panel, tree_preview,
    view_panel::{self, Pane, ViewInput},
    Shell, Workspace,
};
use crate::{
    camera::Camera,
    ecs::{component::Model, id::MaterialId},
    editor::{asset_tree::FolderId, assets::Asset, EditorState},
    interface::{Sketch, VK_D, VK_DELETE, VK_F2, VK_HOME, VK_S},
    renderer::{RenderMode, Renderer, SceneView},
    scene::Animation,
};
use std::collections::HashMap;
use windows::{
    core::{w, HSTRING},
    Win32::{Foundation::HWND, UI::WindowsAndMessaging::*},
};

/// What can be added: its kind, its name and what that does.
const NEW: [(Workspace, &str, &str); 5] = [
    (Workspace::Trees, "Tree", "Make a new tree."),
    (Workspace::Biomes, "Biome", "Make a new biome."),
    (
        Workspace::Models,
        "Model...",
        "Import a model from a USD file (.usd, .usda, .usdc or .usdz).",
    ),
    (Workspace::Materials, "Material", "Make a new PBR material."),
    (
        Workspace::Textures,
        "Texture...",
        "Make a texture of a PNG or JPEG picture.",
    ),
];

/// The choices of the menus of the right button: first the places in `NEW`, then these.
const NEW_FOLDER: usize = NEW.len();
const RENAME: usize = NEW_FOLDER + 1;
const DUPLICATE: usize = NEW_FOLDER + 2;
const DELETE: usize = NEW_FOLDER + 3;

/// What a row of the tree is about.
#[derive(Clone, PartialEq, Eq)]
enum Target {
    Asset(Asset),
    Folder(FolderId),
}

pub struct Library {
    /// How many times the window was asked for, for the interface to open it or to bring
    /// it to the front.
    pub requests: u32,
    /// The kind of the asset that the window is laid out for, never the scene.
    pub workspace: Workspace,
    pub pane: Pane,
    /// How the view of a biome draws it.
    render_mode: RenderMode,
    /// How many times the layout of the panels was reset, for the interface to follow.
    pub layout_resets: u32,
    /// Shown in a dialog until it is dismissed.
    pub error: Option<String>,
    /// Only the names that hold this are listed.
    search: String,
    /// The folder that is selected, in place of the open asset.
    folder: Option<FolderId>,
    /// The row whose name is being typed.
    rename: Option<Target>,
    /// The row whose folders are to be opened, for it to show.
    reveal: Option<Target>,
    /// Whether to delete it is being asked.
    deleting: Option<Asset>,
    /// How many others refer to the material or the texture that the dialog asks about.
    users: Option<(Asset, usize)>,
    /// The asset to open once it is known what becomes of the edits of the open one.
    leaving: Option<Asset>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            requests: 0,
            workspace: Workspace::Trees,
            pane: Pane::default(),
            render_mode: RenderMode::default(),
            layout_resets: 0,
            error: None,
            search: String::new(),
            folder: None,
            rename: None,
            reveal: None,
            deleting: None,
            users: None,
            leaving: None,
        }
    }
}

impl Library {
    /// Asks for the window, as it was left.
    pub fn show(&mut self) {
        self.requests += 1;
    }

    /// Asks for the window, with an asset open in it.
    pub fn show_asset(&mut self, state: &mut EditorState, asset: Asset) {
        self.show();
        self.open(state, asset);
    }

    /// Opens an asset, after asking about the edits that this would lose.
    fn open(&mut self, state: &mut EditorState, asset: Asset) {
        self.folder = None;
        self.reveal = Some(Target::Asset(asset.clone()));
        self.workspace = asset.workspace();
        let opened = state.opened(self.workspace);
        if opened.as_ref() == Some(&asset) {
            return;
        }
        if opened.is_some_and(|opened| state.is_asset_unsaved(&opened)) {
            self.leaving = Some(asset);
        } else {
            self.error = state.open_asset(&asset).err();
        }
    }

    fn save(&mut self, state: &mut EditorState) {
        self.error = state.save_asset(self.workspace).err();
    }

    /// Makes a new asset in `folder`, or at the top of the tree, or asks for the file of
    /// a model to import there.
    fn add(&mut self, state: &mut EditorState, workspace: Workspace, folder: Option<FolderId>) {
        if workspace == Workspace::Models && state.models.importing().is_some() {
            self.error = Some("A model is being imported. Import the next one after it.".into());
            return;
        }
        match state.new_asset(workspace) {
            Ok(Some(asset)) => {
                self.search.clear();
                let placed = state.place_asset(&asset, folder);
                self.open(state, asset.clone());
                self.rename = Some(Target::Asset(asset));
                self.error = self.error.take().or(placed.err());
            }
            Ok(None) if workspace == Workspace::Textures => {
                self.workspace = workspace;
                self.folder = None;
                state.texture_into = folder;
                state.textures.import_asked = true;
            }
            Ok(None) => {
                self.workspace = workspace;
                // The model that comes is the selected row, not the folder that takes it.
                self.folder = None;
                state.import_into = folder;
                state.models.import_asked = true;
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// Makes a folder in `parent`, or at the top of the tree. Its name is typed at once.
    fn add_folder(&mut self, state: &mut EditorState, parent: Option<FolderId>) {
        match state.folders.create(parent) {
            Ok(id) => {
                self.search.clear();
                self.folder = Some(id);
                self.rename = Some(Target::Folder(id));
                self.reveal = Some(Target::Folder(id));
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn duplicate(&mut self, state: &mut EditorState, asset: &Asset) {
        match state.duplicate_asset(asset) {
            Ok(copy) => self.open(state, copy),
            Err(error) => self.error = Some(error),
        }
    }

    fn begin_rename(&mut self, state: &EditorState, target: Target) {
        if !matches!(&target, Target::Asset(asset) if is_busy(state, asset)) {
            // The row has to be there for the name to be typed.
            self.search.clear();
            self.reveal = Some(target.clone());
            self.rename = Some(target);
        }
    }

    /// Asks before an asset is deleted. A folder goes at once: what it holds goes up.
    fn delete(&mut self, state: &mut EditorState, target: Target) {
        match target {
            Target::Asset(asset) => self.deleting = Some(asset),
            Target::Folder(id) => {
                let parent = state.folders.parent(id);
                self.error = state.folders.remove(id).err();
                state.scan_libraries();
                self.folder = parent;
                self.rename = None;
            }
        }
    }

    /// The folder that is selected, if it is still there.
    fn selected_folder(&self, state: &EditorState) -> Option<FolderId> {
        self.folder.filter(|&folder| state.folders.contains(folder))
    }

    /// What Rename, Duplicate and Delete act on: the selected folder, or the open asset.
    fn selected(&self, state: &EditorState) -> Option<Target> {
        match self.selected_folder(state) {
            Some(folder) => Some(Target::Folder(folder)),
            None => state
                .opened(self.workspace)
                .filter(|asset| !is_busy(state, asset))
                .map(Target::Asset),
        }
    }
}

/// Whether an import is about to write the file of the asset, under the name that it has.
fn is_busy(state: &EditorState, asset: &Asset) -> bool {
    matches!(asset, Asset::Model(id) if state.models.is_busy(*id))
}

/// The panels, the menus and the dialogs of the window.
pub fn panels(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    assets(ui, state, shell);
    let library = &mut shell.library;
    match library.workspace {
        Workspace::Scene => {}
        Workspace::Trees => {
            if let Some(material) = trees(ui, state) {
                library.open(state, Asset::Material(material));
            }
        }
        Workspace::Biomes => {
            view_panel::toolbar(ui, &mut library.render_mode);
            biome_panel::draw(ui, state, &mut library.error);
        }
        Workspace::Models => {
            let asked = model_panel::draw(ui, &mut state.models, &state.materials);
            model_preview::toolbar(ui, &mut state.models, &mut state.model_view);
            if let Some(material) = asked {
                library.open(state, Asset::Material(material));
            }
        }
        Workspace::Materials => {
            let asked = material_panel::draw(
                ui,
                &mut state.materials,
                &state.textures,
                &mut library.error,
            );
            material_preview::toolbar(ui, &mut state.material_view);
            if let Some(texture) = asked {
                library.open(state, Asset::Texture(texture));
            }
        }
        Workspace::Textures => {
            texture_panel::draw(ui, &mut state.textures);
            texture_preview::toolbar(ui, &mut state.textures, &mut state.texture_view);
        }
    }
    menus(ui, state, shell);
    if shell.status_bar {
        let (left, right) = status(state, shell);
        ui.status(left, right);
    }
    dialogs(ui, state, &mut shell.library);
}

/// The windows of the tree editor. Returns the material that they ask to open.
fn trees(ui: &Ui, state: &mut EditorState) -> Option<MaterialId> {
    let before = state.map.biome.clone();
    let done = tree_panel::parameters(
        ui,
        &mut state.tree_editor,
        &mut state.map.biome,
        &state.materials,
    );
    if done.replaced {
        // Taking the tree for the map is one step that Undo takes back.
        let after = std::mem::replace(&mut state.map.biome, before);
        state.history.replace_biome(&mut state.map, after);
        state.unsaved = true;
    }
    tree_export::draw(ui, &mut state.tree_editor);
    tree_preview::toolbar(ui, &mut state.tree_editor);
    done.open
}

/// The view of the open asset, and the keys, once per frame. `patch` says whether the
/// renderer has the test patch of the biomes.
pub fn views(
    sketch: &Sketch,
    state: &mut EditorState,
    library: &mut Library,
    renderer: &mut Renderer,
    patch: bool,
) {
    shortcuts(sketch, state, library);
    let pane = &mut library.pane;
    pane.size = None;
    match library.workspace {
        Workspace::Scene => {}
        Workspace::Trees => tree_preview::draw(sketch, &mut state.tree_editor, pane),
        Workspace::Biomes => {
            let mode = &mut library.render_mode;
            biome_preview::draw(sketch, &mut state.biomes, pane, mode, patch);
        }
        Workspace::Models => model_preview::draw(sketch, state, renderer.models(), pane),
        Workspace::Materials => material_preview::draw(sketch, state, renderer.models(), pane),
        Workspace::Textures => texture_preview::draw(sketch, state, renderer.models(), pane),
    }
    if pane.rect.is_none() {
        pane.input = ViewInput::default();
    }
}

/// The renderer's description of the test patch, if this frame shows it.
pub fn patch_view<'a>(
    library: &Library,
    camera: &'a Camera,
    animation: Animation,
) -> Option<SceneView<'a>> {
    library.pane.size.map(|size| SceneView {
        size,
        camera,
        animation,
        mode: library.render_mode,
        // The patch has no entities.
        lights: &[],
        models: &[],
        guides: &[],
        road_marks: &[],
    })
}

/// Ctrl+S saves the open asset, F2 renames it, Delete deletes it and Ctrl+D copies it. Not
/// while text is being typed, or a control is held.
fn shortcuts(sketch: &Sketch, state: &mut EditorState, library: &mut Library) {
    if sketch.typing || sketch.busy {
        return;
    }
    let ctrl = sketch.input.ctrl();
    if ctrl && sketch.is_key_pressed(VK_S) {
        library.save(state);
    }
    if sketch.is_key_pressed(VK_HOME) {
        state.biomes.reset_camera();
    }
    let Some(target) = library.selected(state) else {
        return;
    };
    if sketch.is_key_pressed(VK_F2) {
        library.begin_rename(state, target);
    } else if sketch.is_key_pressed(VK_DELETE) {
        library.delete(state, target);
    } else if let Target::Asset(asset) = target {
        if ctrl && sketch.is_key_pressed(VK_D) {
            library.duplicate(state, &asset);
        }
    }
}

/// What the tree was asked for while it drew; done once it has been drawn, because the
/// tree reads the assets.
enum Asked {
    Open(Asset),
    Select(FolderId),
    Rename(Target),
    Renamed(Target, String),
    /// Something was dropped on a folder, or on the top of the tree.
    Move(Drag, Option<FolderId>),
    /// What was chosen in the menu of a row, or in the one that is about none.
    Chosen(Option<Target>, usize),
}

/// The menus of the right button.
struct Menus {
    asset: ContextMenu,
    folder: ContextMenu,
    /// Of the empty room under the tree.
    room: ContextMenu,
}

impl Menus {
    fn new(importing: bool) -> Self {
        let item = |name, shortcut, choice| ContextEntry::Item {
            name,
            shortcut,
            enabled: !(importing
                && NEW
                    .get(choice)
                    .is_some_and(|new: &(Workspace, &str, &str)| new.0 == Workspace::Models)),
            choice,
        };
        let new = || {
            let kinds = NEW.iter().enumerate();
            let entries = kinds
                .map(|(index, &(_, name, _))| item(name, "", index))
                .chain([ContextEntry::Separator, item("Folder", "", NEW_FOLDER)])
                .collect();
            ContextEntry::Submenu {
                name: "New",
                entries,
            }
        };
        let row = |copied: bool| {
            let mut entries = vec![new(), ContextEntry::Separator, item("Rename", "F2", RENAME)];
            if copied {
                entries.push(item("Duplicate", "Ctrl+D", DUPLICATE));
            }
            entries.push(item("Delete", "Del", DELETE));
            entries.into()
        };
        Self {
            asset: row(true),
            folder: row(false),
            room: [new()].into(),
        }
    }
}

/// The tree of the assets and their folders, and the buttons that add to it and that act
/// on the selected row.
fn assets(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    ui.panel(Panel::Assets, || {
        buttons(ui, state, shell);
        let library = &mut shell.library;
        ui.field("##asset_search", "Search", &mut library.search);
        if let Some(file) = state.models.importing() {
            ui.text_dim(format!("Importing {file}..."));
        }
        if let Some(target) = library.reveal.take() {
            reveal(ui, state, &target);
        }
        let asked = Tree::new(ui, state, library).draw(library);
        if let Some(asked) = asked {
            answer(ui, state, library, asked);
        }
        let ignored = [
            state.content_problems.as_slice(),
            state.tree_editor.library.ignored(),
            state.biomes.library.ignored(),
            state.models.ignored(),
            state.materials.ignored(),
            state.textures.ignored(),
        ]
        .concat();
        if !ignored.is_empty() {
            ui.space();
            ui.text_dim("Files with problems");
            for file in ignored {
                ui.text_wrapped(file);
            }
        }
        ui.space();
        if ui.wide_button("Read the files again") {
            state.scan_assets();
        }
        if let Some(root) = state.folders.root() {
            ui.tooltip(root.display().to_string());
        }
    });
}

/// The key of the line of a folder.
fn folder_key(id: FolderId) -> (&'static str, FolderId) {
    ("folder", id)
}

/// Opens the folders that hold a row.
fn reveal(ui: &Ui, state: &EditorState, target: &Target) {
    let mut up = match target {
        Target::Asset(asset) => state.folder_of(asset),
        Target::Folder(id) => state.folders.parent(*id),
    };
    while let Some(folder) = up {
        ui.open_line(folder_key(folder));
        up = state.folders.parent(folder);
    }
}

/// The rows of the tree.
struct Tree<'a> {
    ui: &'a Ui,
    state: &'a EditorState,
    /// What each folder holds, `None` being the top, by name.
    assets: HashMap<Option<FolderId>, Vec<(Asset, String)>>,
    /// Only the names that hold this are listed, if it is not empty.
    search: String,
    selected: Option<Target>,
    menus: Menus,
}

impl<'a> Tree<'a> {
    fn new(ui: &'a Ui, state: &'a EditorState, library: &Library) -> Self {
        let mut assets: HashMap<_, Vec<_>> = HashMap::new();
        for (asset, name) in state.all_assets() {
            let folder = state.folder_of(&asset);
            assets.entry(folder).or_default().push((asset, name));
        }
        let selected = match library.selected_folder(state) {
            Some(folder) => Some(Target::Folder(folder)),
            None => state.opened(library.workspace).map(Target::Asset),
        };
        Self {
            ui,
            state,
            assets,
            search: library.search.trim().to_lowercase(),
            selected,
            menus: Menus::new(state.models.importing().is_some()),
        }
    }

    /// Returns what the user asked for.
    fn draw(&self, library: &mut Library) -> Option<Asked> {
        let mut asked = None;
        let mut typing = false;
        self.rows(library, None, 0, &mut asked, &mut typing);
        if !typing {
            // Its row is gone.
            library.rename = None;
        }
        let room = Some(self.menus.room.clone());
        let actions = self.ui.drop_room("top of the library", Takes::Assets, room);
        if let Some(drag) = actions.dropped {
            asked = Some(Asked::Move(drag, None));
        }
        if let Some(choice) = actions.chosen {
            asked = Some(Asked::Chosen(None, choice));
        }
        asked
    }

    fn found(&self, name: &str) -> bool {
        name.to_lowercase().contains(&self.search)
    }

    /// Whether a folder is listed: its name is found, or that of something that it holds.
    fn listed(&self, id: FolderId) -> bool {
        let found = |assets: &Vec<(Asset, String)>| assets.iter().any(|(_, name)| self.found(name));
        self.search.is_empty()
            || self
                .state
                .folders
                .name(id)
                .is_some_and(|name| self.found(name))
            || self.assets.get(&Some(id)).is_some_and(found)
            || (self.state.folders.children(Some(id)).iter()).any(|child| self.listed(child.id))
    }

    /// What a folder holds: its folders first, then its assets.
    fn rows(
        &self,
        library: &mut Library,
        parent: Option<FolderId>,
        depth: u16,
        asked: &mut Option<Asked>,
        typing: &mut bool,
    ) {
        for folder in self.state.folders.children(parent) {
            if !self.listed(folder.id) {
                continue;
            }
            let id = folder.id;
            let count = self.state.folders.children(Some(id)).len()
                + self.assets.get(&Some(id)).map_or(0, Vec::len);
            // What is found shows, whatever was closed.
            let open =
                count > 0 && (!self.search.is_empty() || self.ui.is_line_open(folder_key(id)));
            let name = folder.name.clone();
            self.row(
                library,
                Target::Folder(id),
                Line {
                    depth,
                    picture: Some(if open {
                        Picture::FolderOpen
                    } else {
                        Picture::Folder
                    }),
                    help: format!("{name}\nDrag assets and folders onto it to put them in it."),
                    name,
                    detail: count.to_string(),
                    open: (count > 0).then_some(open),
                    drag: Some(Drag::Folder(id)),
                    menu: Some(self.menus.folder.clone()),
                    ..Default::default()
                },
                asked,
                typing,
            );
            if open {
                self.rows(library, Some(id), depth + 1, asked, typing);
            }
        }
        for (asset, name) in self.assets.get(&parent).into_iter().flatten() {
            if !self.found(name) {
                continue;
            }
            let (picture, help) = match asset {
                Asset::Tree(_) => (
                    Picture::Tree,
                    "Tree. Drag it into the scene to plant it there.",
                ),
                Asset::Biome(_) => (
                    Picture::Biome,
                    "Biome. Drag it into the scene to make it the biome of the map.",
                ),
                Asset::Model(_) => (
                    Picture::Model,
                    "Model. Drag it into the scene to put it there.",
                ),
                Asset::Material(_) => (
                    Picture::Material,
                    "Material. The models and trees that refer to it wear it.",
                ),
                Asset::Texture(_) => (
                    Picture::Texture,
                    "Texture. The materials that refer to it wear it.",
                ),
            };
            let unsaved = self.state.is_asset_unsaved(asset);
            let line = Line {
                depth,
                picture: Some(picture),
                help: if unsaved {
                    format!("{name}\nIt has changes that are not saved.\n{help}")
                } else {
                    format!("{name}\n{help}")
                },
                name: name.clone(),
                detail: if unsaved { "●" } else { "" }.to_owned(),
                drag: Some(Drag::Asset(asset.clone())),
                menu: Some(self.menus.asset.clone()),
                ..Default::default()
            };
            self.row(library, Target::Asset(asset.clone()), line, asked, typing);
        }
    }

    /// One row, and what the user did to it.
    fn row(
        &self,
        library: &mut Library,
        target: Target,
        mut line: Line,
        asked: &mut Option<Asked>,
        typing: &mut bool,
    ) {
        line.selected = self.selected.as_ref() == Some(&target);
        line.renaming = library.rename.as_ref() == Some(&target);
        line.takes = Takes::Assets;
        *typing |= line.renaming;
        let actions = match &target {
            Target::Asset(asset) => self.ui.line(asset, line),
            Target::Folder(id) => self.ui.line(folder_key(*id), line),
        };
        if let Some(name) = actions.renamed {
            library.rename = None;
            *asked = Some(Asked::Renamed(target, name));
        } else if actions.cancelled {
            library.rename = None;
        } else if let Some(choice) = actions.chosen {
            *asked = Some(Asked::Chosen(Some(target), choice));
        } else if let Some(drag) = actions.dropped {
            // On a folder, into it; on an asset, beside it.
            let into = match &target {
                Target::Folder(id) => Some(*id),
                Target::Asset(asset) => self.state.folder_of(asset),
            };
            if into.is_none_or(|into| drag != Drag::Folder(into)) {
                *asked = Some(Asked::Move(drag, into));
            }
        } else if actions.double_clicked {
            *asked = Some(Asked::Rename(target));
        } else if actions.clicked {
            *asked = Some(match target {
                Target::Asset(asset) => Asked::Open(asset),
                Target::Folder(id) => Asked::Select(id),
            });
        }
    }
}

/// Does what the tree asked for.
fn answer(ui: &Ui, state: &mut EditorState, library: &mut Library, asked: Asked) {
    match asked {
        Asked::Open(asset) => library.open(state, asset),
        Asked::Select(folder) => library.folder = Some(folder),
        Asked::Rename(target) => library.begin_rename(state, target),
        Asked::Renamed(Target::Asset(asset), name) => {
            library.error = state.rename_asset(&asset, &name).err();
        }
        Asked::Renamed(Target::Folder(id), name) => {
            library.error = state.folders.rename(id, &name).err();
            state.scan_libraries();
        }
        Asked::Move(Drag::Asset(asset), folder) => {
            library.error = state.place_asset(&asset, folder).err();
        }
        Asked::Move(Drag::Folder(id), parent) => {
            library.error = state.folders.move_folder(id, parent).err();
            state.scan_libraries();
        }
        Asked::Move(Drag::Entity(_), _) => {}
        Asked::Chosen(target, choice) => choose(ui, state, library, target, choice),
    }
}

/// Does what was chosen in the menu of the right button on `target`.
fn choose(
    ui: &Ui,
    state: &mut EditorState,
    library: &mut Library,
    target: Option<Target>,
    choice: usize,
) {
    match (choice, target) {
        (RENAME, Some(target)) => library.begin_rename(state, target),
        (DUPLICATE, Some(Target::Asset(asset))) if !is_busy(state, &asset) => {
            library.duplicate(state, &asset);
        }
        (DELETE, Some(Target::Folder(id))) => library.delete(state, Target::Folder(id)),
        (DELETE, Some(Target::Asset(asset))) if !is_busy(state, &asset) => {
            library.delete(state, Target::Asset(asset));
        }
        (RENAME | DUPLICATE | DELETE, _) => {}
        (_, target) => {
            // In a folder, or beside an asset.
            let folder = match target {
                Some(Target::Folder(id)) => Some(id),
                Some(Target::Asset(asset)) => state.folder_of(&asset),
                None => None,
            };
            // What is added under a closed row would not show.
            if let Some(folder) = folder {
                ui.open_line(folder_key(folder));
            }
            if choice == NEW_FOLDER {
                library.add_folder(state, folder);
            } else if let Some(&(workspace, ..)) = NEW.get(choice) {
                library.add(state, workspace, folder);
            }
        }
    }
}

/// Add and New folder, above the tree, and what acts on the selected row.
fn buttons(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    let added = ui.menu_button("Add", &NEW.map(|(_, name, help)| (name, help)));
    ui.tooltip("Add an asset at the top of the tree. The right button on a folder adds in it.");
    if let Some(&(workspace, ..)) = added.and_then(|index| NEW.get(index)) {
        shell.library.add(state, workspace, None);
    }
    ui.same_line();
    let folder = ui.picture_button("New folder", Picture::NewFolder, false);
    ui.tooltip("New folder. Drag assets onto it to group them.");
    if folder {
        shell.library.add_folder(state, None);
    }
    let selected = shell.library.selected(state);
    let is_asset = matches!(selected, Some(Target::Asset(_)));
    let (mut renamed, mut copied, mut deleted) = (false, false, false);
    {
        let _none = ui.disabled(selected.is_none());
        renamed |= ui.button("Rename");
        ui.tooltip("Give what is selected another name. F2, or a double click on its name");
        ui.same_line();
        {
            let _folder = ui.disabled(!is_asset);
            copied |= ui.button("Duplicate");
            ui.tooltip("Copy the open asset. Ctrl+D");
        }
        ui.same_line();
        deleted |= ui.button("Delete...");
        ui.tooltip(
            "Delete the file of the open asset, after asking. A folder goes at once, and what \
             it holds goes up. Del",
        );
    }
    match selected {
        Some(target) if renamed => shell.library.begin_rename(state, target),
        Some(target) if deleted => shell.library.delete(state, target),
        Some(Target::Asset(asset)) if copied => shell.library.duplicate(state, &asset),
        _ => {}
    }
    let model = match state.opened(shell.library.workspace) {
        Some(Asset::Model(id)) => Some(id),
        _ => None,
    };
    // Always there: the tree under it does not move between the two clicks that rename a model.
    let _none = ui.disabled(model.is_none());
    let added = ui.wide_button("Add to the scene");
    ui.tooltip("Puts an entity with the open model where the middle of the view meets the ground");
    if let Some(id) = model.filter(|_| added) {
        scene_panel::add_model(state, shell, id, None);
    }
}

/// The menu bar. The interface adds what shows and hides the panels to the View menu.
fn menus(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    ui.menu("File", || {
        let unsaved = state
            .opened(shell.library.workspace)
            .is_some_and(|asset| state.is_asset_unsaved(&asset));
        if ui.menu_item("Save", "Ctrl+S", unsaved) {
            shell.library.save(state);
        }
    });
    ui.menu("View", || {
        ui.menu_toggle("Status bar", &mut shell.status_bar);
        ui.menu_separator();
        let biomes = shell.library.workspace == Workspace::Biomes;
        if ui.menu_item("Frame the test patch", "Home", biomes) {
            state.biomes.reset_camera();
        }
        if ui.menu_item("Reset layout", "", true) {
            shell.library.layout_resets += 1;
        }
    });
}

/// The facts of the open asset on the left, and the controls on the right.
fn status(state: &EditorState, shell: &Shell) -> (String, String) {
    let fps = shell.fps;
    let workspace = shell.library.workspace;
    let Some(asset) = state.opened(workspace) else {
        return (String::new(), format!("{fps} FPS"));
    };
    let name = state.asset_name(&asset);
    match workspace {
        Workspace::Biomes => {
            let biome = &state.biomes.edited;
            (
                format!(
                    "Biome {name}   |   {} trees and models   |   Forest density {:.2}   |   Grass {} %",
                    biome.trees.len(),
                    biome.forest_density,
                    biome.grass.density_percent,
                ),
                format!(
                    "{}   Hold the right button to fly   |   {fps} FPS",
                    orbit::CONTROLS
                ),
            )
        }
        Workspace::Trees => {
            let mesh = state.tree_editor.mesh();
            (
                format!(
                    "Tree {name}   |   {:.1} m high, {:.1} m wide   |   {} triangles   |   Seed {}",
                    mesh.max.y,
                    mesh.crown_diameter(),
                    mesh.triangle_count(),
                    state.tree_editor.params.seed,
                ),
                format!("{}   |   {fps} FPS", orbit::CONTROLS),
            )
        }
        Workspace::Materials => (
            format!("Material {name}"),
            format!("{}   |   {fps} FPS", orbit::CONTROLS),
        ),
        Workspace::Textures => {
            let facts = state.textures.facts().map(texture_panel::summary);
            (
                format!("Texture {name}   |   {}", facts.unwrap_or_default()),
                format!("{fps} FPS"),
            )
        }
        Workspace::Models | Workspace::Scene => (
            format!("Model {name}"),
            format!("{}   |   {fps} FPS", orbit::CONTROLS),
        ),
    }
}

/// The dialogs, one at a time.
fn dialogs(ui: &Ui, state: &mut EditorState, library: &mut Library) {
    if let Some(message) = &library.error {
        let closed = ui.dialog("Asset Library", || {
            ui.text_wrapped(message);
            ui.button("OK") || ui.dismissed()
        });
        if closed {
            library.error = None;
        }
    } else if let Some(next) = library.leaving.take() {
        library.leaving = leaving_dialog(ui, state, library, next);
    } else if let Some(asset) = library.deleting.take() {
        library.deleting = delete_dialog(ui, state, library, asset);
    }
}

/// Asks what becomes of the edits of the open asset before `next` takes its place. Returns
/// `next` until this is answered.
fn leaving_dialog(
    ui: &Ui,
    state: &mut EditorState,
    library: &mut Library,
    next: Asset,
) -> Option<Asset> {
    let opened = state.opened(next.workspace())?;
    let name = state.asset_name(&opened);
    let (save, discard, cancel) = ui.dialog("Unsaved changes", || {
        ui.text_wrapped(format!(
            "The {} {name} has changes that are not saved.",
            opened.kind()
        ));
        let save = ui.button("Save");
        ui.same_line();
        let discard = ui.button("Don't save");
        ui.same_line();
        (save, discard, ui.button("Cancel") || ui.dismissed())
    });
    if save || discard {
        let saved = if save {
            state.save_asset(next.workspace())
        } else {
            Ok(())
        };
        library.error = saved.and_then(|()| state.open_asset(&next)).err();
    }
    (!save && !discard && !cancel).then_some(next)
}

/// Asks before an asset is deleted, as its file is not kept. Returns it until this is
/// answered.
fn delete_dialog(
    ui: &Ui,
    state: &mut EditorState,
    library: &mut Library,
    asset: Asset,
) -> Option<Asset> {
    // Every model or material file is read for this, so only once.
    if (library.users.as_ref()).is_none_or(|(counted, _)| *counted != asset) {
        let users = match &asset {
            Asset::Material(id) => state.models.users(*id).len() + state.trees_wearing(*id).len(),
            Asset::Texture(id) => state.materials.users(*id).len(),
            _ => 0,
        };
        library.users = Some((asset.clone(), users));
    }
    let users = library.users.as_ref().map_or(0, |(_, users)| *users);
    let (delete, cancel) = ui.dialog("Delete the asset", || {
        let name = state.asset_name(&asset);
        ui.text_wrapped(format!(
            "Delete the {} {name} from the library?",
            asset.kind()
        ));
        match &asset {
            Asset::Tree(_) => {
                ui.text_dim("The biomes and the maps that have it no longer grow it.")
            }
            Asset::Biome(_) => ui.text_dim("The maps that have it keep their copy."),
            Asset::Model(id) => {
                let users = state
                    .entities
                    .components::<Model>()
                    .filter(|(_, model)| model.model == Some(*id))
                    .count();
                if users > 0 {
                    ui.text_wrapped(format!(
                        "The open scene shows it {users} times, and would no longer."
                    ));
                }
                if state.map.biome.models().any(|model| model == *id) {
                    ui.text_wrapped("The biome of the map grows it, and would no longer.");
                }
                ui.text_dim("The USD file that it came from is not deleted.");
            }
            Asset::Material(_) => {
                if users > 0 {
                    let refer = match users {
                        1 => "model or tree refers",
                        _ => "models and trees refer",
                    };
                    ui.text_wrapped(format!(
                        "{users} {refer} to it: a model would be drawn plain grey there, \
                         and a tree would grow its own bark."
                    ));
                }
                ui.text_dim("The textures that it wears stay in the library.");
            }
            Asset::Texture(_) => {
                if users > 0 {
                    let wear = match users {
                        1 => "material wears",
                        _ => "materials wear",
                    };
                    ui.text_wrapped(format!("{users} {wear} it, and would be drawn without it."));
                }
                ui.text_dim("The picture file that it came from is not deleted.");
            }
        }
        let delete = ui.button("Delete");
        ui.same_line();
        (delete, ui.button("Cancel") || ui.dismissed())
    });
    if delete {
        library.error = state.delete_asset(&asset).err();
    }
    if delete || cancel {
        library.users = None;
    }
    (!delete && !cancel).then_some(asset)
}

/// Whether the editor may close as far as the assets go. Asks about each one that has edits
/// which are not saved, and saves it on request. Call it between frames.
pub fn may_discard(hwnd: HWND, state: &mut EditorState) -> bool {
    for asset in state.unsaved_assets() {
        let text = HSTRING::from(format!(
            "The {} {} has unsaved changes. Save them first?",
            asset.kind(),
            state.asset_name(&asset)
        ));
        let flags = MB_YESNOCANCEL | MB_ICONWARNING;
        match unsafe { MessageBoxW(hwnd, &text, w!("Rustgine"), flags) } {
            IDYES => {
                if let Err(error) = state.save_asset(asset.workspace()) {
                    state.files.report(error);
                    return false;
                }
            }
            IDNO => {}
            _ => return false,
        }
    }
    true
}
