//! The window layout: menu bar, dock space, panels and status bar.

pub mod atmosphere_group;
pub mod biome_group;
pub mod biome_library;
pub mod biome_panel;
pub mod biome_preview;
pub mod entity_panel;
pub mod file_menu;
pub mod generator_panel;
pub mod hdr_panel;
pub mod icons;
pub mod model_panel;
pub mod model_preview;
pub mod orbit;
pub mod panels;
pub mod play;
pub mod properties_panel;
pub mod scene_panel;
pub mod settings_panel;
pub mod theme;
pub mod toolbar;
pub mod tree_library;
pub mod tree_panel;
pub mod tree_preview;
pub mod view_panel;

use super::{
    tools::{
        markers::{self, Click},
        model_pick, sculpt, transform_tool, visuals,
    },
    EditorState,
};
use crate::{
    camera::Camera,
    ecs::{component::Camera as EntityCamera, id::EntityId, world::World},
    player::Player,
    renderer::{Guide, RenderMode, Renderer},
    scene::{Animation, ModelInstance},
};
use dear_imgui_rs::{
    Condition, DockLayout, DockLayoutApply, DockSplit, Key, MouseCursor, PopupQueryFlags,
    StyleColor, StyleVar, Ui, WindowFlags, WindowKey,
};
use glam::Vec2;
use view_panel::ViewInput;

/// What the window is for: each has its own panels and its own layout.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Workspace {
    /// The scene: its sky, its terrain and its biomes, with the tools that edit
    /// them.
    #[default]
    Scene,
    /// The trees: their parameters and their preview.
    Trees,
    /// The biomes: the trees and the grass of a map, seen on a test patch.
    Biomes,
    /// The models: the library, the import, the preview and the distances of a model.
    Models,
}

/// An element of the scene, as the Scene panel lists it: the one that is selected
/// is what the Properties panel shows.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum SceneItem {
    /// The time of day, the Sun, the air, the clouds and the lens.
    Atmosphere = 0,
    /// The ground: the sculpting tools, the generation and the facts of the map.
    #[default]
    Terrain = 1,
    /// The forest and the grass of the map, a child of the terrain.
    Biomes = 2,
    /// One of the entities, which `Shell::entity` says.
    Entity = 3,
    /// Nothing: a click in the view on nothing that can be selected leaves this.
    None = 4,
}

/// Which parts of the window are shown, as chosen in the View menu.
pub struct Panels {
    pub view: bool,
    pub scene: bool,
    pub properties: bool,
    /// The library of models beside the scene.
    pub models: bool,
    pub settings: bool,
    pub status: bool,
    pub tree: bool,
    pub tree_preview: bool,
    pub tree_library: bool,
    pub biome: bool,
    pub biome_preview: bool,
    pub biome_library: bool,
    pub model: bool,
    pub model_preview: bool,
    pub model_library: bool,
}

impl Default for Panels {
    fn default() -> Self {
        Self {
            view: true,
            scene: true,
            properties: true,
            models: true,
            settings: true,
            status: true,
            tree: true,
            tree_preview: true,
            tree_library: true,
            biome: true,
            biome_preview: true,
            biome_library: true,
            model: true,
            model_preview: true,
            model_library: true,
        }
    }
}

/// The state of the window around the map: its panels and the camera.
pub struct Shell {
    pub camera: Camera,
    pub animation: Animation,
    /// How the view draws the scene.
    pub render_mode: RenderMode,
    pub panels: Panels,
    pub workspace: Workspace,
    /// The element of the scene whose properties are shown.
    pub selection: SceneItem,
    /// The entity that `SceneItem::Entity` is.
    pub entity: Option<EntityId>,
    /// What the panels of the entities remember between frames.
    pub entity_ui: scene_panel::EntityUi,
    /// What the lists of models remember between frames.
    pub model_ui: model_panel::ModelUi,
    /// The model that is held over the view, at the place where it would go.
    pub dropping: Option<ModelInstance>,
    /// Text for the clipboard, which the frame loop hands to the interface once
    /// the frame is built.
    pub copy: Option<String>,
    pub settings: settings_panel::SettingsState,
    pub view_input: ViewInput,
    /// Physical pixels per interface unit.
    pub scale: f32,
    /// Mouse movement in pixels while the cursor is held for mouse look.
    pub look: Option<Vec2>,
    /// The size in pixels of the view that this frame shows, if it shows one.
    pub scene_size: Option<[u32; 2]>,
    /// The mouse cursor that the interface asks for.
    pub cursor: Option<MouseCursor>,
    /// Set by the View menu: every setting goes back to its default.
    pub reset_settings: bool,
    /// The person that the camera is while the game plays.
    pub playing: Option<Player>,
    /// The camera entity that the view shows the scene through, in place of the
    /// editor's camera, which it leaves as it was.
    pub through: Option<EntityId>,
    /// Escape was pressed in the game, which ends it after this frame.
    pub stop_play: bool,
    /// How many lights that mattered the last frame left out, for want of room.
    pub lights_skipped: usize,
    /// The lines that the view draws for the selected entity's components.
    pub guides: Vec<Guide>,
    /// The size of the window's client area in pixels, which the game fills.
    pub window_pixels: [u32; 2],
    windows: Windows,
    reset_layout: bool,
}

