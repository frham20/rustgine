//! The Asset Library, a window of its own: the tree of the assets, in the folders that
//! the user makes, and around it the view and the panels that edit the one that is open.
//! The Tree Editor is a second window of the same make, for the trees alone (`Side`).

use super::{
    biome_panel, biome_preview, effect_panel, effect_preview,
    form::{is_listed, ContextEntry, ContextMenu, Drag, Line, Panel, Picture, Takes, Ui},
    material_panel, material_preview, model_panel, model_preview, orbit, texture_panel,
    texture_preview, tree_panel, tree_preview,
    view_panel::{self, Pane, ViewInput},
    visits::{Visits, Way},
    Shell, Side, Workspace,
};
use crate::{
    camera::Camera,
    ecs::{component::Model, id::MaterialId},
    editor::{
        asset_tree::{Folder, FolderId},
        assets::Asset,
        EditorState,
    },
    interface::{Sketch, VK_D, VK_DELETE, VK_F2, VK_HOME, VK_S},
    models::settings,
    renderer::{RenderMode, Renderer, SceneView},
    scene::Animation,
    textures,
    vfx::templates::TEMPLATES,
};
use std::collections::{HashMap, HashSet};
use windows::{
    core::{w, HSTRING},
    Win32::{Foundation::HWND, UI::WindowsAndMessaging::*},
};

/// What can be added besides an effect: its kind, its name and what that does.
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

/// The choices of the menus: first the places in `NEW`, then the templates that an effect
/// starts from, then these.
const NEW_FOLDER: usize = NEW.len() + TEMPLATES.len();
const RENAME: usize = NEW_FOLDER + 1;
const DUPLICATE: usize = NEW_FOLDER + 2;
const DELETE: usize = NEW_FOLDER + 3;

/// What a row of the tree is about.
#[derive(Clone, PartialEq, Eq)]
enum Target {
    Asset(Asset),
    Folder(FolderId),
}

/// What one of the two windows lists and has open.
pub struct Library {
    side: Side,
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
    filter: String,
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
    /// The assets that were shown, for Back and Forward.
    visits: Visits,
    /// The kind to lay the window out for again if Back or Forward is called off.
    returns_to: Option<Workspace>,
}

impl Library {
    pub fn new(side: Side) -> Self {
        Self {
            side,
            requests: 0,
            workspace: match side {
                Side::Library => Workspace::Biomes,
                Side::Trees => Workspace::Trees,
            },
            pane: Pane::default(),
            render_mode: RenderMode::default(),
            layout_resets: 0,
            error: None,
            filter: String::new(),
            folder: None,
            rename: None,
            reveal: None,
            deleting: None,
            users: None,
            leaving: None,
            visits: Visits::default(),
            returns_to: None,
        }
    }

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
        self.visits.stay();
        self.returns_to = None;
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

    /// Takes note of the asset that shows, however it came to. Not while a question holds
    /// back the one that was asked for: what shows then was not chosen.
    fn remember(&mut self, state: &EditorState) {
        if self.leaving.is_none() {
            if let Some(shown) = state.opened(self.workspace) {
                self.visits.show(shown);
            }
        }
    }

    /// Where Back or Forward would go.
    fn destination(&self, state: &EditorState, way: Way) -> Option<(usize, &Asset)> {
        let shown = state.opened(self.workspace);
        self.visits
            .next(way, shown.as_ref(), |asset| state.has_asset(asset))
    }

    /// Goes back or forward through the assets that were shown. Not while a dialog asks
    /// something.
    fn travel(&mut self, state: &mut EditorState, way: Way) {
        if self.error.is_some() || self.leaving.is_some() || self.deleting.is_some() {
            return;
        }
        if let Some((place, asset)) = self.destination(state, way) {
            let asset = asset.clone();
            let from = self.workspace;
            self.open(state, asset);
            self.visits.head_to(place);
            self.returns_to = Some(from);
        }
    }

    fn save(&mut self, state: &mut EditorState) {
        self.error = state.save_asset(self.workspace).err();
    }

