//! Keeps the editor's settings between runs.
//!
//! One file in the user's configuration folder, `%APPDATA%\Rustgine\settings.ini`,
//! holds the layout of the panels as Dear ImGui writes it and, in a section of
//! its own that Dear ImGui skips, one `key=value` line for each setting.
//!
//! `visit` lists the settings. It is the only place that names them: it reads
//! the file, writes it, and takes the defaults from the same lines. A new setting
//! is one more line in it.

use super::{
    ui::{
        panels::{MAX_RADIUS_M, MAX_STRENGTH, MIN_RADIUS_M, MIN_STRENGTH},
        view_panel::{MAX_CAMERA_SPEED_KMH, MIN_CAMERA_SPEED_KMH},
        Shell, Workspace,
    },
    EditorState,
};
use crate::{
    clouds::{CloudLayer, CloudSettings, Shape},
    display::{MAX_PEAK_NITS, MAX_WHITE_NITS, MIN_PEAK_NITS, MIN_WHITE_NITS},
    fps::{MAX_FPS_LIMIT, MIN_FPS_LIMIT},
    grass::{MAX_DENSITY_PERCENT, MAX_DRAW_DISTANCE, MIN_DRAW_DISTANCE},
    interface::Interface,
    renderer::{RenderMode, Renderer, SHADOW_MAP_SIZES},
    scene::{GodRaySettings, LookSettings, WaterSettings},
    trees::usd::MAX_VARIATIONS,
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
    let panels = &mut shell.panels;
    v.flag("panel_viewport", &mut panels.view);
    v.flag("panel_terrain", &mut panels.terrain);
    v.flag("panel_settings", &mut panels.settings);
    v.flag("panel_status_bar", &mut panels.status);
    v.flag("panel_tree", &mut panels.tree);
    v.flag("panel_tree_preview", &mut panels.tree_preview);
    v.flag("panel_tree_settings", &mut panels.tree_view);
    v.flag("panel_tree_library", &mut panels.tree_library);
    let export = &mut state.tree_editor.export;
    v.flag("tree_export_z_up", &mut export.z_up);
    v.flag("tree_export_centimetres", &mut export.centimetres);
    v.flag("tree_export_lod1", &mut export.lod1);
    v.flag("tree_export_lod2", &mut export.lod2);
    v.flag("tree_export_billboard", &mut export.billboard);
    v.uint(
        "tree_export_variations",
        &mut export.variations,
        1,
        MAX_VARIATIONS,
    );
    let mut workspace = shell.workspace as u32;
    v.choice("workspace", &mut workspace, &[0, 1]);
    shell.workspace = if workspace == 1 {
        Workspace::Trees
    } else {
        Workspace::Terrain
    };
    let mut mode = shell.render_mode as u32;
    v.choice("render_mode", &mut mode, &[0, 1, 2]);
    shell.render_mode = match mode {
        1 => RenderMode::WireframeOverlay,
        2 => RenderMode::WireframeOnly,
        _ => RenderMode::Normal,
    };

    // Atmosphere.
    let mut minutes = shell.animation.day_minutes() as f32;
    v.float("time_of_day_minutes", &mut minutes, 0.0, 1439.0);
    shell.animation.set_day_minutes(f64::from(minutes));
    v.flag("animate_time_of_day", shell.animation.time_of_day_running());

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

    // Camera.
    v.float(
        "camera_speed_kmh",
        &mut shell.camera.speed_kmh,
        MIN_CAMERA_SPEED_KMH,
        MAX_CAMERA_SPEED_KMH,
    );

    // Clouds.
    v.flag("clouds_enabled", &mut renderer.effects().clouds);
    visit_clouds(v, renderer.clouds());
    let mut clouds = renderer.cloud_quality();
    v.choice(
        "cloud_resolution_divisor",
        &mut clouds.resolution_divisor,
        &[8, 4, 2, 1],
    );
    v.uint("cloud_ray_samples", &mut clouds.view_steps, 12, 128);
    v.uint("cloud_lighting_samples", &mut clouds.light_steps, 0, 8);
    v.uint("cloud_shadow_samples", &mut clouds.shadow_steps, 0, 48);

    // Grass.
    if let Some(grass) = renderer.grass_settings() {
        v.flag("grass_enabled", &mut grass.enabled);
        v.uint(
            "grass_density_percent",
            &mut grass.density_percent,
            0,
            MAX_DENSITY_PERCENT,
        );
        v.uint("grass_height_percent", &mut grass.height_percent, 10, 300);
        v.rgb("grass_color", &mut grass.color);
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
    v.float("water_thickness", &mut water.thickness, 0.5, 40.0);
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

    // The air, the sky and the lens.
    let look = renderer.look();
    v.float(
        "atmosphere_sun_size",
        &mut look.sun_size,
        LookSettings::MIN_SUN_SIZE,
        LookSettings::MAX_SUN_SIZE,
    );
    v.float("atmosphere_sun_glow", &mut look.sun_glow, 0.0, 3.0);
    v.float("atmosphere_haze", &mut look.haze, 0.0, 3.0);
    v.float("atmosphere_sky_depth", &mut look.sky_depth, 0.0, 1.0);
    v.float("atmosphere_bloom", &mut look.bloom, 0.0, 1.0);
    v.float(
        "atmosphere_sun_rays",
        &mut look.starburst,
        0.0,
        LookSettings::MAX_SUN_RAYS,
    );
    v.float(
        "atmosphere_sun_ray_softness",
        &mut look.ray_softness,
        0.0,
        1.0,
    );
    v.float("atmosphere_vignette", &mut look.vignette, 0.0, 1.0);
    v.float("atmosphere_grain", &mut look.grain, 0.0, 1.0);
    v.float(
        "atmosphere_curvature",
        &mut look.curvature,
        0.0,
        LookSettings::MAX_CURVATURE,
    );

    // God rays.
    v.flag("god_rays_enabled", &mut renderer.effects().god_rays);
    let rays = renderer.god_rays();
    v.uint(
        "god_rays_samples",
        &mut rays.samples,
        0,
        GodRaySettings::MAX_SAMPLES,
    );
    v.float(
        "god_rays_intensity",
        &mut rays.intensity,
        0.0,
        GodRaySettings::MAX_INTENSITY,
    );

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

fn visit_clouds(v: &mut dyn Visitor, clouds: &mut CloudSettings) {
    for (number, layer) in (1..).zip(&mut clouds.layers) {
        let key = |name: &str| format!("cloud_layer{number}_{name}");
        v.flag(&key("enabled"), &mut layer.enabled);
        let mut shape = layer.shape as u32;
        v.uint(&key("shape"), &mut shape, 0, Shape::ALL.len() as u32 - 1);
        layer.shape = Shape::ALL[shape as usize];
        v.float(
            &key("base_m"),
            &mut layer.base_m,
            CloudLayer::MIN_BASE_M,
            CloudLayer::MAX_BASE_M,
        );
        v.float(
            &key("thickness_m"),
            &mut layer.thickness_m,
            CloudLayer::MIN_THICKNESS_M,
            CloudLayer::MAX_THICKNESS_M,
        );
        // The first cover keeps the name that it had with the atmosphere.
        let cover = if number == 1 {
            "atmosphere_cloud_cover".to_string()
        } else {
            key("cover")
        };
        v.float(&cover, &mut layer.cover, 0.0, CloudLayer::MAX_COVER);
        v.float(
            &key("density"),
            &mut layer.density,
            CloudLayer::MIN_DENSITY,
            CloudLayer::MAX_DENSITY,
        );
        v.float(
            &key("size_km"),
            &mut layer.size_km,
            CloudLayer::MIN_SIZE_KM,
            CloudLayer::MAX_SIZE_KM,
        );
        v.float(
            &key("detail"),
            &mut layer.detail,
            0.0,
            CloudLayer::MAX_DETAIL,
        );
    }
    v.float(
        "cloud_wind_speed",
        &mut clouds.wind_speed,
        0.0,
        CloudSettings::MAX_WIND_SPEED,
    );
    v.float(
        "cloud_wind_direction",
        &mut clouds.wind_direction,
        0.0,
        360.0,
    );
    v.uint("cloud_seed", &mut clouds.seed, 0, CloudSettings::MAX_SEED);
    v.float(
        "cloud_silver_lining",
        &mut clouds.silver_lining,
        0.0,
        CloudSettings::MAX_SILVER_LINING,
    );
    v.float(
        "cloud_ambient",
        &mut clouds.ambient,
        0.0,
        CloudSettings::MAX_AMBIENT,
    );
    v.float("cloud_base_darkening", &mut clouds.base_darkening, 0.0, 1.0);
    v.float(
        "cloud_forward_scatter",
        &mut clouds.forward_scatter,
        0.0,
        CloudSettings::MAX_FORWARD_SCATTER,
    );
}

/// The settings file of this run: where it is, what it held last, and when it
/// is due to be written again.
pub struct Persist {
    path: PathBuf,
    /// What the file holds, or would hold, without the clock while it runs.
    written: String,
    /// The defaults, as lines.
    defaults: HashMap<String, String>,
    pending_since: Option<Instant>,
    checked: Instant,
    /// The last placement of the window that could be read, for the last save,
    /// after the window is gone.
    window: Option<String>,
    /// The layout of the panels to save in place of the one on screen, while the
    /// game hides them all.
    held_layout: Option<String>,
}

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
            None => PathBuf::from(std::env::var_os("APPDATA")?)
                .join("Rustgine")
                .join("settings.ini"),
        };
        Some(Self {
            path,
            written: String::new(),
            defaults: HashMap::new(),
            pending_since: None,
            checked: Instant::now(),
            window: None,
            held_layout: None,
        })
    }

    /// Applies the file, before the first frame. Records the defaults first.
    pub fn load(
        &mut self,
        hwnd: HWND,
        interface: &mut Interface,
        shell: &mut Shell,
        state: &mut EditorState,
        renderer: &mut Renderer,
    ) {
        let mut writer = Writer::default();
        visit(&mut writer, shell, state, renderer);
        self.defaults = parse(&writer.0);
        let Some(text) = read(&self.path) else {
            return;
        };
        let values = section(&text);
        visit(&mut Reader(&values), shell, state, renderer);
        interface.context.load_ini_settings(&text);
        restore_window(hwnd, &values);
        self.written = self.text(hwnd, interface, shell, state, renderer);
    }

    /// The settings and the layout that the file would hold.
    fn text(
        &mut self,
        hwnd: HWND,
        interface: &mut Interface,
        shell: &mut Shell,
        state: &mut EditorState,
        renderer: &mut Renderer,
    ) -> String {
        let layout = match &self.held_layout {
            Some(layout) => layout.clone(),
            None => {
                let mut layout = String::new();
                interface.context.save_ini_settings(&mut layout);
                layout
            }
        };
        let mut writer = Writer::default();
        writer.line("version", VERSION);
        visit(&mut writer, shell, state, renderer);
        self.window = window_line(hwnd).or(self.window.take());
        if let Some(window) = &self.window {
            writer.line("window", window);
        }
        format!("{}\n{SECTION}\n{}", layout.trim_end(), writer.0)
    }

    /// Writes the file if something changed and stood still for a moment, and
    /// when `force` is set. A running clock alone does not count as a change.
    pub fn save(
        &mut self,
        force: bool,
        hwnd: HWND,
        interface: &mut Interface,
        shell: &mut Shell,
        state: &mut EditorState,
        renderer: &mut Renderer,
    ) {
        let now = Instant::now();
        if !force && now.duration_since(self.checked) < CHECK_EVERY {
            return;
        }
        self.checked = now;
        let text = self.text(hwnd, interface, shell, state, renderer);
        let same = if *shell.animation.time_of_day_running() {
            without_clock(&text) == without_clock(&self.written)
        } else {
            text == self.written
        };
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

    /// Saves `layout` as the layout of the panels, until `None` lifts it. The
    /// game hides the panels, and the file keeps them as they were.
    pub fn hold_layout(&mut self, layout: Option<String>) {
        self.held_layout = layout;
    }

    /// Puts every setting back to its default, and the panels back to their
    /// default layout.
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

fn without_clock(text: &str) -> String {
    text.lines()
        .filter(|line| !line.starts_with("time_of_day_minutes=") && !line.starts_with("window="))
        .collect::<Vec<_>>()
        .join("\n")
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
fn restore_window(hwnd: HWND, values: &HashMap<String, String>) {
    let Some(text) = values.get("window") else {
        return;
    };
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