/// The identities that the dock layout places.
struct Windows {
    view: WindowKey,
    /// The elements of the scene, as a tree.
    scene: WindowKey,
    /// What the selected element is made of, with its tools.
    properties: WindowKey,
    /// The library of models, under the elements of the scene.
    models: WindowKey,
    /// The rendering settings, a tab beside the properties.
    settings: WindowKey,
    /// The Trees workspace: the parameters, the preview with its toolbar, and the
    /// library with the export.
    tree: WindowKey,
    tree_preview: WindowKey,
    tree_library: WindowKey,
    /// The Biomes workspace: the biome, the preview with its camera, and the
    /// library of biomes and trees.
    biome: WindowKey,
    biome_preview: WindowKey,
    biome_library: WindowKey,
    /// The Models workspace: what the chosen model is made of, the preview with its
    /// toolbar, and the library.
    model: WindowKey,
    model_preview: WindowKey,
    model_library: WindowKey,
}

impl Shell {
    pub fn new(camera: Camera, animation: Animation) -> Self {
        let key = |id, title| WindowKey::new(id, title).expect("valid window identity");
        Self {
            camera,
            animation,
            render_mode: RenderMode::default(),
            panels: Panels::default(),
            workspace: Workspace::default(),
            selection: SceneItem::default(),
            entity: None,
            entity_ui: Default::default(),
            model_ui: Default::default(),
            dropping: None,
            copy: None,
            settings: Default::default(),
            view_input: ViewInput::default(),
            scale: 1.0,
            look: None,
            scene_size: None,
            cursor: None,
            windows: Windows {
                view: key("viewport", "Viewport"),
                scene: key("scene", "Scene"),
                properties: key("properties", "Properties"),
                models: key("scene_models", "Models"),
                settings: key("settings", "Settings"),
                tree: key("tree", "Tree"),
                tree_preview: key("tree_preview", "Preview"),
                tree_library: key("tree_library", "Library"),
                biome: key("biome", "Biome"),
                biome_preview: key("biome_preview", "Biome preview"),
                biome_library: key("biome_library", "Biome library"),
                model: key("model", "Model"),
                model_preview: key("model_preview", "Model preview"),
                model_library: key("model_library", "Model library"),
            },
            reset_layout: false,
            reset_settings: false,
            playing: None,
            through: None,
            stop_play: false,
            lights_skipped: 0,
            guides: Vec::new(),
            window_pixels: [1, 1],
        }
    }

    /// Puts the panels back where the editor opens them.
    pub fn reset_layout(&mut self) {
        self.panels = Panels::default();
        self.reset_layout = true;
    }

    /// Looks over the whole map.
    /// The camera that the view of the scene is drawn with: the editor's, or that of
    /// the camera entity that the view looks through.
    pub fn view_camera(&self, world: &World) -> Camera {
        self.through
            .and_then(|id| self.camera.through(world, id))
            .unwrap_or(self.camera)
    }

    pub fn frame_map(&mut self, state: &EditorState) {
        self.camera.frame(state.map.side_m(), state.map.water_level);
    }
}

pub fn draw(ui: &Ui, state: &mut EditorState, shell: &mut Shell, renderer: &mut Renderer) {
    shell.guides.clear();
    shell.dropping = None;
    if shell.stop_play {
        play::stop(shell);
    }
    // In the game nothing else is drawn: not the menu, not the panels.
    if shell.playing.is_some() {
        play::frame(ui, state, shell);
        return;
    }
    menu_bar(ui, state, shell);
    toolbar::draw(ui, state, shell);
    dock_space(ui, state, shell);
    match shell.workspace {
        Workspace::Scene => scene_workspace(ui, state, shell, renderer),
        Workspace::Trees => trees_workspace(ui, state, shell),
        Workspace::Biomes => biomes_workspace(ui, state, shell),
        Workspace::Models => models_workspace(ui, state, shell, renderer),
    }
}