    /// Makes a new asset in `folder`, or at the top of the tree, or asks for the file of
    /// a model to import there.
    fn add(&mut self, state: &mut EditorState, workspace: Workspace, folder: Option<FolderId>) {
        if workspace == Workspace::Models && state.models.working().is_some() {
            self.error = Some("A model is being imported. Import the next one after it.".into());
            return;
        }
        match state.new_asset(workspace) {
            Ok(Some(asset)) => self.show_added(state, Ok(asset), folder),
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

    /// Makes what the choice of a menu asks for: see `NEW_FOLDER`.
    fn add_choice(&mut self, state: &mut EditorState, choice: usize, folder: Option<FolderId>) {
        if let Some(&(workspace, ..)) = NEW.get(choice) {
            self.add(state, workspace, folder);
        } else if choice < NEW_FOLDER {
            let made = state.new_effect(choice - NEW.len());
            self.show_added(state, made, folder);
        }
    }

    /// Opens an asset that was just made, in `folder`, for its name to be typed.
    fn show_added(
        &mut self,
        state: &mut EditorState,
        made: Result<Asset, String>,
        folder: Option<FolderId>,
    ) {
        match made {
            Ok(asset) => {
                self.filter.clear();
                let placed = state.place_asset(&asset, folder);
                self.open(state, asset.clone());
                self.rename = Some(Target::Asset(asset));
                self.error = self.error.take().or(placed.err());
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// Makes a folder in `parent`, or at the top of the tree. Its name is typed at once.
    fn add_folder(&mut self, state: &mut EditorState, parent: Option<FolderId>) {
        match state.folders.create(parent) {
            Ok(id) => {
                self.filter.clear();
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
            self.filter.clear();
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

    /// What F2, Del and Ctrl+D act on: the selected folder, or the open asset.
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

/// The panels, the menus and the dialogs of one of the two windows.
pub fn panels(ui: &Ui, state: &mut EditorState, shell: &mut Shell, side: Side) {
    toolbar(ui, state, shell.side_mut(side));
    assets(ui, state, shell.side_mut(side));
    let library = shell.side_mut(side);
    match library.workspace {
        Workspace::Scene => {}
        Workspace::Trees => {
            // The materials are in the Asset Library.
            if let Some(material) = trees(ui, state) {
                shell.show_asset(state, Asset::Material(material));
            }
        }
        Workspace::Biomes => {
            view_panel::toolbar(ui, &mut library.render_mode);
            biome_panel::draw(ui, state, &mut library.error);
        }
        Workspace::Models => {
            let asked = model_panel::draw(ui, &mut state.models, &state.materials, &state.textures);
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
        Workspace::Effects => {
            effect_panel::draw(
                ui,
                &mut state.effects,
                &state.textures,
                &mut state.effect_view,
            );
            effect_preview::toolbar(ui, &state.effects, &mut state.effect_view);
        }
    }
    menus(ui, state, shell, side);
    if shell.status_bar {
        let (mut left, right) = status(state, shell, side);
        // A model that is imported or changed is said here, whatever is open, and not
        // by its panel, which the line would push down.
        if let Some(doing) = state.models.working().filter(|_| side == Side::Library) {
            if !left.is_empty() {
                left.push_str("   |   ");
            }
            left.push_str(doing);
        }
        ui.status(left, right);
    }
    dialogs(ui, state, shell.side_mut(side));
}

/// The bar under the menu bar: Back and Forward, which the side buttons of the mouse
/// also press.
fn toolbar(ui: &Ui, state: &mut EditorState, library: &mut Library) {
    library.remember(state);
    ui.panel(Panel::Toolbar, || {
        let buttons = [
            (Way::Back, "Back", Picture::Back, ui.mouse_back(), 4),
            (
                Way::Forward,
                "Forward",
                Picture::Forward,
                ui.mouse_forward(),
                5,
            ),
        ];
        for (way, label, picture, clicked, mouse) in buttons {
            let destination = library.destination(state, way);
            let name = destination.map(|(_, asset)| state.asset_name(asset));
            let pressed = {
                let _disabled = ui.disabled(name.is_none());
                ui.picture_button(label, picture, false)
            };
            ui.tooltip(match name {
                Some(name) => format!("{label} to {name} (mouse button {mouse})."),
                None => format!("{label} (mouse button {mouse})."),
            });
            ui.same_line();
            if pressed || clicked {
                library.travel(state, way);
                library.remember(state);
            }
        }
    });
}

/// The windows of the tree editor. Returns the material that they ask to open.
fn trees(ui: &Ui, state: &mut EditorState) -> Option<MaterialId> {
    let asked = tree_panel::parameters(
        ui,
        &mut state.tree_editor,
        &state.materials,
        &state.textures,
    );
    tree_preview::toolbar(ui, &mut state.tree_editor);
    asked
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
        Workspace::Effects => effect_preview::draw(sketch, state, pane, patch),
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
        effects: Default::default(),
        guides: &[],
        road_marks: &[],
        ground_highlight: None,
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
    if library.side == Side::Library && sketch.is_key_pressed(VK_HOME) {
        state.biomes.reset_camera();
        state.effect_view.reset_camera(&state.effects);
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
    fn new(side: Side, importing: bool) -> Self {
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
            let effects = TEMPLATES
                .iter()
                .enumerate()
                .map(|(at, template)| item(template.name, "", NEW.len() + at))
                .collect();
            let entries = kinds
                .filter(|(_, &(kind, ..))| Side::of(kind) == side)
                .map(|(index, &(_, name, _))| item(name, "", index))
                .chain((side == Side::Library).then_some(ContextEntry::Submenu {
                    name: "Effect",
                    entries: effects,
                }))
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

/// The tree of the assets and their folders, under the buttons that add to it and its
/// filter, which stay when it scrolls.
fn assets(ui: &Ui, state: &mut EditorState, library: &mut Library) {
    ui.panel(Panel::Assets, || {
        buttons(ui, state, library);
        ui.filter("##asset_filter", &mut library.filter);
        ui.scroll_below();
        if let Some(target) = library.reveal.take() {
            reveal(ui, state, &target);
        }
        let asked = Tree::new(ui, state, library).draw(library);
        if let Some(asked) = asked {
            answer(ui, state, library, asked);
        }
        let own = match library.side {
            Side::Library => [
                state.biomes.library.ignored(),
                state.models.ignored(),
                state.materials.ignored(),
                state.textures.ignored(),
                state.effects.ignored(),
            ]
            .concat(),
            Side::Trees => state.tree_editor.library.ignored().to_vec(),
        };
        let ignored = [state.content_problems.as_slice(), &own].concat();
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
    /// What each folder holds of what the window lists, `None` being the top, by name.
    assets: HashMap<Option<FolderId>, Vec<(Asset, String)>>,
    /// The folders that hold an asset which the other window lists.
    elsewhere: HashSet<Option<FolderId>>,
    /// Only the names that hold this are listed, if it is not empty.
    filter: String,
    selected: Option<Target>,
    menus: Menus,
}

impl<'a> Tree<'a> {
    fn new(ui: &'a Ui, state: &'a EditorState, library: &Library) -> Self {
        let mut assets: HashMap<_, Vec<_>> = HashMap::new();
        let mut elsewhere = HashSet::new();
        for (asset, name) in state.all_assets() {
            let folder = state.folder_of(&asset);
            if Side::of(asset.workspace()) == library.side {
                assets.entry(folder).or_default().push((asset, name));
            } else {
                elsewhere.insert(folder);
            }
        }
        let selected = match library.selected_folder(state) {
            Some(folder) => Some(Target::Folder(folder)),
            None => state.opened(library.workspace).map(Target::Asset),
        };
        Self {
            ui,
            state,
            assets,
            elsewhere,
            filter: library.filter.trim().to_lowercase(),
            selected,
            menus: Menus::new(library.side, state.models.working().is_some()),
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
        is_listed(name, &self.filter)
    }

    /// Whether a folder, or one under it, is in `holding`.
    fn holds(&self, id: FolderId, holding: &dyn Fn(Option<FolderId>) -> bool) -> bool {
        holding(Some(id))
            || (self.state.folders.children(Some(id)).iter())
                .any(|child| self.holds(child.id, holding))
    }

    /// Whether a folder is of this window: it is not if all that it holds is for the
    /// other one. An empty folder is of both.
    fn belongs(&self, id: FolderId) -> bool {
        self.holds(id, &|folder| self.assets.contains_key(&folder))
            || !self.holds(id, &|folder| self.elsewhere.contains(&folder))
    }

    /// The folders of `parent` that are of this window.
    fn folders(&self, parent: Option<FolderId>) -> impl Iterator<Item = &Folder> {
        let folders = self.state.folders.children(parent).into_iter();
        folders.filter(|folder| self.belongs(folder.id))
    }

    /// Whether a folder is listed: its name is found, or that of something that it holds.
    fn listed(&self, id: FolderId) -> bool {
        let found = |assets: &Vec<(Asset, String)>| assets.iter().any(|(_, name)| self.found(name));
        self.filter.is_empty()
            || self
                .state
                .folders
                .name(id)
                .is_some_and(|name| self.found(name))
            || self.assets.get(&Some(id)).is_some_and(found)
            || self.folders(Some(id)).any(|child| self.listed(child.id))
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
        for folder in self.folders(parent) {
            if !self.listed(folder.id) {
                continue;
            }
            let id = folder.id;
            let count =
                self.folders(Some(id)).count() + self.assets.get(&Some(id)).map_or(0, Vec::len);
            // What is found shows, whatever was closed.
            let open =
                count > 0 && (!self.filter.is_empty() || self.ui.is_line_open(folder_key(id)));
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
                    "Tree. Export it as .usdz from the Tree panel, then import that model in the \
                     Asset Library.",
                ),
                Asset::Biome(_) => (
                    Picture::Biome,
                    "Biome. Drag it onto the ground to give it to the layer there.",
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
                Asset::Effect(_) => (
                    Picture::Effect,
                    "Particle effect. Drag it into the scene to put it there.",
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
        Asked::Renamed(Target::Asset(asset), name) => match state.rename_asset(&asset, &name) {
            Ok(renamed) => library.visits.rename(&asset, &renamed),
            Err(error) => library.error = Some(error),
        },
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
            } else {
                library.add_choice(state, choice, folder);
            }
        }
    }
}

/// Add and New folder, above the tree. What acts on a row is in its menu.
fn buttons(ui: &Ui, state: &mut EditorState, library: &mut Library) {
    match library.side {
        Side::Library => {
            let kinds: Vec<usize> = (0..NEW.len())
                .filter(|&at| Side::of(NEW[at].0) == library.side)
                .collect();
            let choices: Vec<_> = (kinds.iter().map(|&at| (NEW[at].1, NEW[at].2, "")))
                .chain(TEMPLATES.iter().map(|t| (t.name, t.help, "Effect")))
                .collect();
            let added = ui.menu_button("Add", &choices);
            ui.tooltip(
                "Add an asset at the top of the tree. The right button on a folder adds in it.",
            );
            if let Some(added) = added {
                // The templates of the effects come after the kinds, here as in `NEW`.
                let choice = kinds.get(added).copied();
                let choice = choice.unwrap_or_else(|| added - kinds.len() + NEW.len());
                library.add_choice(state, choice, None);
            }
        }
        // A single kind: no menu to choose from.
        Side::Trees => {
            let added = ui.button("New tree");
            ui.tooltip(
                "Add a tree at the top of the list. The right button on a folder adds in it.",
            );
            if added {
                library.add(state, Workspace::Trees, None);
            }
        }
    }
    ui.same_line();
    let folder = ui.picture_button("New folder", Picture::NewFolder, false);
    ui.tooltip("New folder. Drag assets onto it to group them.");
    if folder {
        library.add_folder(state, None);
    }
}

/// The menu bar. The interface adds what shows and hides the panels to the View menu.
fn menus(ui: &Ui, state: &mut EditorState, shell: &mut Shell, side: Side) {
    ui.menu("File", || {
        let unsaved = state
            .opened(shell.side(side).workspace)
            .is_some_and(|asset| state.is_asset_unsaved(&asset));
        if ui.menu_item("Save", "Ctrl+S", unsaved) {
            shell.side_mut(side).save(state);
        }
    });
    ui.menu("View", || {
        ui.menu_toggle("Status bar", &mut shell.status_bar);
        ui.menu_separator();
        if side == Side::Library {
            let biomes = shell.library.workspace == Workspace::Biomes;
            if ui.menu_item("Frame the test patch", "Home", biomes) {
                state.biomes.reset_camera();
            }
        }
        if ui.menu_item("Reset layout", "", true) {
            shell.side_mut(side).layout_resets += 1;
        }
    });
}

/// The facts of the open asset on the left, and the controls on the right.
fn status(state: &EditorState, shell: &Shell, side: Side) -> (String, String) {
    let fps = shell.fps;
    let workspace = shell.side(side).workspace;
    let Some(asset) = state.opened(workspace) else {
        return (String::new(), format!("{fps} FPS"));
    };
    let name = state.asset_name(&asset);
    match workspace {
        Workspace::Biomes => {
            let biome = &state.biomes.edited;
            (
                format!(
                    "Biome {name}   |   {} models   |   Forest density x {:.2}   |   Grass {} %",
                    biome.models().count(),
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
                    state.tree_editor.params.seed(),
                ),
                format!("{}   |   {fps} FPS", orbit::CONTROLS),
            )
        }
        Workspace::Materials => (
            format!("Material {name}"),
            format!("{}   |   {fps} FPS", orbit::CONTROLS),
        ),
        Workspace::Effects => (
            format!("Effect {name}"),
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
        let closed = ui.dialog(library.side.name(), || {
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
    } else if let Some(question) =
        (state.models.question()).filter(|_| library.side == Side::Library)
    {
        match model_panel::names_dialog(ui, question) {
            Some(model_panel::Answer::Import) => state.models.answer(true),
            Some(model_panel::Answer::Cancel) => {
                state.models.answer(false);
                state.import_into = None;
            }
            None => {}
        }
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
    } else if cancel {
        // What showed before Back or Forward shows again, so the history stays.
        if let Some(from) = library.returns_to.take() {
            library.workspace = from;
        }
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
            Asset::Texture(id) => state.materials.users(*id).len() + state.effects.users(*id).len(),
            Asset::Effect(id) => state.effect_users(*id).len(),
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
            Asset::Tree(_) => ui.text_dim("The models that were imported from its exports stay."),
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
                let ground = &state.map.ground;
                let grown = (ground.trees().chain(ground.undergrowth())).any(|t| t.model == *id);
                if grown {
                    ui.text_wrapped("A biome of the map grows it, and would no longer.");
                }
                let named = state
                    .models
                    .path(*id)
                    .and_then(|path| settings::named_source(&path));
                match named {
                    Some(named) => ui.text_dim(format!("Its file, {named}, stays.")),
                    None => ui.text_dim("The USD file that it came from is not deleted."),
                }
            }
            Asset::Effect(_) => {
                if users > 0 {
                    let times = match users {
                        1 => "once".to_owned(),
                        _ => format!("{users} times"),
                    };
                    ui.text_wrapped(format!(
                        "The open scene plays it {times}, and would no longer."
                    ));
                }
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
            Asset::Texture(id) => {
                if users > 0 {
                    let wear = match users {
                        1 => "material or effect wears",
                        _ => "materials and effects wear",
                    };
                    ui.text_wrapped(format!("{users} {wear} it, and would be drawn without it."));
                }
                let named = state
                    .textures
                    .path(*id)
                    .and_then(|path| textures::file::named_picture(&path));
                match named {
                    Some(named) => ui.text_dim(format!("Its picture, {named}, stays.")),
                    None => ui.text_dim("The picture file that it came from is not deleted."),
                }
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
