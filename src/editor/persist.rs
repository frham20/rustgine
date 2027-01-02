//! Keeps the editor's settings between runs.
//!
//! One file beside the program, `settings.ini`, holds one `key=value` line for each
//! setting, and one for the layout of the panels of each workspace, as the interface
//! writes it.
//!
//! `visit` lists the settings. It is the only place that names them: it reads
//! the file, writes it, and takes the defaults from the same lines. A new setting
//! is one more line in it.

use super::{
    shell::Layouts,
    tools::paint_tool,
    ui::{
        camera_mode::CameraMode,
        panels::{MAX_RADIUS_M, MAX_STRENGTH, MIN_RADIUS_M, MIN_STRENGTH},
        view_panel::{MAX_CAMERA_SPEED_KMH, MIN_CAMERA_SPEED_KMH},
        SceneItem, Shell, Side, Workspace,
    },
    EditorState,
};
use crate::{
    display::{MAX_PEAK_NITS, MAX_WHITE_NITS, MIN_PEAK_NITS, MIN_WHITE_NITS},
    dof::{
        Aperture, DofQuality, MAX_BLUR, MAX_DISTANCE_M, MAX_ROTATION, MAX_TRANSITION, MIN_BLUR,
        MIN_DISTANCE_M,
    },
    fps::{MAX_FPS_LIMIT, MIN_FPS_LIMIT},
    grass::{MAX_DRAW_DISTANCE, MIN_DRAW_DISTANCE},
    renderer::{RenderMode, Renderer, SHADOW_MAP_SIZES},
    scene::{TransparencyQuality, WaterSettings},
    terrain::quadtree::Lod,
    upscale::{UpscaleMode, MAX_SHARPNESS},
};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{MonitorFromRect, MONITOR_DEFAULTTONULL},
    UI::WindowsAndMessaging::{
        GetWindowPlacement, SetWindowPlacement, SW_SHOWMAXIMIZED, SW_SHOWNORMAL, WINDOWPLACEMENT,
    },
};

const VERSION: u32 = 1;
const SECTION: &str = "[Rustgine][Settings]";
// A change is written once it has stood this long, and not more often than that.
const SETTLE: Duration = Duration::from_secs(2);
const CHECK_EVERY: Duration = Duration::from_millis(500);

/// Where a setting comes from or goes to.
trait Visitor {
    fn float(&mut self, key: &str, value: &mut f32, min: f32, max: f32);
    fn flag(&mut self, key: &str, value: &mut bool);
    fn rgb(&mut self, key: &str, value: &mut [f32; 3]);
    /// A setting that follows something else until it is changed: it has no
    /// line in the file while it is `None`.
    fn optional(&mut self, key: &str, value: &mut Option<f32>, min: f32, max: f32);

    fn uint(&mut self, key: &str, value: &mut u32, min: u32, max: u32) {
        let mut float = *value as f32;
        self.float(key, &mut float, min as f32, max as f32);
        *value = float.round() as u32;
    }

    /// One of `options`: a value that is not one of them leaves `value` alone.
    fn choice(&mut self, key: &str, value: &mut u32, options: &[u32]) {
        let before = *value;
        self.uint(key, value, 0, u32::MAX);
        if !options.contains(value) {
            *value = before;
        }
    }
}

/// Takes the settings from the lines of the file. A line that is missing or
/// that does not read as a number leaves the setting as it is, and a number out
/// of its range comes back to it.
struct Reader<'a>(&'a HashMap<String, String>);

impl Reader<'_> {
    fn parse<T: std::str::FromStr>(&self, key: &str) -> Option<T> {
        self.0.get(key)?.parse().ok()
    }
}

impl Visitor for Reader<'_> {
    fn float(&mut self, key: &str, value: &mut f32, min: f32, max: f32) {
        if let Some(read) = self.parse::<f32>(key).filter(|read| read.is_finite()) {
            *value = read.clamp(min, max);
        }
    }

    fn flag(&mut self, key: &str, value: &mut bool) {
        if let Some(read) = self.parse(key) {
            *value = read;
        }
    }

    fn rgb(&mut self, key: &str, value: &mut [f32; 3]) {
        let Some(text) = self.0.get(key) else { return };
        let parts: Vec<f32> = text
            .split(',')
            .filter_map(|part| part.trim().parse().ok())
            .filter(|part: &f32| part.is_finite())
            .collect();
        if let [r, g, b] = parts[..] {
            *value = [r, g, b].map(|channel| channel.clamp(0.0, 1.0));
        }
    }

    fn optional(&mut self, key: &str, value: &mut Option<f32>, min: f32, max: f32) {
        *value = self
            .parse::<f32>(key)
            .filter(|read| read.is_finite())
            .map(|read| read.clamp(min, max));
    }

    // Reads the whole number, so that 4294967295 is not rounded through a float.
    fn uint(&mut self, key: &str, value: &mut u32, min: u32, max: u32) {
        if let Some(read) = self.parse::<u32>(key) {
            *value = read.clamp(min, max);
        }
    }
}