/// The panels of the scene: its elements and what they are made of, the settings,
/// and the view of the scene.
fn scene_workspace(ui: &Ui, state: &mut EditorState, shell: &mut Shell, renderer: &mut Renderer) {
    // An entity that an undo took away, or a file replaced, is no longer there.
    if shell.selection == SceneItem::Entity && scene_panel::selected_entity(state, shell).is_none()
    {
        shell.selection = SceneItem::Terrain;
        shell.entity = None;
    }
    let windows = &shell.windows;
    let (scene, properties, view) = (
        windows.scene.clone(),
        windows.properties.clone(),
        windows.view.clone(),
    );
    let mut open = shell.panels.scene;
    // A camera that is gone, or that is no camera any more, is no longer looked
    // through.
    if shell.through.is_some_and(|id| {
        !state.entities.contains(id) || state.entities.get::<EntityCamera>(id).is_none()
    }) {
        shell.through = None;
    }
    scene_panel::draw(ui, &scene, &mut open, state, shell);
    shell.panels.scene = open;
    let added = model_panel::beside_scene(
        ui,
        &shell.windows.models,
        &mut shell.panels.models,
        &mut state.models,
        &mut shell.model_ui,
    );
    if let Some(model) = added {
        scene_panel::add_model(state, shell, model, None);
    }
    let mut open = shell.panels.properties;
    properties_panel::draw(ui, &properties, &mut open, state, shell);
    shell.panels.properties = open;
    let settings = shell.windows.settings.clone();
    let mut open = shell.panels.settings;
    settings_panel::draw(ui, &settings, &mut open, shell, renderer);
    shell.panels.settings = open;
    file_menu::draw(ui, state);
    // After the other panels, so that a click on the view ends their editing
    // first.
    view_panel::draw(
        ui,
        &view,
        state,
        shell,
        renderer.look().drop_per_square_metre(),
    );
    if shell.through.is_some() {
        leave_camera_view(ui, shell);
    } else {
        entity_tools(ui, state, shell, renderer);
    }
    scene_panel::shortcuts(ui, state, shell);
    // After the panels, so that it sees the view of this frame.
    sculpt::update(ui, state);
    shell.cursor = ui.mouse_cursor();
}

/// The tools of the entities, and their markers, over the view of this frame.
pub(in crate::editor) fn entity_tools(
    ui: &Ui,
    state: &mut EditorState,
    shell: &mut Shell,
    renderer: &mut Renderer,
) {
    let selected = scene_panel::selected_entity(state, shell);
    let flying = shell.view_input.flying;
    // Hidden by what is in front of them, unlike the handles drawn next.
    shell.guides = visuals::guides(state, renderer.models(), selected);
    let taken = transform_tool::update(ui, state, selected, flying);
    match markers::update(ui, state, renderer.models(), selected, taken) {
        Some(Click::Marker(id)) => scene_panel::select(state, shell, id),
        Some(Click::Scene(view, ray)) => {
            match model_pick::under(state, renderer.models(), &view, ray) {
                Some(id) => scene_panel::select(state, shell, id),
                None => scene_panel::clear_selection(shell),
            }
        }
        None => {}
    }
}

/// Escape ends the view through a camera, unless it means something else: closing a
/// dialog or ending the edit of a field.
fn leave_camera_view(ui: &Ui, shell: &mut Shell) {
    if ui.is_key_pressed_with_repeat(Key::Escape, false)
        && !ui.io().want_text_input()
        && !ui.is_popup_open_with_flags(
            "",
            PopupQueryFlags::ANY_POPUP_ID | PopupQueryFlags::ANY_POPUP_LEVEL,
        )
    {
        shell.through = None;
    }
}

