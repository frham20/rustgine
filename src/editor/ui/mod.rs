//! The window layout: menu bar, dock space, panels and status bar.

pub mod file_menu;
pub mod generator_panel;
pub mod panels;
pub mod settings_panel;
pub mod theme;
pub mod view_panel;

use super::{tools::sculpt, EditorState};
use crate::{camera::Camera, renderer::Renderer, scene::Animation};
use dear_imgui_rs::{
    Condition, DockLayout, DockLayoutApply, DockSplit, Key, MouseCursor, StyleColor, StyleVar, Ui,
    WindowFlags, WindowKey,
};
use glam::Vec2;
use view_panel::ViewInput;

/// Which parts of the window are shown, as chosen in the View menu.
pub struct Panels {
    pub view: bool,
    pub tools: bool,
    pub properties: bool,
    pub generator: bool,
    pub settings: bool,
    pub status: bool,
}

impl Default for Panels {
    fn default() -> Self {
        Self {
            view: true,
            tools: true,
            properties: true,
            generator: true,
            settings: true,
            status: true,
        }
    }
}

/// The state of the window around the map: its panels and the camera.
pub struct Shell {
    pub camera: Camera,
    pub animation: Animation,
    pub panels: Panels,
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
    windows: Windows,
    reset_layout: bool,
}

/// The identities that the dock layout places.
struct Windows {
    view: WindowKey,
    tools: WindowKey,
    properties: WindowKey,
    /// The generation panel, a tab beside Properties.
    generator: WindowKey,
    /// The rendering settings, another tab beside them.
    settings: WindowKey,
}

impl Shell {
    pub fn new(camera: Camera, animation: Animation) -> Self {
        let key = |id, title| WindowKey::new(id, title).expect("valid window identity");
        Self {
            camera,
            animation,
            panels: Panels::default(),
            settings: Default::default(),
            view_input: ViewInput::default(),
            scale: 1.0,
            look: None,
            scene_size: None,
            cursor: None,
            windows: Windows {
                view: key("viewport", "Viewport"),
                tools: key("tools", "Tools"),
                properties: key("properties", "Properties"),
                generator: key("generator", "Generate"),
                settings: key("settings", "Settings"),
            },
            reset_layout: false,
        }
    }

    /// Looks over the whole map.
    pub fn frame_map(&mut self, state: &EditorState) {
        self.camera.frame(state.map.side_m(), state.map.water_level);
    }
}

pub fn draw(ui: &Ui, state: &mut EditorState, shell: &mut Shell, renderer: &mut Renderer) {
    menu_bar(ui, state, shell);
    dock_space(ui, state, shell);
    let keys = [
        shell.windows.tools.clone(),
        shell.windows.properties.clone(),
        shell.windows.view.clone(),
    ];
    let [tools, properties, view] = &keys;
    panels::tools(ui, tools, state, shell);
    panels::properties(ui, properties, state, shell);
    generator_panel::draw(
        ui,
        &shell.windows.generator,
        &mut shell.panels.generator,
        state,
    );
    let settings = shell.windows.settings.clone();
    let mut open = shell.panels.settings;
    settings_panel::draw(ui, &settings, &mut open, shell, renderer);
    shell.panels.settings = open;
    file_menu::draw(ui, state);
    // After the other panels, so that a click on the view ends their editing
    // first.
    view_panel::draw(ui, view, state, shell);
    // After the panels, so that it sees the view of this frame.
    sculpt::update(ui, state);
    shell.cursor = ui.mouse_cursor();
}

fn menu_bar(ui: &Ui, state: &mut EditorState, shell: &mut Shell) {
    if !ui.io().want_text_input() && ui.is_key_pressed(Key::Home) {
        shell.frame_map(state);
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
        ui.menu_item_toggle_no_shortcut("Viewport", &mut panels.view, true);
        ui.menu_item_toggle_no_shortcut("Tools", &mut panels.tools, true);
        ui.menu_item_toggle_no_shortcut("Properties", &mut panels.properties, true);
        ui.menu_item_toggle_no_shortcut("Generate", &mut panels.generator, true);
        ui.menu_item_toggle_no_shortcut("Settings", &mut panels.settings, true);
        ui.menu_item_toggle_no_shortcut("Status bar", &mut panels.status, true);
        ui.separator();
        if ui.menu_item_with_shortcut("Frame the map", "Home") {
            shell.frame_map(state);
        }
        if ui.menu_item("Reset layout") {
            shell.panels = Panels::default();
            shell.reset_layout = true;
        }
    }
}

/// Tools on the left, properties, generation and settings as tabs on the right,
/// the view in the rest.
fn default_layout(windows: &Windows) -> DockLayout {
    DockLayout::split(
        DockSplit::Left,
        0.17,
        DockLayout::tabs([&windows.tools]),
        DockLayout::split(
            DockSplit::Right,
            0.30,
            DockLayout::tabs([&windows.properties, &windows.generator, &windows.settings]),
            DockLayout::tabs([&windows.view]),
        ),
    )
}

/// Fills the area under the menu bar with the dock space, and keeps one line at
/// the bottom for the status bar.
fn dock_space(ui: &Ui, state: &EditorState, shell: &mut Shell) {
    let viewport = ui.main_viewport();
    let (position, size) = (viewport.work_pos(), viewport.work_size());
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
            let layout = default_layout(&shell.windows);
            let apply = if std::mem::take(&mut shell.reset_layout) {
                DockLayoutApply::Replace
            } else {
                DockLayoutApply::IfMissing
            };
            ui.dockspace()
                .root_id(ui.get_id("EditorDockSpace"))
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
    let map = &state.map;
    let side_km = map.side_m() / 1000.0;
    let eye = shell.camera.eye;
    ui.text(format!(
        "{side_km:.2} x {side_km:.2} km   |   {samples} x {samples} samples   |   \
         {step:.2} m spacing   |   Camera {x:.0}, {y:.0}, {z:.0} m",
        samples = map.samples(),
        step = map.step_m,
        x = eye.x,
        y = eye.y,
        z = eye.z,
    ));
    let hint = if shell.view_input.flying {
        format!(
            "WASD, Q/E fly  Shift faster  Wheel {:.0} km/h",
            shell.camera.speed_kmh
        )
    } else {
        format!(
            "Hold the right button to fly   |   {:.0} FPS",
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
