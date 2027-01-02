//! The editor's frame loop, on the thread of the engine. It draws the main window and that
//! of the Asset Library and of the Tree Editor, while they are open.

use super::{
    effect_playback::EffectStep,
    map_text,
    material_library::PREVIEW_SPHERE,
    mcp::{Context, Mcp},
    measure::Measure,
    persist::Persist,
    shell::{Command, Link, OpenedWindow, Places, Published},
    ui::{
        self, effect_panel, file_menu,
        form::{Event, Ui},
        library, material_panel, model_panel, texture_panel, tree_panel, view_panel, Shell, Side,
        Workspace,
    },
    EditorState, MapChange,
};
use crate::{
    atmosphere::Atmosphere,
    biomes::preview,
    camera::Camera,
    ecs::id::MaterialId,
    fps::pace_frame,
    interface::{Glyphs, Input, Picture, Sketch},
    profiler::{
        self,
        heap::{self, Tag},
        memory,
    },
    renderer::{EditorFrame, ModelPreview, Preview, Renderer, SceneView},
    scene::Animation,
    terrain::{floor::Floor, trees::Area, vista::VistaParams},
    textures,
    window::DisplayCheck,
    AppResult,
};
use glam::Vec2;
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::HashMap,
    mem::size_of,
    path::Path,
    sync::{atomic::Ordering::Relaxed, mpsc::Receiver, Arc},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, RECT, WPARAM},
    System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
        Threading::GetCurrentProcess,
    },
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{GetClientRect, IsIconic},
    },
};

// The first frames still load what the scene needs.
const MIN_CAPTURE_FRAME: u64 = 3;
// A capture is taken by then even if the scene keeps changing. A debug build takes seconds
// to load a model or to grow the trees of a biome.
const MAX_CAPTURE_WAIT: Duration = Duration::from_secs(30);
// The vista is drawn again once its settings have stood this long.
const VISTA_PAUSE: Duration = Duration::from_millis(250);
/// The panels are built again this often, and as soon as the user does something in
/// them. The views are drawn at every frame.
const PANELS_PERIOD: Duration = Duration::from_millis(33);
const FPS_PERIOD: Duration = Duration::from_millis(500);
/// Between two samples of the memory for the profiler.
const MEMORY_PERIOD: Duration = Duration::from_secs(1);
/// Between two looks at the window while it is minimised.
const HIDDEN_PAUSE: Duration = Duration::from_millis(20);
// The main window is shown once its view has been drawn for this long, which lets the
// interface settle around it, and the scene has stopped changing.
const READY_PAUSE: Duration = Duration::from_millis(250);
// It is shown by then even if the scene keeps changing.
const MAX_READY_WAIT: Duration = Duration::from_secs(15);

/// The title of the main window: the map that is open, then the branch and the commit that
/// the program was built from.
fn window_title(map: Option<&Path>) -> String {
    let map = map.map_or(
        Cow::Borrowed("Untitled map"),
        |path| match crate::content::name_of(path, map_text::SUFFIX) {
            Some(name) => Cow::Borrowed(name),
            None => path.file_name().unwrap_or_default().to_string_lossy(),
        },
    );
    let (branch, revision) = (env!("GIT_BRANCH"), env!("GIT_REVISION"));
    format!("Rustgine  |  {map}  |  {branch} @ {revision}")
}

/// What the loop runs for, and who it speaks to.
pub struct Host<'a> {
    pub hwnd: HWND,
    pub link: Arc<Link>,
    pub commands: Receiver<Command>,
    pub persist: Option<Persist>,
    /// The picture of the view that this run is for, after which it ends.
    pub capture: Option<&'a Path>,
    /// Runs before each frame.
    pub before_frame: &'a mut dyn FnMut(),
}

/// A window, and what came from its interface since the last frame.
struct Screen {
    hwnd: HWND,
    link: Arc<Link>,
    commands: Receiver<Command>,
    input: Input,
    ui: Ui,
    events: Vec<Event>,
    /// How many events the panels were given, and when they were last built.
    seen: u64,
    built: Option<Instant>,
    /// What goes over its view.
    picture: RefCell<Picture>,
    display_check: DisplayCheck,
}

/// Keeps what the process holds now, for the history of the profiler.
unsafe fn sample_memory(renderer: &Renderer) {
    let (video, budget) = renderer.video_memory().unwrap_or((0, 0));
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let read = GetProcessMemoryInfo(
        GetCurrentProcess(),
        std::ptr::from_mut(&mut counters).cast(),
        size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
    );
    let process = match read {
        Ok(()) => counters.PrivateUsage as u64,
        Err(_) => 0,
    };
    memory::sample(video, budget, process);
}