/// The panels of the trees. The scene is not drawn, and no tool is at work.
fn trees_workspace(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    state.view = None;
    shell.through = None;
    shell.scene_size = None;
    shell.view_input = ViewInput::default();
    let windows = &shell.windows;
    let (tree, preview, library) = (
        windows.tree.clone(),
        windows.tree_preview.clone(),
        windows.tree_library.clone(),
    );
    let editor = &mut state.tree_editor;
    let panels = &mut shell.panels;
    let before = state.map.biome.clone();
    if tree_panel::parameters(ui, &tree, &mut panels.tree, editor, &mut state.map.biome) {
        // Taking the tree for the map is one step that Undo takes back.
        let after = std::mem::replace(&mut state.map.biome, before);
        state.history.replace_biome(&mut state.map, after);
        state.unsaved = true;
    }
    let error = state.files.error_mut();
    tree_library::draw(ui, &library, &mut panels.tree_library, editor, error);
    file_menu::draw(ui, state);
    tree_preview::draw(
        ui,
        &preview,
        &mut shell.panels.tree_preview,
        &mut state.tree_editor,
        shell.scale,
    );
    shell.cursor = ui.mouse_cursor();
}

/// The panels of the biomes. The map is not on screen: the preview shows the
/// biome on a patch, and no tool is at work.
fn biomes_workspace(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    shell.through = None;
    state.view = None;
    let windows = &shell.windows;
    let (biome, preview, library) = (
        windows.biome.clone(),
        windows.biome_preview.clone(),
        windows.biome_library.clone(),
    );
    let mut open = shell.panels.biome;
    biome_panel::draw(ui, &biome, &mut open, state);
    shell.panels.biome = open;
    let mut open = shell.panels.biome_library;
    biome_library::draw(ui, &library, &mut open, state);
    shell.panels.biome_library = open;
    file_menu::draw(ui, state);
    biome_preview::draw(ui, &preview, state, shell);
    shell.cursor = ui.mouse_cursor();
}

/// The panels of the models. The scene is not drawn, and no tool is at work.
fn models_workspace(ui: &Ui, state: &mut EditorState, shell: &mut Shell, renderer: &mut Renderer) {
    state.view = None;
    shell.through = None;
    shell.scene_size = None;
    shell.view_input = ViewInput::default();
    let windows = &shell.windows;
    let panels = &mut shell.panels;
    let library = &mut state.models;
    let added = model_panel::library(
        ui,
        &windows.model_library,
        &mut panels.model_library,
        library,
        &mut shell.model_ui,
        &state.entities,
        state.files.error_mut(),
    );
    model_panel::facts(ui, &windows.model, &mut panels.model, library);
    model_preview::draw(
        ui,
        &windows.model_preview,
        &mut panels.model_preview,
        library,
        renderer.models(),
        &mut state.model_view,
        shell.scale,
    );
    if let Some(model) = added {
        scene_panel::add_model(state, shell, model, None);
        shell.workspace = Workspace::Scene;
    }
    file_menu::draw(ui, state);
    shell.cursor = ui.mouse_cursor();
}

fn menu_bar(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    if !ui.io().want_text_input() && ui.is_key_pressed(Key::Home) {
        frame(state, shell);
    }
    let Some(_bar) = ui.begin_main_menu_bar() else {
        return;
    };
    if let Some(_menu) = ui.begin_menu("File") {
        file_menu::items(ui, state);
    }
    if let Some(_menu) = ui.begin_menu("Edit") {
        sculpt::edit_menu(ui, state);
    }
    if let Some(_menu) = ui.begin_menu("View") {
        let panels = &mut shell.panels;
        match shell.workspace {
            Workspace::Scene => {
                ui.menu_item_toggle_no_shortcut("Viewport", &mut panels.view, true);
                ui.menu_item_toggle_no_shortcut("Scene", &mut panels.scene, true);
                ui.menu_item_toggle_no_shortcut("Models", &mut panels.models, true);
                ui.menu_item_toggle_no_shortcut("Properties", &mut panels.properties, true);
                ui.menu_item_toggle_no_shortcut("Settings", &mut panels.settings, true);
            }
            Workspace::Trees => {
                ui.menu_item_toggle_no_shortcut("Preview", &mut panels.tree_preview, true);
                ui.menu_item_toggle_no_shortcut("Tree", &mut panels.tree, true);
                ui.menu_item_toggle_no_shortcut("Library", &mut panels.tree_library, true);
            }
            Workspace::Biomes => {
                ui.menu_item_toggle_no_shortcut("Preview", &mut panels.biome_preview, true);
                ui.menu_item_toggle_no_shortcut("Biome", &mut panels.biome, true);
                ui.menu_item_toggle_no_shortcut("Library", &mut panels.biome_library, true);
            }
            Workspace::Models => {
                ui.menu_item_toggle_no_shortcut("Preview", &mut panels.model_preview, true);
                ui.menu_item_toggle_no_shortcut("Model", &mut panels.model, true);
                ui.menu_item_toggle_no_shortcut("Library", &mut panels.model_library, true);
            }
        }
        ui.menu_item_toggle_no_shortcut("Status bar", &mut panels.status, true);
        ui.separator();
        if ui.menu_item_with_shortcut("Frame the map", "Home") {
            frame(state, shell);
        }
        if ui.menu_item("Reset layout") {
            shell.reset_layout();
        }
        if ui.menu_item("Reset all settings") {
            shell.reset_settings = true;
        }
    }
}