/// Writes the settings as lines.
#[derive(Default)]
struct Writer(String);

impl Writer {
    fn line(&mut self, key: &str, value: impl std::fmt::Display) {
        self.0 += &format!("{key}={value}\n");
    }
}

impl Visitor for Writer {
    fn float(&mut self, key: &str, value: &mut f32, _: f32, _: f32) {
        self.line(key, *value);
    }

    fn flag(&mut self, key: &str, value: &mut bool) {
        self.line(key, *value);
    }

    fn rgb(&mut self, key: &str, value: &mut [f32; 3]) {
        self.line(key, format!("{},{},{}", value[0], value[1], value[2]));
    }

    fn uint(&mut self, key: &str, value: &mut u32, _: u32, _: u32) {
        self.line(key, *value);
    }

    fn optional(&mut self, key: &str, value: &mut Option<f32>, _: f32, _: f32) {
        if let Some(value) = value {
            self.line(key, *value);
        }
    }
}

/// Every setting that the editor keeps, in one line each.
fn visit(v: &mut dyn Visitor, shell: &mut Shell, state: &mut EditorState, renderer: &mut Renderer) {
    v.flag("panel_status_bar", &mut shell.status_bar);
    v.flag("mcp_server", &mut shell.settings.mcp);
    v.flag("gizmo_local", &mut state.transform.local);
    v.flag("gizmo_snap", &mut state.transform.snap);
    let mut kind = shell.library.workspace as u32;
    // 1, the trees of earlier builds, is read past: they have a window of their own now.
    v.choice("library_workspace", &mut kind, &[2, 3, 4, 5, 6]);
    shell.library.workspace = match kind {
        3 => Workspace::Models,
        4 => Workspace::Materials,
        5 => Workspace::Textures,
        6 => Workspace::Effects,
        _ => Workspace::Biomes,
    };
    // An entity is not kept: the entities belong to the map, and a map that is
    // open when the editor starts has none. Nor is the absence of a selection.
    let mut item = match shell.selection {
        SceneItem::Entity | SceneItem::None => SceneItem::Terrain,
        other => other,
    } as u32;
    v.choice("scene_selection", &mut item, &[0, 1, 5, 6, 7]);
    if !matches!(shell.selection, SceneItem::Entity | SceneItem::None) {
        shell.selection = match item {
            0 => SceneItem::Atmosphere,
            5 => SceneItem::Roads,
            6 => SceneItem::Ground,
            7 => SceneItem::Rivers,
            _ => SceneItem::Terrain,
        };
    }
    let mut mode = shell.render_mode as u32;
    v.choice("render_mode", &mut mode, &[0, 1, 2]);
    shell.render_mode = match mode {
        1 => RenderMode::WireframeOverlay,
        2 => RenderMode::WireframeOnly,
        _ => RenderMode::Normal,
    };

    // Rendering.
    v.uint(
        "max_fps",
        &mut shell.settings.max_fps,
        MIN_FPS_LIMIT,
        MAX_FPS_LIMIT,
    );
    let mut shadow = renderer.shadow_size();
    v.choice(
        "shadow_map_size",
        &mut shadow,
        &SHADOW_MAP_SIZES.map(|(size, _)| size),
    );

    v.uint(
        "terrain_detail",
        renderer.terrain_detail(),
        Lod::MIN_DETAIL,
        Lod::MAX_DETAIL,
    );

    // Upscaling.
    let upscale = renderer.upscaling();
    let mut mode = upscale.mode as u32;
    v.choice(
        "upscaling",
        &mut mode,
        &UpscaleMode::ALL.map(|mode| mode as u32),
    );
    upscale.mode = UpscaleMode::ALL[mode as usize];
    v.float(
        "upscaling_sharpness",
        &mut upscale.sharpness,
        0.0,
        MAX_SHARPNESS,
    );

    // Camera.
    let mut mode = shell.camera_mode as u32;
    v.choice("camera_mode", &mut mode, &[0, 1]);
    shell.camera_mode = match mode {
        1 => CameraMode::Orbit,
        _ => CameraMode::Fly,
    };
    v.float(
        "camera_speed_kmh",
        &mut shell.camera.speed_kmh,
        MIN_CAMERA_SPEED_KMH,
        MAX_CAMERA_SPEED_KMH,
    );

    // Clouds.
    let mut clouds = renderer.cloud_quality();
    v.choice(
        "cloud_resolution_divisor",
        &mut clouds.resolution_divisor,
        &[8, 4, 2, 1],
    );
    v.uint("cloud_ray_samples", &mut clouds.view_steps, 12, 128);
    v.uint("cloud_lighting_samples", &mut clouds.light_steps, 0, 8);
    v.uint("cloud_shadow_samples", &mut clouds.shadow_steps, 0, 48);

    v.flag("lights_enabled", &mut renderer.effects().lights);
    v.flag("particles_enabled", &mut renderer.effects().particles);

    // Transparency.
    let mut transparency = renderer.transparency();
    v.flag("transparency_enabled", &mut transparency.enabled);
    let mut quality = transparency.quality as u32;
    v.choice(
        "transparency_quality",
        &mut quality,
        &TransparencyQuality::ALL.map(|quality| quality as u32),
    );
    transparency.quality = TransparencyQuality::ALL[quality as usize];
    if transparency != renderer.transparency() {
        if let Err(error) = unsafe { renderer.set_transparency(transparency) } {
            eprintln!("Transparency change failed: {error}");
        }
    }

    // Depth of field.
    let dof = renderer.dof();
    v.flag("dof_enabled", &mut dof.enabled);
    v.float(
        "dof_near_distance",
        &mut dof.near_distance,
        MIN_DISTANCE_M,
        MAX_DISTANCE_M,
    );
    v.float(
        "dof_far_distance",
        &mut dof.far_distance,
        MIN_DISTANCE_M,
        MAX_DISTANCE_M,
    );
    v.float("dof_transition", &mut dof.transition, 0.0, MAX_TRANSITION);
    v.float("dof_blur_size", &mut dof.blur, MIN_BLUR, MAX_BLUR);
    let mut aperture = dof.aperture as u32;
    v.choice(
        "dof_aperture",
        &mut aperture,
        &Aperture::ALL.map(|aperture| aperture as u32),
    );
    dof.aperture = Aperture::ALL[aperture as usize];
    v.float("dof_rotation", &mut dof.rotation, 0.0, MAX_ROTATION);
    let mut quality = dof.quality as u32;
    v.choice(
        "dof_quality",
        &mut quality,
        &DofQuality::ALL.map(|quality| quality as u32),
    );
    dof.quality = DofQuality::ALL[quality as usize];

    // Grass.
    if let Some(grass) = renderer.grass_settings() {
        v.flag("grass_enabled", &mut grass.enabled);
        v.float(
            "grass_draw_distance",
            &mut grass.draw_distance,
            MIN_DRAW_DISTANCE,
            MAX_DRAW_DISTANCE,
        );
        for (level, mut end) in grass.lod_ends().into_iter().enumerate() {
            let [min, max] = grass.lod_end_bounds(level);
            v.float(&format!("grass_lod{level}_end"), &mut end, min, max);
            grass.set_lod_end(level, end);
        }
    }

    // Water.
    let water = renderer.water();
    v.flag("water_reflect_scene", &mut water.reflect);
    v.uint(
        "water_reflection_steps",
        &mut water.steps,
        4,
        WaterSettings::MAX_STEPS,
    );
    v.float(
        "water_reflection_thickness",
        &mut water.thickness,
        0.5,
        40.0,
    );
    v.float("water_reflection_intensity", &mut water.intensity, 0.0, 2.0);
    v.float(
        "water_max_distance",
        &mut water.max_distance,
        WaterSettings::MIN_DISTANCE,
        WaterSettings::MAX_DISTANCE,
    );
    v.float("water_absorption", &mut water.absorption, 0.0, 4.0);
    v.float(
        "water_visibility",
        &mut water.visibility,
        WaterSettings::MIN_VISIBILITY,
        WaterSettings::MAX_VISIBILITY,
    );
    v.rgb("water_deep_color", &mut water.tint);
    v.float("water_refraction", &mut water.refraction, 0.0, 2.0);

    // HDR calibration. A level that was never changed follows the display.
    let hdr = renderer.hdr_settings();
    v.optional(
        "hdr_interface_white",
        &mut hdr.interface_white,
        MIN_WHITE_NITS,
        MAX_WHITE_NITS,
    );
    v.optional(
        "hdr_scene_white",
        &mut hdr.scene_white,
        MIN_WHITE_NITS,
        MAX_WHITE_NITS,
    );
    v.optional("hdr_peak", &mut hdr.peak, MIN_PEAK_NITS, MAX_PEAK_NITS);

    // The sculpting brush.
    let brush = &mut state.brush;
    v.float(
        "brush_radius_m",
        &mut brush.radius_m,
        MIN_RADIUS_M,
        MAX_RADIUS_M,
    );
    v.float(
        "brush_strength",
        &mut brush.strength,
        MIN_STRENGTH,
        MAX_STRENGTH,
    );
    v.float("brush_falloff", &mut brush.falloff, 0.0, 1.0);

    // The brush that paints the ground.
    let paint = &mut state.ground;
    v.float(
        "paint_radius_m",
        &mut paint.radius_m,
        paint_tool::MIN_RADIUS_M,
        paint_tool::MAX_RADIUS_M,
    );
    v.float(
        "paint_strength",
        &mut paint.strength,
        paint_tool::MIN_STRENGTH,
        paint_tool::MAX_STRENGTH,
    );
    v.float("paint_falloff", &mut paint.falloff, 0.0, 1.0);

    // Allocated again only if the value came back different.
    if shadow != renderer.shadow_size() {
        if let Err(error) = unsafe { renderer.set_shadow_size(shadow) } {
            eprintln!("Shadow map resize failed: {error}");
        }
    }
    if clouds != renderer.cloud_quality() {
        if let Err(error) = unsafe { renderer.set_cloud_quality(clouds) } {
            eprintln!("Cloud target resize failed: {error}");
        }
    }
}

