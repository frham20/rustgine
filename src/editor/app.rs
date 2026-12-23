//! The editor's frame loop, on the thread of the engine.

use super::{
    measure::Measure,
    persist::Persist,
    shell::{Command, Link, Published},
    ui::{
        self, file_menu,
        form::{Event, Ui},
        model_panel, tree_library, view_panel, Shell, Workspace,
    },
    EditorState, MapChange,
};
use crate::{
    biomes::preview,
    camera::Camera,
    fps::pace_frame,
    interface::{Glyphs, Input, Picture, Sketch},
    renderer::{Preview, Renderer},
    scene::Animation,
    terrain::{floor::Floor, trees::Area},
    window::DisplayCheck,
    AppResult,
};
use glam::Vec2;
use std::{
    cell::RefCell,
    path::Path,
    sync::{atomic::Ordering::Relaxed, mpsc::Receiver},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, RECT, WPARAM},
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{GetClientRect, IsIconic},
    },
};

// The first frames still load what the scene needs.
const MIN_CAPTURE_FRAME: u64 = 3;
// A capture is taken by then even if the terrain mesh keeps changing.
const MAX_CAPTURE_FRAME: u64 = 600;
// The vista is drawn again once its settings have stood this long.
const VISTA_PAUSE: Duration = Duration::from_millis(250);
/// The panels are built again this often, and as soon as the user does something in
/// them. The views are drawn at every frame.
const PANELS_PERIOD: Duration = Duration::from_millis(33);
const FPS_PERIOD: Duration = Duration::from_millis(500);
/// Between two looks at the window while it is minimised.
const HIDDEN_PAUSE: Duration = Duration::from_millis(20);

/// What the loop runs for, and who it speaks to.
pub struct Host<'a> {
    pub hwnd: HWND,
    pub link: &'a Link,
    pub commands: &'a Receiver<Command>,
    pub persist: Option<Persist>,
    /// The picture of the view that this run is for, after which it ends.
    pub capture: Option<&'a Path>,
    /// Runs before each frame.
    pub before_frame: &'a mut dyn FnMut(),
}

/// What came from the interface since the last frame.
#[derive(Default)]
struct Inbox {
    events: Vec<Event>,
    close: bool,
}

/// The size of the client area in pixels, unless nothing of it is visible.
unsafe fn visible_size(hwnd: HWND) -> AppResult<Option<[u32; 2]>> {
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect)?;
    let visible = !IsIconic(hwnd).as_bool() && rect.right > 0 && rect.bottom > 0;
    Ok(visible.then_some([rect.right as u32, rect.bottom as u32]))
}

fn receive(
    commands: &Receiver<Command>,
    inbox: &mut Inbox,
    input: &mut Input,
    ui: &Ui,
    shell: &mut Shell,
    persist: &mut Option<Persist>,
) {
    for command in commands.try_iter() {
        match command {
            Command::Input(message, w, l) => input.push(message, WPARAM(w), LPARAM(l)),
            Command::Event(event) => inbox.events.push(event),
            Command::Hold(id) => ui.held.set(id),
            // A drop has to be seen, even if the mouse moves on at once.
            Command::HoldModel(held) => {
                if shell.held_model.is_none_or(|held| !held.dropped) {
                    shell.held_model = held;
                }
            }
            Command::Layouts(layouts) => {
                if let Some(persist) = persist {
                    persist.layouts = layouts;
                }
            }
            Command::Close => inbox.close = true,
        }
    }
}

