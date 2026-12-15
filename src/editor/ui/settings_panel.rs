//! The Settings panel: the rendering, camera and sky settings that the demo used
//! to show on F5, now a docked panel of the editor made of collapsible groups.

use super::{
    panels::format,
    view_panel::{MAX_CAMERA_SPEED_KMH, MIN_CAMERA_SPEED_KMH},
    Shell,
};
use crate::{
    camera::Camera,
    fps::{DEFAULT_FPS_LIMIT, MAX_FPS_LIMIT, MIN_FPS_LIMIT},
    grass::{GrassSettings, MAX_DENSITY_PERCENT, MAX_DRAW_DISTANCE, MIN_DRAW_DISTANCE},
    renderer::{Renderer, SHADOW_MAP_SIZES},
    scene::{Animation, CloudQuality, SunShaftQuality},
};
use dear_imgui_rs::{SliderFlags, TreeNodeFlags, Ui, WindowFlags, WindowKey};

/// What the panel keeps between frames. The values themselves live in the
/// renderer, the camera and the animation.
pub struct SettingsState {
    shadow_resize_failed: bool,
    cloud_resize_failed: bool,
    max_fps: u32,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            shadow_resize_failed: false,
            cloud_resize_failed: false,
            max_fps: DEFAULT_FPS_LIMIT,
        }
    }
}

impl SettingsState {
    /// The most frames per second that the editor draws.
    pub fn max_fps(&self) -> u32 {
        self.max_fps
    }
}

/// Draws the panel window, once per frame, and applies what it changed.
pub fn draw(ui: &Ui, key: &WindowKey, open: &mut bool, shell: &mut Shell, renderer: &mut Renderer) {
    if !*open {
        return;
    }
    let mut shadow_size = renderer.shadow_size();
    let mut clouds = renderer.cloud_quality();
    let state = &mut shell.settings;
    let (animation, camera) = (&mut shell.animation, &mut shell.camera);
    ui.window(key)
        .opened(open)
        .flags(WindowFlags::NO_COLLAPSE)
        .build(|| {
            let _width = ui.push_item_width(-170.0);
            if section(ui, "Atmosphere", true) {
                atmosphere_settings(ui, animation);
            }
            if section(ui, "Rendering", true) {
                rendering_settings(ui, camera, &mut shadow_size, &mut state.max_fps);
                if state.shadow_resize_failed {
                    ui.text_wrapped("Could not allocate the selected shadow map.");
                }
            }
            if section(ui, "Camera", false) {
                camera_settings(ui, camera);
            }
            if section(ui, "Clouds", false) {
                cloud_settings(ui, &mut clouds);
                if state.cloud_resize_failed {
                    ui.text_wrapped("Could not allocate the selected cloud resolution.");
                }
            }
            if section(ui, "Grass", false) {
                if let Some(grass) = renderer.grass_settings() {
                    grass_settings(ui, grass);
                } else {
                    ui.text_disabled("Grass rendering is disabled");
                }
            }
            if section(ui, "God rays", false) {
                sun_shaft_settings(ui, renderer.sun_shaft_quality());
            }
        });
    if shadow_size != renderer.shadow_size() {
        let result = unsafe { renderer.set_shadow_size(shadow_size) };
        state.shadow_resize_failed = result.is_err();
        if let Err(error) = result {
            eprintln!("Shadow map resize failed: {error}");
        }
    }
    if clouds != renderer.cloud_quality() {
        let result = unsafe { renderer.set_cloud_quality(clouds) };
        state.cloud_resize_failed = result.is_err();
        if let Err(error) = result {
            eprintln!("Cloud target resize failed: {error}");
        }
    }
}

fn cloud_settings(ui: &Ui, clouds: &mut CloudQuality) {
    ui.text("Sky resolution");
    if ui.is_item_hovered() {
        ui.tooltip_text(
            "Fraction of the screen width and height. Higher values sharpen cloud edges.",
        );
    }
    for (index, (label, divisor)) in [("1/8", 8), ("1/4", 4), ("1/2", 2), ("Full", 1)]
        .into_iter()
        .enumerate()
    {
        if index > 0 {
            ui.same_line();
        }
        if ui.radio_button(label, clouds.resolution_divisor == divisor) {
            clouds.resolution_divisor = divisor;
        }
    }
    ui.slider_config("Ray samples", 12, 128)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .build(&mut clouds.view_steps);
    if ui.is_item_hovered() {
        ui.tooltip_text("More samples resolve finer shapes in the sky.");
    }
    ui.slider_config("Lighting samples", 0, 8)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .build(&mut clouds.light_steps);
    if ui.is_item_hovered() {
        ui.tooltip_text("Samples toward the sun. Set to 0 to skip shading within clouds.");
    }
    ui.slider_config("Cloud shadow samples", 0, 48)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .build(&mut clouds.shadow_steps);
    if ui.is_item_hovered() {
        ui.tooltip_text("Samples for cloud shadows on land and water. Set to 0 to disable them.");
    }
    if ui.button("Reset cloud settings") {
        *clouds = CloudQuality::default();
    }
}