/// Puts the camera of the workspace back: over the map, or at the forest of the
/// preview.
fn frame(state: &mut EditorState, shell: &mut Shell) {
    if shell.workspace == Workspace::Biomes {
        state.biomes.reset_camera();
    } else {
        shell.frame_map(state);
    }
}

/// The scene over the models on the left, the properties and the settings as tabs on the right,
/// the view in the rest.
fn scene_layout(windows: &Windows) -> DockLayout {
    DockLayout::split(
        DockSplit::Left,
        0.16,
        DockLayout::split(
            DockSplit::Down,
            0.4,
            DockLayout::tabs([&windows.models]),
            DockLayout::tabs([&windows.scene]),
        ),
        DockLayout::split(
            DockSplit::Right,
            0.26,
            DockLayout::tabs([&windows.properties, &windows.settings]),
            DockLayout::tabs([&windows.view]),
        ),
    )
}

/// The parameters of the tree on the left, the library on the right, the
/// preview in the rest.
fn trees_layout(windows: &Windows) -> DockLayout {
    DockLayout::split(
        DockSplit::Left,
        0.22,
        DockLayout::tabs([&windows.tree]),
        DockLayout::split(
            DockSplit::Right,
            0.22,
            DockLayout::tabs([&windows.tree_library]),
            DockLayout::tabs([&windows.tree_preview]),
        ),
    )
}

/// The biome on the left, the library on the right, the preview in the rest.
fn biomes_layout(windows: &Windows) -> DockLayout {
    DockLayout::split(
        DockSplit::Left,
        0.24,
        DockLayout::tabs([&windows.biome]),
        DockLayout::split(
            DockSplit::Right,
            0.22,
            DockLayout::tabs([&windows.biome_library]),
            DockLayout::tabs([&windows.biome_preview]),
        ),
    )
}

/// The library on the left, the model on the right, the preview in the rest.
fn models_layout(windows: &Windows) -> DockLayout {
    DockLayout::split(
        DockSplit::Left,
        0.2,
        DockLayout::tabs([&windows.model_library]),
        DockLayout::split(
            DockSplit::Right,
            0.32,
            DockLayout::tabs([&windows.model]),
            DockLayout::tabs([&windows.model_preview]),
        ),
    )
}

/// Fills the area under the menu bar with the dock space, and keeps one line at
/// the bottom for the status bar.
fn dock_space(ui: &Ui, state: &EditorState, shell: &mut Shell) {
    let viewport = ui.main_viewport();
    // Under the toolbar.
    let (position, size) = (
        [
            viewport.work_pos()[0],
            viewport.work_pos()[1] + toolbar::HEIGHT,
        ],
        [
            viewport.work_size()[0],
            viewport.work_size()[1] - toolbar::HEIGHT,
        ],
    );
    let _padding = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
    let _rounding = ui.push_style_var(StyleVar::WindowRounding(0.0));
    let _border = ui.push_style_var(StyleVar::WindowBorderSize(0.0));
    let _spacing = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
    let _background = ui.push_style_color(StyleColor::WindowBg, theme::CHROME);
    ui.window("##EditorHost")
        .position(position, Condition::Always)
        .size(size, Condition::Always)
        .flags(
            WindowFlags::NO_DECORATION
                | WindowFlags::NO_MOVE
                | WindowFlags::NO_DOCKING
                | WindowFlags::NO_SAVED_SETTINGS
                | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS
                | WindowFlags::NO_NAV_FOCUS,
        )
        .build(|| {
            let [width, height] = ui.content_region_avail();
            let status_height = if shell.panels.status {
                ui.frame_height()
            } else {
                0.0
            };
            // Each workspace has a dock space of its own, so that each keeps its
            // layout while the other is shown.
            let (root, layout) = match shell.workspace {
                // The name changes when a window joins the layout, so that a saved layout
                // without it makes way for the new one.
                Workspace::Scene => ("SceneDockSpace2", scene_layout(&shell.windows)),
                // The name changes when a window joins the layout, so that a
                // saved layout without it makes way for the new one.
                Workspace::Trees => ("TreeDockSpace2", trees_layout(&shell.windows)),
                Workspace::Biomes => ("BiomeDockSpace", biomes_layout(&shell.windows)),
                Workspace::Models => ("ModelDockSpace2", models_layout(&shell.windows)),
            };
            let apply = if std::mem::take(&mut shell.reset_layout) {
                DockLayoutApply::Replace
            } else {
                DockLayoutApply::IfMissing
            };
            ui.dockspace()
                .root_id(ui.get_id(root))
                .current_window([width, (height - status_height).max(1.0)])
                .layout(&layout, apply)
                .build()
                .expect("the layout names each window once");
            if shell.panels.status {
                ui.dummy([8.0, 0.0]);
                ui.same_line();
                ui.align_text_to_frame_padding();
                status_bar(ui, state, shell);
            }
        });
}