/// The path of `name` in the folder of the program, where what belongs to this
/// machine is kept.
pub fn beside_program(name: &str) -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(name))
}

/// The settings file of this run: where it is, what it held last, and when it
/// is due to be written again.
pub struct Persist {
    path: PathBuf,
    /// What the file holds, or would hold, without the clock while it runs.
    written: String,
    /// The defaults, as lines.
    defaults: HashMap<String, String>,
    /// What the file held when it was opened.
    saved: HashMap<String, String>,
    /// The layout of the panels.
    pub layouts: Layouts,
    pending_since: Option<Instant>,
    checked: Instant,
    /// The last placements of the windows that could be read: a window can be closed, or
    /// already gone at the last save.
    placements: [Option<String>; 3],
}

/// The layout of the panels of the main window, of the Asset Library and of the Tree
/// Editor.
const LAYOUTS: [&str; 3] = ["panels_scene", "panels_library", "panels_trees"];
/// The placement of the same windows.
const WINDOWS: [&str; 3] = ["window", "library_window", "tree_editor_window"];

impl Persist {
    /// Opens the file that this run keeps, unless the run does not use one. The
    /// environment variable `RG_SETTINGS` names another file, or `none` for no
    /// file at all. Neither a capture nor a measurement keeps one.
    pub fn open(interactive: bool) -> Option<Self> {
        let choice = std::env::var_os("RG_SETTINGS");
        if !interactive || choice.as_deref().is_some_and(|value| value == "none") {
            return None;
        }
        let path = match choice {
            Some(path) => PathBuf::from(path),
            None => beside_program("settings.ini")?,
        };
        let saved = read(&path).map(|text| section(&text)).unwrap_or_default();
        Some(Self {
            path,
            layouts: Layouts {
                panels: LAYOUTS.map(|key| saved.get(key).cloned()),
            },
            placements: WINDOWS.map(|key| saved.get(key).cloned()),
            saved,
            written: String::new(),
            defaults: HashMap::new(),
            pending_since: None,
            checked: Instant::now(),
        })
    }