/// What the history of the memory marks when it changes: the map that is open, how many
/// were generated, and the size of the shadows.
#[derive(PartialEq)]
struct Marked {
    path: Option<std::path::PathBuf>,
    generated: u32,
    shadow_size: u32,
}

impl Marked {
    fn now(state: &EditorState, renderer: &Renderer) -> Self {
        Self {
            path: state.path.clone(),
            generated: ui::generator_panel::installed(state),
            shadow_size: renderer.shadow_size(),
        }
    }

    /// Adds the marks of what changed since `before`.
    fn mark(&self, before: &Self) {
        if self.path != before.path {
            let name = self.path.as_deref().and_then(Path::file_name);
            let name = name.map_or("an untitled map".into(), |name| name.to_string_lossy());
            memory::mark(format!("Opened {name}"));
        }
        if self.generated != before.generated {
            memory::mark("Generated a map");
        }
        if self.shadow_size != before.shadow_size {
            memory::mark(format!("Shadows of {}", self.shadow_size));
        }
    }
}

/// What the windows ask of the loop.
#[derive(Default)]
struct Asked {
    close: bool,
    /// The windows that the interface opened.
    opened: Vec<OpenedWindow>,
}

impl Screen {
    fn new(hwnd: HWND, link: Arc<Link>, commands: Receiver<Command>) -> Self {
        Self {
            hwnd,
            link,
            commands,
            input: Input::default(),
            ui: Ui::default(),
            events: Vec::new(),
            seen: 0,
            built: None,
            picture: RefCell::default(),
            display_check: DisplayCheck::new(),
        }
    }

    fn receive(&mut self, shell: &mut Shell, persist: &mut Option<Persist>) -> Asked {
        let mut asked = Asked::default();
        for command in self.commands.try_iter() {
            match command {
                Command::Input(message, w, l) => self.input.push(message, WPARAM(w), LPARAM(l)),
                Command::Event(event) => self.events.push(event),
                Command::Hold(id) => self.ui.held.set(id),
                // A drop has to be seen, even if the mouse moves on at once.
                Command::HoldAsset(held) => {
                    if shell.held.as_ref().is_none_or(|held| !held.dropped) {
                        shell.held = held;
                    }
                }
                Command::OpenWindow(opened) => asked.opened.push(opened),
                Command::Layouts(layouts) => {
                    if let Some(persist) = persist {
                        persist.layouts = layouts;
                    }
                }
                Command::Close => asked.close = true,
            }
        }
        asked
    }

    unsafe fn scale(&self) -> f32 {
        GetDpiForWindow(self.hwnd).max(96) as f32 / 96.0
    }

    /// Whether it is time to build the panels again, even if nothing happened in them.
    fn is_due(&self, places: &Places) -> bool {
        self.built
            .is_none_or(|built| built.elapsed() >= PANELS_PERIOD)
            || *self.ui.patches.borrow() != places.patches
    }

    /// Builds the panels, with what happened in them. Returns what to publish of them.
    fn build(&mut self, places: Places, panels: impl FnOnce(&Ui)) -> Published {
        self.built = Some(Instant::now());
        self.seen += self.events.len() as u64;
        self.ui.patches.replace(places.patches);
        self.ui.begin(std::mem::take(&mut self.events));
        panels(&self.ui);
        Published {
            forms: self.ui.finish(),
            seen: self.seen,
            ..Default::default()
        }
    }

    /// The drawing over the view for the next frame.
    fn sketch<'a>(&'a self, scale: f32, seconds: f32, glyphs: &'a RefCell<Glyphs>) -> Sketch<'a> {
        let mut sketch = Sketch::new(&self.input, scale, seconds, &self.picture, glyphs);
        sketch.typing = self.link.typing.load(Relaxed);
        sketch.busy = self.ui.held.get().is_some();
        sketch
    }
}

/// The windows of the editor, of which those beside the scene may be closed.
fn handles(main: HWND, sides: &[Option<Screen>; 2]) -> [Option<HWND>; 3] {
    let [library, trees] = sides
        .each_ref()
        .map(|open| open.as_ref().map(|open| open.hwnd));
    [Some(main), library, trees]
}

/// The size of the client area in pixels, unless nothing of it is visible.
unsafe fn visible_size(hwnd: HWND) -> AppResult<Option<[u32; 2]>> {
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect)?;
    let visible = !IsIconic(hwnd).as_bool() && rect.right > 0 && rect.bottom > 0;
    Ok(visible.then_some([rect.right as u32, rect.bottom as u32]))
}

