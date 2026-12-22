//! The editor's message and frame loop.

use super::{
    persist::Persist,
    ui::{self, file_menu, model_panel, theme, tree_library, view_panel, Shell, Workspace},
    EditorState, MapChange,
};
use crate::{
    biomes::preview,
    camera::Camera,
    fps::pace_frame,
    interface::Interface,
    renderer::{Preview, Renderer},
    scene::Animation,
    terrain::{floor::Floor, trees::Area},
    window::{visible_size, DisplayCheck},
    window_input::WindowInput,
    AppResult,
};
use dear_imgui_rs::ConfigFlags;
use glam::Vec2;
use std::{path::Path, time::Instant};
use windows::{
    core::w,
    Win32::{
        Foundation::HWND,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

// Lets the dock layout and the menu bar's work area settle before a capture.
const MIN_CAPTURE_FRAME: u64 = 3;
// A capture is taken by then even if the terrain mesh keeps changing.
const MAX_CAPTURE_FRAME: u64 = 600;
// The vista is drawn again once its settings have stood this long.
const VISTA_PAUSE: std::time::Duration = std::time::Duration::from_millis(250);

/// Runs the editor until the window closes, or until it has saved `capture`.
pub unsafe fn run(
    hwnd: HWND,
    window: &WindowInput,
    interface: &mut Interface,
    renderer: &mut Renderer,
    capture: Option<&Path>,
) -> AppResult<()> {
    // Docking has to be enabled before the first frame.
    let flags = interface.context.io().config_flags() | ConfigFlags::DOCKING_ENABLE;
    interface.context.io_mut().set_config_flags(flags);
    theme::apply(&mut interface.context);
    SetWindowTextW(hwnd, w!("Rustgine  |  Terrain editor"))?;
    // In the editor the interface receives every input message.
    window.set_interface_open(hwnd, true);
    window.hold_close();
    // On an HDR screen the interface takes the white that Windows gives to SDR
    // content, like the desktop.
    renderer.follow_windows_white(hwnd);
    let mut state = EditorState::new();
    // `RG_BIOME=file.rgbiome` gives the first map that biome.
    if let Some(path) = std::env::var_os("RG_BIOME") {
        match crate::biomes::file::load(Path::new(&path)) {
            Ok(biome) => state.map.biome = biome,
            Err(error) => eprintln!("RG_BIOME: {error}"),
        }
    }
    renderer.load_map(&state.map)?;
    let mut animation = Animation::new(0.0);
    animation.set_day_minutes(f64::from(state.map.atmosphere.day_minutes));
    renderer.set_atmosphere(&state.map.atmosphere);
    // The sky that the renderer and the animation were last given.
    let mut atmosphere_seen = state.map.atmosphere;
    let mut camera = Camera::start(state.map.side_m(), state.map.height_at(glam::Vec2::ZERO));
    camera.speed_kmh = Camera::speed_for(state.map.side_m());
    let mut shell = Shell::new(camera, animation);
    let mut measure = super::measure::Measure::from_env();
    // A capture or a measurement does not depend on what the user chose.
    let mut persist = Persist::open(capture.is_none() && measure.is_none());
    if let Some(persist) = persist.as_mut() {
        persist.load(hwnd, interface, &mut shell, &mut state, renderer);
    }
    // `RG_WORKSPACE=trees`, `biomes` or `models` opens that workspace, which a
    // capture cannot choose from the saved settings.
    if let Ok(name) = std::env::var("RG_WORKSPACE") {
        if name.eq_ignore_ascii_case("trees") {
            shell.workspace = Workspace::Trees;
        } else if name.eq_ignore_ascii_case("biomes") {
            shell.workspace = Workspace::Biomes;
        } else if name.eq_ignore_ascii_case("models") {
            shell.workspace = Workspace::Models;
        }
    }
    if let Some(measure) = measure.as_mut() {
        measure.prepare(hwnd, &mut state, renderer, &mut shell)?;
    }
    if measure.as_ref().is_some_and(super::measure::Measure::idle) {
        measure = None;
    }
    // Whether the renderer shows the test patch of the biome editor, which takes
    // the place of the map while the Biomes workspace is open.
    let mut on_patch = false;
    let mut side_m = state.map.side_m();
    let mut vista_seen = (state.map.vista, Instant::now());

    let mut previous = Instant::now();
    let mut was_playing = false;
    let mut display_check = DisplayCheck::new();
    let mut frame = 0u64;
    // Whether the last frame still changed the terrain mesh, or waited for a model.
    let mut refining = true;
    let result = (|| -> AppResult<()> {
        loop {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return Ok(());
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if window.take_close_request() && file_menu::may_discard(hwnd, &mut state) {
                return Ok(());
            }
            let Some(size) = visible_size(hwnd)? else {
                previous = Instant::now();
                continue;
            };
            let now = Instant::now();
            renderer.refresh(hwnd, size[0], size[1], display_check.due(now))?;
            let seconds = now.duration_since(previous).as_secs_f32();
            previous = now;
            // A capture does not depend on how long its frames took.
            if capture.is_none() {
                shell.animation.advance(f64::from(seconds));
                shell.animation.update_time_of_day(f64::from(seconds));
            }
            if let Some(measure) = measure.as_mut() {
                measure.before(&mut shell, &mut state);
            }
            if std::mem::take(&mut shell.reset_settings) {
                if let Some(persist) = persist.as_mut() {
                    persist.reset(&mut shell, &mut state, renderer);
                }
                shell.reset_layout();
            }
            shell.scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
            shell.window_pixels = size;
            shell.look = window.look_delta();
            let ui_started = Instant::now();
            let overlay = interface.frame(
                &window.interface,
                [size[0] as f32, size[1] as f32, shell.scale],
                seconds,
                renderer,
                |ui, renderer| ui::draw(ui, &mut state, &mut shell, renderer),
            );
            // The sky of the map goes to the renderer and the clock when it changes
            // (an edit, New, Open), and the clock that runs goes back into the map
            // so that a save keeps it.
            if state.map.atmosphere != atmosphere_seen {
                renderer.set_atmosphere(&state.map.atmosphere);
                shell
                    .animation
                    .set_day_minutes(f64::from(state.map.atmosphere.day_minutes));
                atmosphere_seen = state.map.atmosphere;
            }
            let minutes = shell.animation.day_minutes() as f32;
            if minutes != state.map.atmosphere.day_minutes {
                state.map.atmosphere.day_minutes = minutes;
                atmosphere_seen.day_minutes = minutes;
            }
            if let Some(measure) = measure.as_mut() {
                measure.ui_ms = ui_started.elapsed().as_secs_f64() * 1000.0;
            }
            // After the keys and the brush of this frame, so that the ground that
            // rises under the camera lifts it before it is drawn.
            if on_patch {
                state.biomes.keep_camera_above_ground();
            } else {
                shell.camera.keep_above(&Floor::new(&state.map));
            }
            let playing = shell.playing.is_some();
            if playing {
                // The mouse is the camera's, from the first frame of the game.
                window.begin_play_look(hwnd);
            } else if shell.view_input.flying {
                window.begin_look(hwnd);
            } else {
                window.end_look();
            }
            window.set_ui_cursor(shell.cursor);
            let capture_now = capture.filter(|_| {
                measure.is_none()
                    && frame >= MIN_CAPTURE_FRAME
                    && (!refining || frame >= MAX_CAPTURE_FRAME)
            });
            let shot = measure.as_ref().and_then(|measure| measure.fly_shot());
            // The workspace changes the scene between frames: until it has, the
            // view that its panel asks for would draw the other scene.
            let patch_wanted = shell.workspace == Workspace::Biomes;
            let seen = shell.view_camera(&state.entities);
            let camera = if patch_wanted {
                &state.biomes.camera
            } else {
                &seen
            };
            // The patch of the biome editor has no entities.
            let lights = if patch_wanted {
                Vec::new()
            } else {
                view_panel::scene_lights(&state.entities)
            };
            let mut models = view_panel::scene_models(&state.entities);
            models.extend(shell.dropping);
            let previewed = (shell.workspace == Workspace::Models && shell.panels.model_preview)
                .then(|| state.models.selected())
                .flatten();
            state.models.serve(renderer.models(), &models, previewed);
            if patch_wanted {
                models.clear();
            }
            let preview = match shell.workspace {
                Workspace::Trees if shell.panels.tree_preview => {
                    state.tree_editor.preview().map(Preview::Tree)
                }
                Workspace::Models => previewed
                    .and_then(|id| state.model_view.preview(id))
                    .map(Preview::Model),
                _ => None,
            };
            refining = renderer.draw_editor(
                overlay,
                view_panel::scene_view(&shell, camera, &lights, &models)
                    .filter(|_| patch_wanted == on_patch),
                preview,
                capture_now.or(shot),
            )?;
            shell.lights_skipped = renderer.lights_skipped();
            // Outside the frame, because a file dialog runs its own message loop.
            if let Some(text) = shell.copy.take() {
                interface.context.set_clipboard_text(text);
            }
            file_menu::perform(hwnd, &mut state);
            tree_library::perform(hwnd, &mut state);
            model_panel::perform(hwnd, &mut state);
            if playing != was_playing {
                was_playing = playing;
                if let Some(persist) = persist.as_mut() {
                    // The layout of the panels as the frame that started the game
                    // drew them; the game itself shows none.
                    let layout = playing.then(|| {
                        let mut layout = String::new();
                        interface.context.save_ini_settings(&mut layout);
                        layout
                    });
                    persist.hold_layout(layout);
                }
            }
            let update_started = Instant::now();
            if patch_wanted != on_patch {
                on_patch = patch_wanted;
                if on_patch {
                    renderer.load_map(state.biomes.enter(&state.map))?;
                } else {
                    state.biomes.leave();
                    // The map changed meanwhile as a whole, or not at all.
                    state.change = MapChange::Replaced;
                    state.tree_change = None;
                }
            }
            if on_patch {
                if let Some(trees) = state.biomes.forest_change() {
                    renderer
                        .update_trees(trees, Area::around(Vec2::ZERO, preview::FOREST_RADIUS_M))?;
                }
                renderer.update_biome(&state.biomes.edited)?;
            } else {
                match std::mem::take(&mut state.change) {
                    MapChange::None => {}
                    MapChange::Region(rect) => renderer.update_map_region(&state.map, rect)?,
                    MapChange::Replaced => {
                        renderer.load_map(&state.map)?;
                        // The camera only moves for a map of another size.
                        if state.map.side_m() != side_m {
                            side_m = state.map.side_m();
                            shell.frame_map(&state);
                        }
                    }
                }
                // What lies beyond the edge follows its settings once they stop
                // moving.
                if state.map.vista != vista_seen.0 {
                    vista_seen = (state.map.vista, Instant::now());
                } else if vista_seen.1.elapsed() >= VISTA_PAUSE {
                    renderer.update_vista(state.map.vista)?;
                }
                if let Some(area) = state.tree_change.take() {
                    renderer.update_trees(&state.map.trees, area)?;
                }
                renderer.update_biome(&state.map.biome)?;
            }
            // The scenery follows an edit after a pause, and a capture waits for it.
            let update_ms = update_started.elapsed().as_secs_f64() * 1000.0;
            let settle_started = Instant::now();
            refining |= renderer.settle_map()?;
            let settle_ms = settle_started.elapsed().as_secs_f64() * 1000.0;
            if let Some(running) = measure.as_mut() {
                let wall_ms = now.elapsed().as_secs_f64() * 1000.0;
                if running.after(renderer, refining, update_ms, settle_ms, wall_ms) {
                    // With a capture, the picture of the map as the phases left it
                    // follows, once it stops changing.
                    if capture.is_none() {
                        return Ok(());
                    }
                    measure = None;
                    frame = 0;
                    refining = true;
                }
                frame += 1;
                continue;
            }
            if capture_now.is_some() {
                if refining {
                    eprintln!("The scene was still changing after {frame} frames.");
                }
                return Ok(());
            }
            if let Some(persist) = persist.as_mut() {
                persist.save(false, hwnd, interface, &mut shell, &mut state, renderer);
            }
            if capture.is_none() {
                pace_frame(now, shell.settings.max_fps());
            }
            frame += 1;
        }
    })();
    // However the loop ended, the settings of this run are kept.
    if let Some(persist) = persist.as_mut() {
        persist.save(true, hwnd, interface, &mut shell, &mut state, renderer);
    }
    result
}