    /// Applies the file, before the first frame. Records the defaults first.
    pub fn load(
        &mut self,
        hwnd: HWND,
        shell: &mut Shell,
        state: &mut EditorState,
        renderer: &mut Renderer,
    ) {
        let mut writer = Writer::default();
        visit(&mut writer, shell, state, renderer);
        self.defaults = parse(&writer.0);
        if self.saved.is_empty() {
            return;
        }
        visit(&mut Reader(&self.saved), shell, state, renderer);
        self.restore_window(hwnd, 0);
        self.written = self.text([Some(hwnd), None, None], shell, state, renderer);
    }

    /// Puts a window beside that of the scene where it was.
    pub fn restore_side(&self, side: Side, hwnd: HWND) {
        self.restore_window(hwnd, 1 + side as usize);
    }

    fn restore_window(&self, hwnd: HWND, index: usize) {
        if let Some(placement) = &self.placements[index] {
            place_window(hwnd, placement);
        }
    }

    /// What the file would hold.
    fn text(
        &mut self,
        windows: [Option<HWND>; 3],
        shell: &mut Shell,
        state: &mut EditorState,
        renderer: &mut Renderer,
    ) -> String {
        let mut writer = Writer::default();
        writer.line("version", VERSION);
        visit(&mut writer, shell, state, renderer);
        for ((key, last), hwnd) in WINDOWS.into_iter().zip(&mut self.placements).zip(windows) {
            *last = hwnd.and_then(window_line).or(last.take());
            if let Some(placement) = last {
                writer.line(key, placement);
            }
        }
        for (key, layout) in LAYOUTS.into_iter().zip(&self.layouts.panels) {
            if let Some(layout) = layout {
                writer.line(key, layout);
            }
        }
        format!("{SECTION}\n{}", writer.0)
    }

