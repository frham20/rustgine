//! The thread of the engine: the loop of `editor::app` without its panels. Dear
//! ImGui draws only the view of the scene, with the marks of its tools.

use super::link::{Command, Link, Snapshot};
use crate::{
    camera::Camera,
    editor::{
        tools::{history::History, sculpt},
        ui::{self, scene_panel, theme, view_panel, Shell},
        EditorState, MapChange,
    },
    fps::pace_frame,
    interface::{Interface, InterfaceInput},
    renderer::{Renderer, Surface},
    scene::{Animation, SceneOptions},
    terrain::floor::Floor,
    window::DisplayCheck,
    AppResult,
};
use dear_imgui_rs::{Condition, StyleVar, Ui, WindowFlags, WindowKey};
use glam::Vec2;
use std::{
    sync::{mpsc::Receiver, Arc},
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, RECT, WPARAM},
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{GetClientRect, IsIconic},
    },
};

const FPS_PERIOD: Duration = Duration::from_millis(500);
/// Between two looks at the window while it is minimised.
const HIDDEN_PAUSE: Duration = Duration::from_millis(20);

pub struct Settings {
    pub warp: bool,
    pub sdr: bool,
    pub scene: SceneOptions,
}

/// Draws the scene in `hwnd` until it is told to quit. The window has to outlive the
/// thread.
pub fn start(
    hwnd: HWND,
    settings: Settings,
    commands: Receiver<Command>,
    link: Arc<Link>,
) -> JoinHandle<()> {
    // A window handle is only a number, and Windows lets every thread of the process
    // draw in the window.
    let window = hwnd.0 as usize;
    std::thread::spawn(move || {
        let hwnd = HWND(window as *mut _);
        if let Err(error) = unsafe { run(hwnd, &settings, &commands, &link) } {
            link.fail(format!("The engine stopped: {error}"));
        }
    })
}

/// The size of the client area in pixels, unless nothing of it is visible.
unsafe fn visible_size(hwnd: HWND) -> AppResult<Option<[u32; 2]>> {
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect)?;
    let visible = !IsIconic(hwnd).as_bool() && rect.right > 0 && rect.bottom > 0;
    Ok(visible.then_some([rect.right as u32, rect.bottom as u32]))
}

unsafe fn run(
    hwnd: HWND,
    settings: &Settings,
    commands: &Receiver<Command>,
    link: &Link,
) -> AppResult<()> {
    let mut interface = Interface::new();
    theme::apply(&mut interface.context);
    let mut renderer = Renderer::new(
        hwnd,
        visible_size(hwnd)?.unwrap_or([1, 1]),
        settings.warp,
        settings.sdr,
        settings.scene,
        Surface::UnderInterface,
        &mut interface.context,
    )?;
    renderer.follow_windows_white(hwnd);
    let input = InterfaceInput::default();
    let key = WindowKey::new("viewport", "Viewport")?;

    let mut state = EditorState::new();
    renderer.load_map(&state.map)?;
    renderer.set_atmosphere(&state.map.atmosphere);
    let mut atmosphere_seen = state.map.atmosphere;
    let mut animation = Animation::new(0.0);
    animation.set_day_minutes(f64::from(state.map.atmosphere.day_minutes));
    let mut camera = Camera::start(state.map.side_m(), state.map.height_at(Vec2::ZERO));
    camera.speed_kmh = Camera::speed_for(state.map.side_m());
    let mut shell = Shell::new(camera, animation);

    let mut previous = Instant::now();
    let mut display_check = DisplayCheck::new();
    let (mut fps, mut frames, mut counted) = (0, 0u32, Instant::now());
    loop {
        for command in commands.try_iter() {
            if matches!(command, Command::Quit) {
                return Ok(());
            }
            obey(command, &input, &mut state, &mut shell);
        }
        let Some(size) = visible_size(hwnd)? else {
            std::thread::sleep(HIDDEN_PAUSE);
            previous = Instant::now();
            continue;
        };
        let now = Instant::now();
        renderer.refresh(hwnd, size[0], size[1], display_check.due(now))?;
        let seconds = now.duration_since(previous).as_secs_f32();
        previous = now;
        shell.animation.advance(f64::from(seconds));
        shell.scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        shell.window_pixels = size;
        shell.look = link.take_look();
        let rect = link.view();
        let overlay = interface.frame(
            &input,
            [size[0] as f32, size[1] as f32, shell.scale],
            seconds,
            &mut renderer,
            |ui, renderer| view(ui, &key, rect, &mut state, &mut shell, renderer),
        );
        if state.map.atmosphere != atmosphere_seen {
            atmosphere_seen = state.map.atmosphere;
            renderer.set_atmosphere(&atmosphere_seen);
            shell
                .animation
                .set_day_minutes(f64::from(atmosphere_seen.day_minutes));
        }
        shell.camera.keep_above(&Floor::new(&state.map));

        let camera = shell.camera;
        let lights = view_panel::scene_lights(&state.entities);
        let models = view_panel::scene_models(&state.entities);
        state.models.serve(renderer.models(), &models, None);
        let scene = view_panel::scene_view(&shell, &camera, &lights, &models);
        renderer.draw_editor(overlay, scene, None, None)?;

        match std::mem::take(&mut state.change) {
            MapChange::None => {}
            MapChange::Region(rect) => renderer.update_map_region(&state.map, rect)?,
            MapChange::Replaced => renderer.load_map(&state.map)?,
        }
        renderer.settle_map()?;

        frames += 1;
        let elapsed = counted.elapsed();
        if elapsed >= FPS_PERIOD {
            fps = (f64::from(frames) / elapsed.as_secs_f64()).round() as u32;
            (frames, counted) = (0, Instant::now());
        }
        link.publish(snapshot(&state, &shell, &renderer, fps));
        pace_frame(now, shell.settings.max_fps());
    }
}