/// Has the renderer draw in a window beside that of the scene too.
unsafe fn open_window(opened: OpenedWindow, renderer: &mut Renderer) -> AppResult<Screen> {
    let OpenedWindow {
        side,
        hwnd,
        link,
        commands,
    } = opened;
    let size = visible_size(hwnd)?.unwrap_or([1, 1]);
    if let Err(error) = renderer.open_side(side as usize, hwnd, size) {
        link.finish();
        return Err(error.into());
    }
    Ok(Screen::new(hwnd, link, commands))
}

/// What the renderer was last given of the map of the scene, for it to follow the edits.
struct Follow {
    atmosphere: Atmosphere,
    side_m: f32,
    /// The settings of the vista, and since when they have stood.
    vista: (VistaParams, Instant),
    /// What each material that the bark of a tree has worn looked like when it was last
    /// seen.
    bark: HashMap<MaterialId, u64>,
}

impl Follow {
    /// `atmosphere` is the sky that the renderer has.
    fn new(state: &EditorState, atmosphere: Atmosphere) -> Self {
        Self {
            atmosphere,
            side_m: state.map.side_m(),
            vista: (state.map.vista, Instant::now()),
            bark: HashMap::new(),
        }
    }

    /// Whether a material that the bark of the tree editor's tree wears looks different
    /// since the last frame.
    fn bark_changed(&mut self, state: &EditorState) -> bool {
        let files = state.textures.files();
        let look = |id| state.materials.look(id, files);
        let mut changed = false;
        for (&id, seen) in &mut self.bark {
            let now = look(id);
            changed |= *seen != now;
            *seen = now;
        }
        let worn = state.tree_editor.params.materials();
        for id in worn.into_iter().flatten() {
            self.bark.entry(id).or_insert_with(|| look(id));
        }
        changed
    }

    /// Gives the sky of the map to the renderer when it changes (an edit, New, Open).
    fn sky(&mut self, state: &EditorState, renderer: &mut Renderer) {
        if state.map.atmosphere != self.atmosphere {
            renderer.set_atmosphere(&state.map.atmosphere);
            self.atmosphere = state.map.atmosphere;
        }
    }

    /// Gives it what else changed in the map.
    unsafe fn edits(
        &mut self,
        state: &mut EditorState,
        shell: &mut Shell,
        renderer: &mut Renderer,
    ) -> AppResult<()> {
        if self.bark_changed(state) {
            state.tree_editor.bark_stamp += 1;
        }
        match std::mem::take(&mut state.change) {
            MapChange::None => {}
            MapChange::Region(rect) => renderer.map().update_map_region(&state.map, rect)?,
            MapChange::Replaced => {
                // It comes with its paint.
                state.paint_change = None;
                renderer.map().load_map(&state.map)?;
                // The camera only moves for a map of another size.
                if state.map.side_m() != self.side_m {
                    self.side_m = state.map.side_m();
                    shell.frame_map(state);
                }
            }
        }
        renderer.map().update_rivers(state.map.courses.shape());
        renderer.map().update_roads(state.map.roads.shape())?;
        renderer.map().update_ground(&state.map.ground)?;
        if let Some(rect) = state.paint_change.take() {
            renderer.map().update_paint(&state.map.paint, rect)?;
        }
        // What lies beyond the edge follows its settings once they stop moving.
        if state.map.vista != self.vista.0 {
            self.vista = (state.map.vista, Instant::now());
        } else if self.vista.1.elapsed() >= VISTA_PAUSE {
            renderer.map().update_vista(state.map.vista)?;
        }
        if let Some(area) = state.tree_change.take() {
            renderer.map().update_trees(&state.map.trees, area)?;
        }
        Ok(())
    }
}

