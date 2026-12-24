//! The Asset Library, a window of its own: the tree of the assets of every kind, and
//! around it the view and the panels that edit the one that is open.

use super::{
    biome_panel, biome_preview,
    form::{Drag, Line, Panel, Ui},
    material_panel, material_preview, model_panel, model_preview, orbit, scene_panel, tree_export,
    tree_panel, tree_preview,
    view_panel::{self, Pane, ViewInput},
    Shell, Workspace,
};
use crate::{
    camera::Camera,
    ecs::{component::Model, id::MaterialId},
    editor::{assets::Asset, EditorState},
    interface::{Sketch, VK_D, VK_DELETE, VK_F2, VK_HOME, VK_S},
    renderer::{RenderMode, Renderer, SceneView},
    scene::Animation,
};
use windows::{
    core::{w, HSTRING},
    Win32::{Foundation::HWND, UI::WindowsAndMessaging::*},
};

/// The kinds of assets, in the order of the tree: the name of the kind and the help of the
/// button that adds one.
const KINDS: [(Workspace, &str); 4] = [
    (Workspace::Trees, "Make a new tree."),
    (Workspace::Biomes, "Make a new biome."),
    (
        Workspace::Models,
        "Import a model from a USD file (.usd, .usda, .usdc or .usdz).",
    ),
    (Workspace::Materials, "Make a new PBR material."),
];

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
    /// The asset whose name is being typed.
    rename: Option<Asset>,
    /// Whether to delete it is being asked.
    deleting: Option<Asset>,
    /// How many models refer to the material that the dialog asks about.
    users: Option<(MaterialId, usize)>,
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
            rename: None,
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

    fn add(&mut self, state: &mut EditorState, workspace: Workspace) {
        match state.new_asset(workspace) {
            Ok(Some(asset)) => {
                self.search.clear();
                self.open(state, asset.clone());
                self.rename = Some(asset);
            }
            Ok(None) => {
                self.workspace = workspace;
                state.models.import_asked = true;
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

    fn begin_rename(&mut self, state: &EditorState, asset: Asset) {
        if !is_busy(state, &asset) {
            // The row has to be there for the name to be typed.
            self.search.clear();
            self.rename = Some(asset);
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
        Workspace::Trees => trees(ui, state),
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
            material_panel::draw(ui, &mut state.materials);
            material_preview::toolbar(ui, &mut state.material_view);
        }
    }
    menus(ui, state, shell);
    if shell.status_bar {
        let (left, right) = status(state, shell);
        ui.status(left, right);
    }
    dialogs(ui, state, &mut shell.library);
}

fn trees(ui: &Ui, state: &mut EditorState) {
    let before = state.map.biome.clone();
    if tree_panel::parameters(ui, &mut state.tree_editor, &mut state.map.biome) {
        // Taking the tree for the map is one step that Undo takes back.
        let after = std::mem::replace(&mut state.map.biome, before);
        state.history.replace_biome(&mut state.map, after);
        state.unsaved = true;
    }
    tree_export::draw(ui, &mut state.tree_editor);
    tree_preview::toolbar(ui, &mut state.tree_editor);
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
    let Some(asset) = state.opened(library.workspace) else {
        return;
    };
    if sketch.is_key_pressed(VK_F2) {
        library.begin_rename(state, asset);
    } else if is_busy(state, &asset) {
    } else if sketch.is_key_pressed(VK_DELETE) {
        library.deleting = Some(asset);
    } else if ctrl && sketch.is_key_pressed(VK_D) {
        library.duplicate(state, &asset);
    }
}

/// What the tree was asked for while it drew.
enum Asked {
    Open(Asset),
    Rename(Asset),
    Renamed(Asset, String),
    Add(Workspace),
}

/// The tree of the assets, and the buttons that act on the open one.
fn assets(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    ui.panel(Panel::Assets, || {
        buttons(ui, state, shell);
        let library = &mut shell.library;
        ui.field("##asset_search", "Search", &mut library.search);
        if let Some(file) = state.models.importing() {
            ui.text_dim(format!("Importing {file}..."));
        }
        let mut asked = None;
        let mut typing = false;
        for (workspace, add) in KINDS {
            kind(ui, state, library, workspace, add, &mut asked, &mut typing);
        }
        if !typing {
            // Its row is gone.
            library.rename = None;
        }
        match asked {
            Some(Asked::Open(asset)) => library.open(state, asset),
            Some(Asked::Rename(asset)) => library.begin_rename(state, asset),
            Some(Asked::Renamed(asset, name)) => {
                library.error = state.rename_asset(&asset, &name).err();
            }
            Some(Asked::Add(workspace)) => library.add(state, workspace),
            None => {}
        }
        let ignored = [state.models.ignored(), state.materials.ignored()].concat();
        if !ignored.is_empty() {
            ui.space();
            ui.text_dim("Not listed");
            for file in ignored {
                ui.text_wrapped(file);
            }
        }
        ui.space();
        if ui.wide_button("Read the folders again") {
            state.scan_assets();
        }
        let folders = [
            state.tree_editor.library.folder(),
            state.biomes.library.folder(),
            state.models.folder(),
            state.materials.folder(),
        ];
        let folders: Vec<_> = folders
            .into_iter()
            .flatten()
            .map(|folder| folder.display().to_string())
            .collect();
        ui.tooltip(folders.join("\n"));
    });
}

/// The row of a kind and those of its assets.
fn kind(
    ui: &Ui,
    state: &EditorState,
    library: &mut Library,
    workspace: Workspace,
    add: &str,
    asked: &mut Option<Asked>,
    typing: &mut bool,
) {
    let search = library.search.trim().to_lowercase();
    let assets = state.assets(workspace);
    // What is found shows, whatever was closed.
    let open = !search.is_empty() || ui.is_line_open(workspace.name());
    let free = workspace != Workspace::Models || state.models.importing().is_none();
    let actions = ui.line(
        workspace.name(),
        Line {
            name: workspace.name().to_owned(),
            detail: assets.len().to_string(),
            open: Some(open),
            add: free.then(|| add.to_owned()),
            ..Default::default()
        },
    );
    if actions.added {
        *asked = Some(Asked::Add(workspace));
    }
    if !open {
        return;
    }
    let opened = state.opened(workspace);
    for asset in assets {
        let name = state.asset_name(&asset);
        if !name.to_lowercase().contains(&search) {
            continue;
        }
        let renaming = library.rename.as_ref() == Some(&asset);
        let selected = library.workspace == workspace && opened.as_ref() == Some(&asset);
        *typing |= renaming;
        let help = match workspace {
            Workspace::Trees => "Drag it into the scene to plant it there.",
            Workspace::Biomes => "Drag it into the scene to make it the biome of the map.",
            Workspace::Materials => "The models that refer to it wear it.",
            _ => "Drag it into the scene to put it there.",
        };
        let unsaved = state.is_asset_unsaved(&asset);
        let actions = ui.line(
            &asset,
            Line {
                depth: 1,
                help: if unsaved {
                    format!("{name}\nIt has changes that are not saved.\n{help}")
                } else {
                    format!("{name}\n{help}")
                },
                name,
                detail: if unsaved { "●" } else { "" }.to_owned(),
                selected,
                renaming,
                drag: (workspace != Workspace::Materials).then(|| Drag::Asset(asset.clone())),
                ..Default::default()
            },
        );
        if let Some(name) = actions.renamed {
            library.rename = None;
            *asked = Some(Asked::Renamed(asset, name));
        } else if actions.cancelled {
            library.rename = None;
        } else if actions.double_clicked {
            *asked = Some(Asked::Rename(asset));
        } else if actions.clicked {
            *asked = Some(Asked::Open(asset));
        }
    }
}

fn buttons(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    let opened = state.opened(shell.library.workspace);
    let free = opened.clone().filter(|asset| !is_busy(state, asset));
    let (mut renamed, mut copied, mut deleted) = (false, false, false);
    {
        let _none = ui.disabled(free.is_none());
        renamed |= ui.button("Rename");
        ui.tooltip("Give the open asset another name. F2, or a double click on its name");
        ui.same_line();
        copied |= ui.button("Duplicate");
        ui.tooltip("Copy the open asset. Ctrl+D");
        ui.same_line();
        deleted |= ui.button("Delete...");
        ui.tooltip("Delete the file of the open asset. Del");
    }
    if let Some(asset) = free {
        if renamed {
            shell.library.begin_rename(state, asset);
        } else if copied {
            shell.library.duplicate(state, &asset);
        } else if deleted {
            shell.library.deleting = Some(asset);
        }
    }
    let model = match opened {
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
                    "Biome {name}   |   {} trees   |   Forest density {:.2}   |   Grass {} %",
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
    // Every model file is read for this, so only once.
    if let Asset::Material(id) = asset {
        if library.users.is_none_or(|(counted, _)| counted != id) {
            library.users = Some((id, state.models.users(id).len()));
        }
    }
    let users = library.users.map_or(0, |(_, users)| users);
    let (delete, cancel) = ui.dialog("Delete the asset", || {
        let name = state.asset_name(&asset);
        ui.text_wrapped(format!(
            "Delete the {} {name} from the library?",
            asset.kind()
        ));
        match &asset {
            Asset::Tree(_) => ui.text_dim("The biomes that have it keep their copy."),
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
                ui.text_dim("The USD file that it came from is not deleted.");
            }
            Asset::Material(_) => {
                if users > 0 {
                    let refer = match users {
                        1 => "model refers",
                        _ => "models refer",
                    };
                    ui.text_wrapped(format!(
                        "{users} {refer} to it, and would be drawn plain grey there."
                    ));
                }
                ui.text_dim("The picture files that it came from are not deleted.");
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