    /// Writes the file if something changed and stood still for a moment, and
    /// when `force` is set. A running clock alone does not count as a change. `windows` are
    /// those of the editor, in the order of `WINDOWS`; those beside the scene may be closed.
    pub fn save(
        &mut self,
        force: bool,
        windows: [Option<HWND>; 3],
        shell: &mut Shell,
        state: &mut EditorState,
        renderer: &mut Renderer,
    ) {
        let now = Instant::now();
        if !force && now.duration_since(self.checked) < CHECK_EVERY {
            return;
        }
        self.checked = now;
        let text = self.text(windows, shell, state, renderer);
        let same = text == self.written;
        if same && !force {
            self.pending_since = None;
            return;
        }
        let since = *self.pending_since.get_or_insert(now);
        if !force && now.duration_since(since) < SETTLE {
            return;
        }
        self.pending_since = None;
        if text != self.written {
            match write_atomically(&self.path, &text) {
                Ok(()) => self.written = text,
                Err(error) => eprintln!("Settings could not be saved: {error}"),
            }
        }
    }

    /// Puts every setting back to its default.
    pub fn reset(&mut self, shell: &mut Shell, state: &mut EditorState, renderer: &mut Renderer) {
        visit(&mut Reader(&self.defaults), shell, state, renderer);
    }
}

/// The lines that hold the settings of the file, by key.
fn section(text: &str) -> HashMap<String, String> {
    let mut lines = text.lines().map(str::trim);
    let mut values = HashMap::new();
    if lines.any(|line| line == SECTION) {
        values = parse(
            &lines
                .take_while(|line| !line.starts_with('['))
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    values
}

fn parse(lines: &str) -> HashMap<String, String> {
    lines
        .lines()
        .filter(|line| !line.starts_with('#') && !line.starts_with(';'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect()
}

/// The file, or nothing if there is none or it cannot be read. A file that is
/// not text is set aside as `.bak` so that the next save does not hide it.
fn read(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    match String::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') => Some(text),
        _ => {
            let backup = path.with_extension("ini.bak");
            eprintln!(
                "Settings are not readable text, kept as {}",
                backup.display()
            );
            let _ = fs::rename(path, backup);
            None
        }
    }
}

fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension("ini.tmp");
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path)
}

/// `left,top,right,bottom,maximised` of the window, in screen pixels.
fn window_line(hwnd: HWND) -> Option<String> {
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    unsafe { GetWindowPlacement(hwnd, &mut placement).ok()? };
    let r = placement.rcNormalPosition;
    let maximised = placement.showCmd == SW_SHOWMAXIMIZED.0 as u32;
    Some(format!(
        "{},{},{},{},{}",
        r.left,
        r.top,
        r.right,
        r.bottom,
        u8::from(maximised)
    ))
}

// Puts the window where it was, if some screen still shows it.
fn place_window(hwnd: HWND, text: &str) {
    let parts: Vec<i32> = text
        .split(',')
        .filter_map(|part| part.trim().parse().ok())
        .collect();
    let [left, top, right, bottom, maximised] = parts[..] else {
        return;
    };
    let (width, height) = (right.saturating_sub(left), bottom.saturating_sub(top));
    if !(480..=16_000).contains(&width) || !(320..=16_000).contains(&height) {
        return;
    }
    let rect = RECT {
        left,
        top,
        right,
        bottom,
    };
    if unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONULL) }.is_invalid() {
        return;
    }
    let show = if maximised == 1 {
        SW_SHOWMAXIMIZED
    } else {
        SW_SHOWNORMAL
    };
    let placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        showCmd: show.0 as u32,
        rcNormalPosition: rect,
        ..Default::default()
    };
    unsafe {
        let _ = SetWindowPlacement(hwnd, &placement);
    }
}