/// What `RG_WORKSPACE` asks to see: `trees`, `biomes`, `models`, `materials`,
/// `textures` or `effects`, with the name of an asset after a slash, or else the first one of the kind.
fn asked_workspace() -> Option<(Workspace, Option<String>)> {
    let asked = std::env::var("RG_WORKSPACE").ok()?;
    let (kind, name) = match asked.split_once('/') {
        Some((kind, name)) => (kind, Some(name.to_owned())),
        None => (asked.as_str(), None),
    };
    let kinds = [
        Workspace::Trees,
        Workspace::Biomes,
        Workspace::Models,
        Workspace::Materials,
        Workspace::Textures,
        Workspace::Effects,
    ];
    let workspace = kinds
        .into_iter()
        .find(|workspace| workspace.name().eq_ignore_ascii_case(kind))?;
    Some((workspace, name))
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
    renderer.follow_windows_white()?;
    let mut state = EditorState::new();
    // `RG_BIOME=file.biome.toml` gives the first map that biome.
    if let Some(path) = std::env::var_os("RG_BIOME") {
        match crate::biomes::file::load(Path::new(&path)) {
            Ok(biome) => state.map.ground.wear_on_base(biome),
            Err(error) => eprintln!("RG_BIOME: {error}"),
        }
    }
    renderer.map().load_map(&state.map)?;
    // The settings and the measurements that are read below can change it.
    let first_sky = state.map.atmosphere;
    renderer.set_atmosphere(&first_sky);
    let mut camera = Camera::start(state.map.side_m(), state.map.height_at(glam::Vec2::ZERO));
    camera.speed_kmh = Camera::speed_for(state.map.side_m());
    let mut shell = Shell::new(camera, Animation::new(0.0));
    let mut measure = Measure::from_env();
    if let Some(persist) = persist.as_mut() {
        persist.load(hwnd, &mut shell, &mut state, renderer);
    }
    // A capture has one window, which shows that of the asset in place of the scene.
    let mut alone = None;
    if let Some((workspace, name)) = asked_workspace() {
        let side = Side::of(workspace);
        shell.side_mut(side).workspace = workspace;
        let mut assets = state.assets(workspace).into_iter();
        let asset = assets.find(|asset| {
            let wanted = name.as_ref();
            wanted.is_none_or(|name| state.asset_name(asset).eq_ignore_ascii_case(name))
        });
        alone = capture.is_some().then_some(side);
        match asset {
            Some(asset) => shell.show_asset(&mut state, asset),
            None => shell.side_mut(side).show(),
        }
    }
    if let Some(measure) = measure.as_mut() {
        measure.prepare(hwnd, &mut state, renderer, &mut shell)?;
    }
    if measure.as_ref().is_some_and(Measure::idle) {
        measure = None;
    }
    // The kind of asset that the renderer has its test patch for, if it has it.
    let mut on_patch: Option<Workspace> = None;
    let mut follow = Follow::new(&state, first_sky);
    // A run that takes a picture or measures is not one that its user can see.
    let mut mcp = Mcp::new(persist.is_some() && capture.is_none() && measure.is_none());

    let mut screen = Screen::new(hwnd, link.clone(), commands);
    // The windows beside that of the scene, by `Side`.
    let mut sides: [Option<Screen>; 2] = [None, None];
    // Those of the main window and of the others, which may have another scale.
    let glyphs = [(); 3].map(|()| RefCell::new(Glyphs::new()));
    let (mut frames, mut counted) = (0u32, Instant::now());
    let mut previous = Instant::now();
    let mut frame = 0u64;
    // What the entities give to each frame, kept from one to the next for its room.
    let (mut lights, mut models) = (Vec::new(), Vec::new());
    // Since when a capture waits for the scene to stop changing.
    let mut waited = Instant::now();
    // Whether the last frame still changed the terrain mesh, or waited for a model.
    let mut refining = true;
    // What the splash screen waits for: since when the loop runs, and draws the view.
    let (started, mut drawn) = (Instant::now(), None);
    let (mut sampled, mut marked) = (None, Marked::now(&state, renderer));
    let result = (|| -> AppResult<()> {
        loop {
            before_frame();
            profiler::next_frame();
            let commands = profiler::zone("Windows and input");
            let asked = screen.receive(&mut shell, &mut persist);
            if asked.close && shell.playing.is_some() {
                // What is saved now is the scene, not the game.
                ui::play::stop(&mut state, &mut shell);
            }
            if asked.close
                && file_menu::may_discard(hwnd, &mut state)
                && library::may_discard(hwnd, &mut state)
            {
                return Ok(());
            }
            for opened in asked.opened {
                let side = opened.side;
                if let Some(persist) = &persist {
                    persist.restore_side(side, opened.hwnd);
                }
                match open_window(opened, renderer) {
                    Ok(screen) => sides[side as usize] = Some(screen),
                    Err(error) => {
                        let message = format!("The {} could not open.\n\n{error}", side.name());
                        state.files.report(message);
                    }
                }
            }
            for side in Side::ALL {
                let open = &mut sides[side as usize];
                let closing = (open.as_mut())
                    .is_some_and(|open| open.receive(&mut shell, &mut persist).close);
                if !closing {
                    continue;
                }
                // The edits stay, with the marks of what is not saved.
                if let Some(persist) = persist.as_mut() {
                    let windows = handles(hwnd, &sides);
                    persist.save(true, windows, &mut shell, &mut state, renderer);
                }
                renderer.close_side(side as usize)?;
                if let Some(open) = sides[side as usize].take() {
                    open.link.finish();
                }
                shell.side_mut(side).pane = Default::default();
            }
            let size = visible_size(hwnd)?;
            let mut side_sizes = [None; 2];
            for (side_size, open) in side_sizes.iter_mut().zip(&sides) {
                if let Some(open) = open {
                    *side_size = visible_size(open.hwnd)?;
                }
            }
            if size.is_none() && side_sizes.iter().all(Option::is_none) {
                mcp.serve(Context {
                    state: &mut state,
                    shell: &mut shell,
                    renderer,
                });
                let context = Context {
                    state: &mut state,
                    shell: &mut shell,
                    renderer,
                };
                mcp.watch(context, false, false);
                // The taskbar still shows the title, and a client of MCP can open a map.
                link.publish(Published {
                    title: window_title(state.path.as_deref()),
                    ..(*link.published()).clone()
                });
                // There is nothing to draw, and so nothing to wait for.
                link.set_ready();
                // Nothing is drawn: there is no frame to tell of.
                profiler::skip_frame();
                std::thread::sleep(HIDDEN_PAUSE);
                previous = Instant::now();
                continue;
            }
            let now = Instant::now();
            if let Some(size) = size {
                renderer.refresh(size, screen.display_check.due(now))?;
            }
            for side in Side::ALL {
                let at = side as usize;
                if let (Some(size), Some(open)) = (side_sizes[at], &mut sides[at]) {
                    renderer.refresh_side(at, size, open.display_check.due(now))?;
                }
            }
            drop(commands);
            let seconds = now.duration_since(previous).as_secs_f32();
            previous = now;
            // A capture does not depend on how long its frames took.
            if capture.is_none() {
                shell.animation.advance(f64::from(seconds));
            }
            if state.watch.changed() {
                state.reload_content();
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
            let ui_started = Instant::now();
            let panels = profiler::zone("Panels");
            let interface = heap::tagged(Tag::Interface);
            let playing = shell.playing.is_some();
            let places = screen.link.places();
            shell.pane.scale = screen.scale();
            shell.pane.look = screen.link.take_look();
            shell.pane.rect = places.view.filter(|_| size.is_some());
            let due = screen.is_due(&places);
            if due {
                // The panels ask for them again if they still show.
                renderer.show_calibration(Vec::new());
            }
            if due || !screen.events.is_empty() {
                let published = screen.build(places, |ui| {
                    ui::panels(ui, &mut state, &mut shell, renderer);
                });
                link.publish(Published {
                    title: window_title(state.path.as_deref()),
                    playing: shell.playing.is_some(),
                    camera_mode: shell.camera_mode,
                    layout_resets: shell.layout_resets,
                    side_requests: Side::ALL.map(|side| shell.side(side).requests),
                    profiler_requests: shell.profiler_requests,
                    ..published
                });
            }
            for side in Side::ALL {
                let at = side as usize;
                let Some(open) = &mut sides[at] else {
                    shell.side_mut(side).pane.rect = None;
                    continue;
                };
                let places = open.link.places();
                let pane = &mut shell.side_mut(side).pane;
                pane.scale = open.scale();
                pane.look = open.link.take_look();
                pane.rect = places.view.filter(|_| side_sizes[at].is_some());
                if open.is_due(&places) || !open.events.is_empty() {
                    let published = open.build(places, |ui| {
                        library::panels(ui, &mut state, &mut shell, side);
                    });
                    open.link.publish(Published {
                        workspace: shell.side(side).workspace,
                        layout_resets: shell.side(side).layout_resets,
                        ..published
                    });
                }
            }
            drop((panels, interface));
            let tools = profiler::zone("Views and tools");
            if let Some(side) = alone {
                let (scale, rect) = (shell.pane.scale, shell.pane.rect);
                let pane = &mut shell.side_mut(side).pane;
                (pane.scale, pane.rect) = (scale, rect);
            } else {
                let sketch = screen.sketch(shell.pane.scale, seconds, &glyphs[0]);
                ui::views(&sketch, &mut state, &mut shell, renderer);
            }
            let shows = Side::ALL.map(|side| alone == Some(side) || sides[side as usize].is_some());
            for side in Side::ALL.into_iter().filter(|&side| shows[side as usize]) {
                let (screen, glyphs) = match &sides[side as usize] {
                    Some(open) => (open, &glyphs[1 + side as usize]),
                    None => (&screen, &glyphs[0]),
                };
                let window = shell.side_mut(side);
                let sketch = screen.sketch(window.pane.scale, seconds, glyphs);
                let ready = on_patch == Some(window.workspace);
                library::views(&sketch, &mut state, window, renderer, ready);
            }
            screen.input.next_frame();
            for open in sides.iter_mut().flatten() {
                open.input.next_frame();
            }
            shell.held = shell.held.take().filter(|held| !held.dropped);
            if playing && shell.playing.is_none() {
                link.publish(Published {
                    playing: false,
                    ..(*link.published()).clone()
                });
            }
            follow.sky(&state, renderer);
            if let Some(measure) = measure.as_mut() {
                measure.ui_ms = ui_started.elapsed().as_secs_f64() * 1000.0;
            }
            drop(tools);
            let scene = profiler::zone("Models and assets");
            // After the keys and the brush of this frame, so that the ground that
            // rises under the camera lifts it before it is drawn.
            shell.camera.keep_above(&Floor::new(&state.map));
            state.biomes.keep_camera_above_ground();
            state.effect_view.keep_camera_above_ground();
            let capture_now = capture.filter(|_| {
                measure.is_none()
                    && frame >= MIN_CAPTURE_FRAME
                    && (!refining || waited.elapsed() >= MAX_CAPTURE_WAIT)
            });
            let shot = measure.as_ref().and_then(|measure| measure.fly_shot());
            let camera = shell.view_camera(&state.entities);
            view_panel::scene_lights(&state.entities, &mut lights);
            // Taken, so that a frame without a step of the game does not set them off
            // again.
            let blasts = (shell.playing.as_mut())
                .map(|game| std::mem::take(&mut game.shown.blasts))
                .unwrap_or_default();
            // What the logics of the game show, in place of some of the models of the
            // entities.
            let shown = shell.playing.as_ref().map(|game| &game.shown);
            view_panel::scene_models(
                &state.entities,
                shown.map_or(&[], |shown| &shown.hidden),
                |id| {
                    let game = shell.playing.as_ref();
                    game.is_some_and(|game| game.moves(&state.entities, id))
                },
                &mut models,
            );
            // A capture does not depend on how long its frames took.
            let effect_seconds = if capture.is_some() {
                1.0 / 60.0
            } else {
                seconds.min(0.1)
            };
            shell.effects.gather(
                &state.entities,
                &state.effects,
                shown.map_or(&[], |shown| &shown.hidden),
                EffectStep {
                    playing: shell.playing.is_some(),
                    seconds: effect_seconds,
                    wind: state.map.atmosphere.ground_wind(),
                    textures: state.textures.files().clone(),
                },
            );
            if let Some(shown) = shown {
                shell
                    .effects
                    .gather_logics(&state.effects, &shown.effects, blasts, &shown.fields);
            }
            // The effect of the biome that the camera is over.
            let ground = &state.map.ground;
            let under = Vec2::new(camera.eye.x, camera.eye.z);
            let biome = ground.layer_at(&state.map, under).biome;
            let ambiance = biome
                .and_then(|at| ground.biomes.get(usize::from(at)))
                .and_then(|biome| biome.as_ref()?.ambiance);
            shell
                .effects
                .gather_ambiance(&state.effects, ambiance, camera.eye);
            if on_patch == Some(Workspace::Effects) {
                let textures = state.textures.files().clone();
                state
                    .effect_view
                    .gather(&state.effects, effect_seconds, textures);
            }
            // Their light goes with the particles, which the settings can turn off.
            if renderer.effects().particles {
                lights.extend_from_slice(shell.effects.lights());
            }
            models.extend(shell.dropping.clone());
            models.extend(shown.iter().flat_map(|shown| shown.models.iter().cloned()));
            let kind = shell.library.workspace;
            let shows_library = shows[Side::Library as usize];
            let shows_preview = shows_library && shell.library.pane.rect.is_some();
            let previewed = (kind == Workspace::Models && shows_preview)
                .then(|| state.models.selected())
                .flatten();
            let (of_map, of_patch) = renderer.models_of_worlds();
            // Only the patch of a biome has models and grass to draw.
            let mut of_patch = of_patch.filter(|_| on_patch == Some(Workspace::Biomes));
            state.models.serve(
                of_map,
                of_patch
                    .as_deref_mut()
                    .map(|of_patch| (of_patch, &state.biomes.edited)),
                &models,
                &state.map.ground,
                previewed,
            );
            // The material that the preview shows on its sphere.
            let worn = (kind == Workspace::Materials && shows_preview)
                .then(|| state.materials.selected())
                .flatten();
            state.materials.serve(
                of_map,
                of_patch.map(|of_patch| (of_patch, &state.biomes.edited.grass)),
                &state.map.ground,
                worn,
                &state.textures,
            );
            // The texture that the preview shows, which only the scene's side draws.
            let looked_at = (kind == Workspace::Textures && shows_preview)
                .then(|| state.textures.selected())
                .flatten();
            of_map.show_texture(looked_at);
            let preview = match kind {
                Workspace::Models => previewed
                    .and_then(|id| state.model_view.preview(id))
                    .map(Preview::Model),
                Workspace::Materials => worn.and_then(|id| {
                    let sphere = state.material_view.preview(*PREVIEW_SPHERE)?;
                    Some(Preview::Model(ModelPreview {
                        wears: Some(id),
                        ..sphere
                    }))
                }),
                Workspace::Textures => looked_at.and_then(|_| {
                    let normals = matches!(
                        state.textures.texture(),
                        Some(Ok(texture)) if texture.kind == textures::Kind::Normal
                    );
                    state.texture_view.preview(normals).map(Preview::Texture)
                }),
                _ => None,
            };
            let particles = renderer.effects().particles;
            let played = state.effect_view.playback();
            let of_effect = (kind == Workspace::Effects).then(|| played.frame());
            let patch_camera = match of_effect {
                Some(_) => &state.effect_view.camera,
                None => &state.biomes.camera,
            };
            // The light of the effect goes with its particles, as in the scene.
            let patch_lights = match of_effect {
                Some(_) if particles => played.lights(),
                _ => &[],
            };
            let patch = library::patch_view(&shell.library, patch_camera, shell.animation)
                .map(|view| SceneView {
                    lights: patch_lights,
                    effects: of_effect.unwrap_or_default(),
                    ..view
                })
                .filter(|_| shows_library && on_patch == Some(kind));
            // The tree of the Tree Editor, which has a window of its own.
            let shows_tree = shows[Side::Trees as usize] && shell.tree_editor.pane.rect.is_some();
            let tree = (shows_tree.then(|| state.tree_editor.preview())).flatten();
            let main_picture = size.map(|_| screen.picture.borrow());
            let side_pictures = Side::ALL.map(|side| {
                let at = side as usize;
                let open = sides[at].as_ref().filter(|_| side_sizes[at].is_some());
                open.map(|open| open.picture.borrow())
            });
            let [main_glyphs, library_glyphs, tree_glyphs] = &glyphs;
            drop(scene);
            let drawing = profiler::zone("Draw");
            let renderer_tag = heap::tagged(Tag::Renderer);
            refining = renderer.draw_editor(
                EditorFrame {
                    main: main_picture.as_deref(),
                    sides: [side_pictures[0].as_deref(), side_pictures[1].as_deref()],
                    view: view_panel::scene_view(&shell, &camera, &lights, &models),
                    patch,
                    preview,
                    tree,
                    capture: capture_now.or(shot),
                },
                [
                    &mut main_glyphs.borrow_mut(),
                    &mut library_glyphs.borrow_mut(),
                    &mut tree_glyphs.borrow_mut(),
                ],
            )?;
            drop((main_picture, side_pictures));
            drop((drawing, renderer_tag));
            let files = profiler::zone("Files, imports and MCP requests");
            shell.lights_skipped = renderer.lights_skipped();
            if let Some(text) = shell.copy.take() {
                link.copy(text);
            }
            // After the frame, because a file dialog holds this thread.
            file_menu::perform(hwnd, &mut state);
            // Before the panels, which would take in an import that a client waits for.
            mcp.serve(Context {
                state: &mut state,
                shell: &mut shell,
                renderer,
            });
            let [owner, tree_owner] =
                Side::ALL.map(|side| sides[side as usize].as_ref().map_or(hwnd, |open| open.hwnd));
            if let Err(error) = tree_panel::perform(tree_owner, &mut state) {
                if sides[Side::Trees as usize].is_some() {
                    shell.tree_editor.error = Some(error);
                } else {
                    state.files.report(error);
                }
            }
            let failed = model_panel::perform(owner, &mut state)
                .and(material_panel::perform(owner, &mut state))
                .and(texture_panel::perform(owner, &mut state))
                .and(effect_panel::perform(&mut state.effects))
                .err();
            if let Some(error) = failed {
                // An import can end once the library is closed.
                if sides[Side::Library as usize].is_some() {
                    shell.library.error = Some(error);
                } else {
                    state.files.report(error);
                }
            }
            drop(files);
            let update_started = Instant::now();
            let edits = profiler::zone("Edits of the map");
            let scenery_tag = heap::tagged(Tag::Scenery);
            // An import that asks something shows the window that asks it.
            if state.models.receive_question() {
                shell.library.show();
            }
            let has_patch = matches!(kind, Workspace::Biomes | Workspace::Effects);
            let patch_wanted =
                (shows_library && has_patch && state.opened(kind).is_some()).then_some(kind);
            if patch_wanted != on_patch {
                if on_patch.is_some() {
                    state.biomes.leave();
                    state.effect_view.leave();
                    renderer.close_patch()?;
                }
                on_patch = patch_wanted;
                if let Some(of) = on_patch {
                    let map = match of {
                        Workspace::Effects => state.effect_view.enter(),
                        _ => state.biomes.enter(),
                    };
                    renderer.open_patch(map)?;
                    // A capture waits for it.
                    refining = true;
                }
            }
            if on_patch == Some(Workspace::Effects) {
                if let (Some(mut patch), Some(ground)) =
                    (renderer.patch(), state.effect_view.patch_ground())
                {
                    patch.update_ground(ground)?;
                }
            }
            if let Some(mut patch) = renderer
                .patch()
                .filter(|_| on_patch == Some(Workspace::Biomes))
            {
                if let Some(trees) = state.biomes.forest_change() {
                    patch
                        .update_trees(trees, Area::around(Vec2::ZERO, preview::FOREST_RADIUS_M))?;
                }
                if let Some(ground) = state.biomes.patch_ground() {
                    patch.update_ground(&ground)?;
                }
            }
            follow.edits(&mut state, &mut shell, renderer)?;
            // The scenery follows an edit after a pause, and a capture waits for it.
            let update_ms = update_started.elapsed().as_secs_f64() * 1000.0;
            drop(edits);
            let settle_started = Instant::now();
            let settling = profiler::zone("Scenery that follows");
            refining |= renderer.map().settle_map(Some(state.map.bedded_shared()))?;
            if let Some(mut patch) = renderer.patch() {
                refining |= patch.settle_map(None)?;
            }
            let settle_ms = settle_started.elapsed().as_secs_f64() * 1000.0;
            drop((settling, scenery_tag));
            let after = profiler::zone("MCP watch and settings");
            let context = Context {
                state: &mut state,
                shell: &mut shell,
                renderer,
            };
            mcp.watch(context, refining, size.is_some());
            if !link.is_ready() {
                if drawn.is_none() && shell.pane.rect.is_some() {
                    drawn = Some(Instant::now());
                }
                let settled =
                    !refining && drawn.is_some_and(|since: Instant| since.elapsed() >= READY_PAUSE);
                if settled || started.elapsed() >= MAX_READY_WAIT {
                    link.set_ready();
                }
            }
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
                    waited = Instant::now();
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
                let windows = handles(hwnd, &sides);
                persist.save(false, windows, &mut shell, &mut state, renderer);
            }
            drop(after);
            if sampled.is_none_or(|at: Instant| at.elapsed() >= MEMORY_PERIOD) {
                let _zone = profiler::zone("Memory of the process");
                sample_memory(renderer);
                let now_marked = Marked::now(&state, renderer);
                now_marked.mark(&marked);
                (sampled, marked) = (Some(Instant::now()), now_marked);
            }
            frames += 1;
            let elapsed = counted.elapsed();
            if elapsed >= FPS_PERIOD {
                shell.fps = (f64::from(frames) / elapsed.as_secs_f64()).round() as u32;
                (frames, counted) = (0, Instant::now());
            }
            if capture.is_none() {
                let _wait = profiler::wait("Frame rate limit");
                pace_frame(now, shell.settings.max_fps());
            }
            frame += 1;
        }
    })();
    // However the loop ended, the settings of this run are kept.
    if let Some(persist) = persist.as_mut() {
        let windows = handles(hwnd, &sides);
        persist.save(true, windows, &mut shell, &mut state, renderer);
    }
    for (at, open) in sides.into_iter().enumerate() {
        if let Some(open) = open {
            // Its window closes with the main one, which nothing draws in any more.
            renderer.close_side(at)?;
            open.link.finish();
        }
    }
    result
}