/// Runs the editor until the interface asks it to close, or until it has saved the
/// capture.
pub unsafe fn run(host: Host, renderer: &mut Renderer) -> AppResult<()> {
    let Host {
        hwnd,
        link,
        commands,
        mut persist,
        capture,
        before_frame,
    } = host;
    // On an HDR screen the marks over the view take the white that Windows gives to
    // SDR content, like the interface around it.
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
    let mut measure = Measure::from_env();
    if let Some(persist) = persist.as_mut() {
        persist.load(hwnd, &mut shell, &mut state, renderer);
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
    if measure.as_ref().is_some_and(Measure::idle) {
        measure = None;
    }
    // Whether the renderer shows the test patch of the biome editor, which takes
    // the place of the map while the Biomes workspace is open.
    let mut on_patch = false;
    let mut side_m = state.map.side_m();
    let mut vista_seen = (state.map.vista, Instant::now());

    let picture = RefCell::new(Picture::default());
    let glyphs = RefCell::new(Glyphs::new());
    let (mut input, ui) = (Input::default(), Ui::default());
    let mut inbox = Inbox::default();
    // How many events the panels were given, and when they were last built.
    let (mut seen_events, mut panels_built) = (0, None::<Instant>);
    let (mut frames, mut counted) = (0u32, Instant::now());
    let mut previous = Instant::now();
    let mut display_check = DisplayCheck::new();
    let mut frame = 0u64;
    // Whether the last frame still changed the terrain mesh, or waited for a model.
    let mut refining = true;
    let result = (|| -> AppResult<()> {
        loop {
            before_frame();
            receive(
                commands,
                &mut inbox,
                &mut input,
                &ui,
                &mut shell,
                &mut persist,
            );
            if std::mem::take(&mut inbox.close) && file_menu::may_discard(hwnd, &mut state) {
                return Ok(());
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
            shell.look = link.take_look();
            let places = link.places();
            shell.view_rect = places.view;
            let ui_started = Instant::now();
            let playing = shell.playing.is_some();
            let due = panels_built.is_none_or(|built| built.elapsed() >= PANELS_PERIOD)
                || *ui.patches.borrow() != places.patches;
            if playing || due {
                // The panels ask for them again if they still show.
                renderer.show_calibration(Vec::new());
            }
            if !playing && (due || !inbox.events.is_empty()) {
                panels_built = Some(now);
                seen_events += inbox.events.len() as u64;
                ui.patches.replace(places.patches);
                ui.begin(std::mem::take(&mut inbox.events));
                ui::panels(&ui, &mut state, &mut shell, renderer);
                link.publish(Published {
                    forms: ui.finish(),
                    workspace: shell.workspace,
                    playing: shell.playing.is_some(),
                    seen: seen_events,
                    layout_resets: shell.layout_resets,
                });
            }
            let mut sketch = Sketch::new(&input, shell.scale, seconds, &picture, &glyphs);
            sketch.typing = link.typing.load(Relaxed);
            sketch.busy = ui.held.get().is_some();
            ui::views(&sketch, &mut state, &mut shell, renderer);
            input.next_frame();
            shell.held_model = shell.held_model.filter(|held| !held.dropped);
            if playing && shell.playing.is_none() {
                link.publish(Published {
                    playing: false,
                    ..(*link.published()).clone()
                });
            }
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
            let shows_preview = shell.view_rect.is_some();
            let previewed = (shell.workspace == Workspace::Models && shows_preview)
                .then(|| state.models.selected())
                .flatten();
            state.models.serve(renderer.models(), &models, previewed);
            if patch_wanted {
                models.clear();
            }
            let preview = match shell.workspace {
                Workspace::Trees if shows_preview => state.tree_editor.preview().map(Preview::Tree),
                Workspace::Models => previewed
                    .and_then(|id| state.model_view.preview(id))
                    .map(Preview::Model),
                _ => None,
            };
            refining = renderer.draw_editor(
                &picture.borrow(),
                &mut glyphs.borrow_mut(),
                view_panel::scene_view(&shell, camera, &lights, &models)
                    .filter(|_| patch_wanted == on_patch),
                preview,
                capture_now.or(shot),
            )?;
            shell.lights_skipped = renderer.lights_skipped();
            if let Some(text) = shell.copy.take() {
                link.copy(text);
            }
            // After the frame, because a file dialog holds this thread.
            file_menu::perform(hwnd, &mut state);
            tree_library::perform(hwnd, &mut state);
            model_panel::perform(hwnd, &mut state);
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
                persist.save(false, hwnd, &mut shell, &mut state, renderer);
            }
            frames += 1;
            let elapsed = counted.elapsed();
            if elapsed >= FPS_PERIOD {
                shell.fps = (f64::from(frames) / elapsed.as_secs_f64()).round() as u32;
                (frames, counted) = (0, Instant::now());
            }
            if capture.is_none() {
                pace_frame(now, shell.settings.max_fps());
            }
            frame += 1;
        }
    })();
    // However the loop ended, the settings of this run are kept.
    if let Some(persist) = persist.as_mut() {
        persist.save(true, hwnd, &mut shell, &mut state, renderer);
    }
    result
}