/// Draws the scene and its tools in `rect`, which is in physical pixels.
fn view(
    ui: &Ui,
    key: &WindowKey,
    rect: [f32; 4],
    state: &mut EditorState,
    shell: &mut Shell,
    renderer: &mut Renderer,
) {
    state.view = None;
    shell.scene_size = None;
    shell.guides.clear();
    let [left, top, right, bottom] = rect;
    // Dear ImGui puts windows at whole units. The scene goes a little under the panels
    // around it, rather than leave a gap.
    let min = (Vec2::new(left, top) / shell.scale).floor();
    let max = (Vec2::new(right, bottom) / shell.scale).ceil();
    if (max - min).min_element() >= 1.0 {
        let _padding = ui.push_style_var(StyleVar::WindowPadding([0.0; 2]));
        let _border = ui.push_style_var(StyleVar::WindowBorderSize(0.0));
        let _smallest = ui.push_style_var(StyleVar::WindowMinSize([1.0; 2]));
        let curve = renderer.look().drop_per_square_metre();
        ui.window(key)
            .position(min.to_array(), Condition::Always)
            .size((max - min).to_array(), Condition::Always)
            .flags(
                WindowFlags::NO_DECORATION
                    | WindowFlags::NO_MOVE
                    | WindowFlags::NO_BACKGROUND
                    | WindowFlags::NO_SAVED_SETTINGS
                    | WindowFlags::NO_SCROLL_WITH_MOUSE
                    | WindowFlags::NO_NAV_INPUTS,
            )
            .build(|| view_panel::contents(ui, key, state, shell, curve));
    }
    if shell.scene_size.is_none() {
        shell.view_input = Default::default();
    }
    ui::entity_tools(ui, state, shell, renderer);
    sculpt::update(ui, state);
}

fn obey(command: Command, input: &InterfaceInput, state: &mut EditorState, shell: &mut Shell) {
    match command {
        Command::Input(message, w, l) => input.push(message, WPARAM(w), LPARAM(l)),
        Command::Tool(tool) => {
            state.deselect_tool();
            if let Some(tool) = tool {
                state.brush.tool = tool;
                state.brush.enabled = true;
            }
        }
        Command::Radius(radius) => state.brush.radius_m = radius,
        Command::Strength(strength) => state.brush.strength = strength,
        Command::Falloff(falloff) => state.brush.falloff = falloff,
        Command::Time(minutes) => state.map.atmosphere.day_minutes = minutes,
        Command::Mode(mode) => shell.render_mode = mode,
        Command::MaxFps(limit) => shell.settings.max_fps = limit,
        Command::Undo if !state.history.is_busy() => sculpt::travel(state, History::undo),
        Command::Redo if !state.history.is_busy() => sculpt::travel(state, History::redo),
        // A stroke is still going.
        Command::Undo | Command::Redo => {}
        Command::AddLight => scene_panel::add(state, shell, scene_panel::Kind::Light),
        Command::Select(id) if state.entities.contains(id) => {
            scene_panel::select(state, shell, id);
        }
        Command::Rename(id, name) if state.entities.contains(id) => {
            if let Err(error) = state.edit_entities().rename(id, &name) {
                shell.entity_ui.notice = Some(error.to_string());
            }
        }
        // An undo took the entity away in the meantime.
        Command::Select(_) | Command::Rename(..) => {}
        Command::Quit => unreachable!("the loop takes it"),
    }
}

fn snapshot(state: &EditorState, shell: &Shell, renderer: &Renderer, fps: u32) -> Snapshot {
    let entities = &state.entities;
    let name = |id| entities.name(id).unwrap_or_default().to_owned();
    Snapshot {
        running: true,
        fps,
        hdr: renderer.output().hdr,
        view_size: shell.scene_size.unwrap_or_default(),
        speed_kmh: shell.camera.speed_kmh,
        tool: state.brush.enabled.then_some(state.brush.tool),
        radius_m: state.brush.radius_m,
        strength: state.brush.strength,
        falloff: state.brush.falloff,
        day_minutes: state.map.atmosphere.day_minutes,
        mode: shell.render_mode,
        max_fps: shell.settings.max_fps(),
        can_undo: state.history.can_undo(),
        can_redo: state.history.can_redo(),
        entities: entities
            .ids()
            .into_iter()
            .map(|id| (id, name(id)))
            .collect(),
        selected: scene_panel::selected_entity(state, shell),
        error: shell.entity_ui.notice.clone(),
    }
}