fn status_bar(ui: &Ui, state: &EditorState, shell: &Shell) {
    if shell.workspace == Workspace::Biomes {
        let biome = &state.biomes.edited;
        ui.text(format!(
            "Biome {}   |   {} trees   |   Forest density {:.2}   |   Grass {} %",
            biome.name,
            biome.trees.len(),
            biome.forest_density,
            biome.grass.density_percent,
        ));
        let hint = format!(
            "Hold the right button to fly   |   {:.0} FPS",
            ui.io().framerate()
        );
        ui.same_line();
        let x = ui.window_width() - ui.calc_text_size(&hint)[0] - 10.0;
        if x > ui.cursor_pos()[0] + 16.0 {
            ui.same_line_with_pos(x);
            ui.text_disabled(hint);
        } else {
            ui.new_line();
        }
        return;
    }
    if shell.workspace == Workspace::Models {
        ui.text(match state.models.entries().len() {
            1 => "1 model".to_owned(),
            count => format!("{count} models"),
        });
        return;
    }
    if shell.workspace == Workspace::Trees {
        let mesh = state.tree_editor.mesh();
        ui.text(format!(
            "Tree   |   {:.1} m high, {:.1} m wide   |   {} triangles   |   Seed {}",
            mesh.max.y,
            mesh.crown_diameter(),
            mesh.triangle_count(),
            state.tree_editor.params.seed,
        ));
        let hint = format!(
            "Drag to turn   Wheel to zoom   |   {:.0} FPS",
            ui.io().framerate()
        );
        ui.same_line();
        let x = ui.window_width() - ui.calc_text_size(&hint)[0] - 10.0;
        if x > ui.cursor_pos()[0] + 16.0 {
            ui.same_line_with_pos(x);
            ui.text_disabled(hint);
        } else {
            ui.new_line();
        }
        return;
    }
    let map = &state.map;
    let side_km = map.side_m() / 1000.0;
    let eye = shell.camera.eye;
    let mut description = format!(
        "{side_km:.2} x {side_km:.2} km   |   {samples} x {samples} samples   |   \
         {step:.2} m spacing   |   Camera {x:.0}, {y:.0}, {z:.0} m",
        samples = map.samples(),
        step = map.step_m,
        x = eye.x,
        y = eye.y,
        z = eye.z,
    );
    if shell.lights_skipped > 0 {
        description += &format!(
            "   |   {} lights not drawn (the strongest {} are)",
            shell.lights_skipped,
            crate::scene::MAX_LIGHTS
        );
    }
    ui.text(description);
    let hint = if shell.view_input.flying {
        format!(
            "WASD, Q/E fly  Shift faster  Wheel {:.0} km/h",
            shell.camera.speed_kmh
        )
    } else {
        format!(
            "Wheel brush size   Hold the right button to fly   |   {:.0} FPS",
            ui.io().framerate()
        )
    };
    let width = ui.calc_text_size(&hint)[0];
    ui.same_line();
    // Drop the hint rather than letting it cover the map description.
    let x = ui.window_width() - width - 10.0;
    if x > ui.cursor_pos()[0] + 16.0 {
        ui.same_line_with_pos(x);
        ui.text_disabled(hint);
    } else {
        ui.new_line();
    }
}