fn sun_shaft_settings(ui: &Ui, quality: &mut SunShaftQuality) {
    ui.slider_config("Radial samples", 0, SunShaftQuality::MAX_RADIAL_SAMPLES)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .build(&mut quality.radial_samples);
    if ui.is_item_hovered() {
        ui.tooltip_text(
            "More samples resolve smaller openings in clouds and terrain at a higher GPU cost. Set to 0 to disable god rays.",
        );
    }
    ui.slider_config("Edge refinement", 0, SunShaftQuality::MAX_EDGE_REFINEMENT)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .build(&mut quality.edge_refinement);
    if ui.is_item_hovered() {
        ui.tooltip_text(
            "More steps smooth shafts near silhouettes at a higher GPU cost. Set to 0 for a linear edge estimate.",
        );
    }
    if ui.button("Reset god rays settings") {
        *quality = SunShaftQuality::default();
    }
}

/// A collapsible group. Dear ImGui remembers which groups the user opened, so
/// `open_first` only decides how the very first frame looks.
fn section(ui: &Ui, label: &str, open_first: bool) -> bool {
    let flags = if open_first {
        TreeNodeFlags::DEFAULT_OPEN
    } else {
        TreeNodeFlags::empty()
    };
    ui.collapsing_header(label, flags)
}

fn atmosphere_settings(ui: &Ui, animation: &mut Animation) {
    let mut minutes = animation.day_minutes() as i32;
    let time = format!("{:02}:{:02}", minutes / 60, minutes % 60);
    if ui
        .slider_config("Time of day", 0, 1439)
        .flags(SliderFlags::NO_INPUT)
        .display_format(format(time))
        .build(&mut minutes)
    {
        animation.set_day_minutes(f64::from(minutes));
    }
    ui.checkbox("Animate time of day", animation.time_of_day_running());
}

fn rendering_settings(ui: &Ui, camera: &mut Camera, shadow_size: &mut u32, max_fps: &mut u32) {
    ui.slider_config("Max FPS", MIN_FPS_LIMIT, MAX_FPS_LIMIT)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(format("%u FPS"))
        .build(max_fps);
    let mut scene_km = camera.draw_distance / 1000.0;
    if ui
        .slider_config("Scene draw distance", 0.1, 18.0)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(format("%.2f km"))
        .build(&mut scene_km)
    {
        camera.draw_distance = scene_km * 1000.0;
    }
    let mut choice = SHADOW_MAP_SIZES
        .iter()
        .position(|&(size, _)| size == *shadow_size)
        .unwrap();
    let resolutions = SHADOW_MAP_SIZES.map(|(_, label)| label);
    if ui.combo_simple_string("Shadow map size", &mut choice, &resolutions) {
        *shadow_size = SHADOW_MAP_SIZES[choice].0;
    }
}

fn camera_settings(ui: &Ui, camera: &mut Camera) {
    ui.slider_config("Camera speed", MIN_CAMERA_SPEED_KMH, MAX_CAMERA_SPEED_KMH)
        .flags(SliderFlags::ALWAYS_CLAMP | SliderFlags::LOGARITHMIC)
        .display_format(format("%.0f km/h"))
        .build(&mut camera.speed_kmh);
}

fn grass_settings(ui: &Ui, grass: &mut GrassSettings) {
    ui.slider_config("Grass density", 0, MAX_DENSITY_PERCENT)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(format("%u%%"))
        .build(&mut grass.density_percent);
    ui.slider_config("Grass height", 10, 300)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(format("%u%%"))
        .build(&mut grass.height_percent);
    ui.color_edit3("Grass color", &mut grass.color);
    ui.slider_config("Grass draw distance", MIN_DRAW_DISTANCE, MAX_DRAW_DISTANCE)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(format("%.0f m"))
        .build(&mut grass.draw_distance);
    if ui.is_item_hovered() {
        ui.tooltip_text("Caps all grass geometry distances.");
    }
    ui.spacing();
    ui.text("LOD end distances");
    ui.separator();
    for (level, mut end) in grass.lod_ends().into_iter().enumerate() {
        let [min, max] = grass.lod_end_bounds(level);
        if ui
            .slider_config(format!("LOD {level}"), min, max)
            .flags(SliderFlags::ALWAYS_CLAMP)
            .display_format(format("%.0f m"))
            .build(&mut end)
        {
            grass.set_lod_end(level, end);
        }
    }
}
