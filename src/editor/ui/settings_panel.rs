//! The Settings panel: the rendering, camera and sky settings that the demo used
//! to show on F5, now a docked panel of the editor made of collapsible groups.

use super::{
    hdr_panel,
    panels::{count, format, label, logarithmic, section, slider, toggle, tooltip, value_column},
    view_panel::{MAX_CAMERA_SPEED_KMH, MIN_CAMERA_SPEED_KMH},
    Shell,
};
use crate::{
    atmosphere::Atmosphere,
    biomes::biome::{GrassLook, MAX_DENSITY_PERCENT, MAX_HEIGHT_PERCENT, MIN_HEIGHT_PERCENT},
    camera::Camera,
    clouds::{CloudLayer, CloudSettings, Shape, CUSTOM, PRESETS},
    fps::{DEFAULT_FPS_LIMIT, MAX_FPS_LIMIT, MIN_FPS_LIMIT},
    grass::{GrassSettings, MAX_DRAW_DISTANCE, MIN_DRAW_DISTANCE},
    renderer::{Renderer, SHADOW_MAP_SIZES},
    scene::{Animation, CloudQuality, GodRaySettings, LookSettings, WaterSettings},
};
use dear_imgui_rs::{SliderFlags, StyleVar, Ui, WindowFlags, WindowKey};

/// What the panel keeps between frames. The values themselves live in the
/// renderer, the camera and the animation.
pub struct SettingsState {
    shadow_resize_failed: bool,
    cloud_resize_failed: bool,
    pub max_fps: u32,
    /// Whether the HDR calibration window is open.
    calibrating: bool,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            shadow_resize_failed: false,
            cloud_resize_failed: false,
            max_fps: DEFAULT_FPS_LIMIT,
            calibrating: false,
        }
    }
}

impl SettingsState {
    /// The most frames per second that the editor draws.
    pub fn max_fps(&self) -> u32 {
        self.max_fps
    }
}

/// Draws the panel window, once per frame, and applies what it changed. `look`
/// is the grass of the biome of the map, which this panel edits until the biome
/// has an editor of its own, and `atmosphere` the sky of the map.
pub fn draw(
    ui: &Ui,
    key: &WindowKey,
    open: &mut bool,
    shell: &mut Shell,
    renderer: &mut Renderer,
    atmosphere: &mut Atmosphere,
    look: &mut GrassLook,
) {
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
            if section(ui, "Atmosphere", true) {
                atmosphere_settings(ui, animation, atmosphere);
            }
            if section(ui, "Rendering", true) {
                rendering_settings(ui, &mut shadow_size, &mut state.max_fps);
                if state.shadow_resize_failed {
                    ui.text_wrapped("Could not allocate the selected shadow map.");
                }
            }
            if section(ui, "HDR", false) {
                hdr_panel::settings(ui, renderer, &mut state.calibrating);
            }
            if section(ui, "Camera", false) {
                camera_settings(ui, camera);
            }
            if section(ui, "Clouds", false) {
                cloud_settings(
                    ui,
                    &mut atmosphere.clouds_enabled,
                    &mut atmosphere.clouds,
                    &mut clouds,
                );
                if state.cloud_resize_failed {
                    ui.text_wrapped("Could not allocate the selected cloud resolution.");
                }
            }
            if section(ui, "Grass", false) {
                if let Some(grass) = renderer.grass_settings() {
                    grass_settings(ui, grass, look);
                } else {
                    ui.text_disabled("Grass rendering is disabled");
                }
            }
            if section(ui, "Water", false) {
                water_settings(ui, renderer.water());
            }
            if section(ui, "God rays", false) {
                god_ray_settings(
                    ui,
                    &mut atmosphere.god_rays_enabled,
                    &mut atmosphere.god_rays,
                );
            }
        });
    hdr_panel::calibration(ui, renderer, &mut state.calibrating);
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

fn cloud_settings(ui: &Ui, enabled: &mut bool, sky: &mut CloudSettings, clouds: &mut CloudQuality) {
    // Short labels leave the presets room to show their names.
    let column = value_column(ui, &["Light samples", "Shadow samples", "Base darkening"]);
    toggle(ui, column, "Enabled", "##clouds_enabled", enabled);
    tooltip(ui, "Clouds and their shadows. Off, they cost nothing.");
    let disabled = ui.begin_disabled_with_cond(!*enabled);
    cloud_preset(ui, column, sky);
    for (number, layer) in (1..).zip(&mut sky.layers) {
        cloud_layer(ui, column, number, layer);
    }
    cloud_wind_and_light(ui, column, sky);
    ui.separator_with_text("Quality");
    ui.text("Sky resolution");
    tooltip(
        ui,
        "Fraction of the screen width and height. Higher values sharpen cloud edges.",
    );
    for (index, (label, divisor)) in [("1/8", 8), ("1/4", 4), ("1/2", 2), ("Full", 1)]
        .into_iter()
        .enumerate()
    {
        if index > 0 {
            ui.same_line();
        }
        if ui.radio_button(
            format!("{label}##cloud_resolution"),
            clouds.resolution_divisor == divisor,
        ) {
            clouds.resolution_divisor = divisor;
        }
    }
    label(ui, column, "Ray samples");
    count(ui, "##view_steps", 12, 128, &mut clouds.view_steps);
    tooltip(ui, "More samples resolve finer shapes in the sky.");
    label(ui, column, "Light samples");
    count(ui, "##light_steps", 0, 8, &mut clouds.light_steps);
    tooltip(
        ui,
        "Samples toward the sun. Set to 0 to skip shading within clouds.",
    );
    label(ui, column, "Shadow samples");
    count(ui, "##shadow_steps", 0, 48, &mut clouds.shadow_steps);
    tooltip(
        ui,
        "Samples for cloud shadows on land and water. Set to 0 to disable them.",
    );
    drop(disabled);
    if ui.button_with_size("Reset cloud settings", [-1.0, 0.0]) {
        *enabled = true;
        *sky = CloudSettings::default();
        *clouds = CloudQuality::default();
    }
}

/// The kind of sky to start from. It reads as custom once a layer differs.
fn cloud_preset(ui: &Ui, column: f32, sky: &mut CloudSettings) {
    let mut names: Vec<&str> = PRESETS.iter().map(|preset| preset.name).collect();
    names.push(CUSTOM);
    let current = sky.preset_name();
    let mut choice = names.iter().position(|&name| name == current).unwrap_or(0);
    label(ui, column, "Cloud type");
    ui.set_next_item_width(-1.0);
    // Less padding leaves the longest name room to show whole.
    let y = ui.clone_style().frame_padding()[1];
    let padding = ui.push_style_var(StyleVar::FramePadding([2.0, y]));
    let picked = ui.combo_simple_string("##cloud_preset", &mut choice, &names);
    drop(padding);
    if picked {
        if let Some(preset) = PRESETS.get(choice) {
            sky.layers = preset.layers;
        }
    }
    tooltip(
        ui,
        "Fills both layers below, which can then be changed at will.",
    );
}

fn cloud_layer(ui: &Ui, column: f32, number: u32, layer: &mut CloudLayer) {
    let id = |name: &str| format!("##cloud_{name}_{number}");
    ui.separator_with_text(format!("Layer {number}"));
    toggle(ui, column, "Show layer", &id("shown"), &mut layer.enabled);
    let disabled = ui.begin_disabled_with_cond(!layer.enabled);
    label(ui, column, "Shape");
    let mut shape = layer.shape as usize;
    ui.set_next_item_width(-1.0);
    if ui.combo_simple_string(id("shape"), &mut shape, &Shape::NAMES) {
        layer.shape = Shape::ALL[shape];
    }
    tooltip(
        ui,
        "Heaps: cumulus. Towers: cumulonimbus. Sheet: stratus. Puffs: altocumulus. Streaks: cirrus.",
    );
    label(ui, column, "Base altitude");
    logarithmic(
        ui,
        &id("base"),
        CloudLayer::MIN_BASE_M,
        CloudLayer::MAX_BASE_M,
        "%.0f m",
        &mut layer.base_m,
    );
    tooltip(ui, "Height of the underside above sea level.");
    label(ui, column, "Thickness");
    logarithmic(
        ui,
        &id("thickness"),
        CloudLayer::MIN_THICKNESS_M,
        CloudLayer::MAX_THICKNESS_M,
        "%.0f m",
        &mut layer.thickness_m,
    );
    tooltip(ui, "From the underside to the highest tops.");
    label(ui, column, "Cloud cover");
    slider(
        ui,
        &id("cover"),
        0.0,
        CloudLayer::MAX_COVER,
        "%.2f",
        &mut layer.cover,
    );
    tooltip(ui, "How much of the sky the clouds take.");
    label(ui, column, "Density");
    slider(
        ui,
        &id("density"),
        CloudLayer::MIN_DENSITY,
        CloudLayer::MAX_DENSITY,
        "%.2f",
        &mut layer.density,
    );
    tooltip(ui, "How opaque the clouds are.");
    label(ui, column, "Size");
    logarithmic(
        ui,
        &id("size"),
        CloudLayer::MIN_SIZE_KM,
        CloudLayer::MAX_SIZE_KM,
        "%.1f km",
        &mut layer.size_km,
    );
    tooltip(
        ui,
        "Width of the pattern of the clouds. For towers, the distance between them.",
    );
    label(ui, column, "Detail");
    slider(
        ui,
        &id("detail"),
        0.0,
        CloudLayer::MAX_DETAIL,
        "%.2f",
        &mut layer.detail,
    );
    tooltip(ui, "How much finer noise eats into the shapes.");
    drop(disabled);
}

fn cloud_wind_and_light(ui: &Ui, column: f32, sky: &mut CloudSettings) {
    ui.separator_with_text("Wind and seed");
    label(ui, column, "Wind speed");
    slider(
        ui,
        "##cloud_wind_speed",
        0.0,
        CloudSettings::MAX_WIND_SPEED,
        "%.0f m/s",
        &mut sky.wind_speed,
    );
    label(ui, column, "Wind direction");
    slider(
        ui,
        "##cloud_wind_direction",
        0.0,
        360.0,
        "%.0f deg",
        &mut sky.wind_direction,
    );
    tooltip(
        ui,
        "Where the clouds drift to, from +x toward +z. It also draws out cirrus and anvils.",
    );
    label(ui, column, "Seed");
    count(
        ui,
        "##cloud_seed",
        0,
        CloudSettings::MAX_SEED,
        &mut sky.seed,
    );
    tooltip(ui, "Another seed gives another sky of the same kind.");
    if ui.button_with_size("Random seed", [-1.0, 0.0]) {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.subsec_nanos());
        sky.seed = nanos % (CloudSettings::MAX_SEED + 1);
    }
    ui.separator_with_text("Lighting");
    label(ui, column, "Silver lining");
    slider(
        ui,
        "##cloud_silver",
        0.0,
        CloudSettings::MAX_SILVER_LINING,
        "%.2f",
        &mut sky.silver_lining,
    );
    tooltip(ui, "Bright fringe of the clouds that stand near the Sun.");
    label(ui, column, "Ambient light");
    slider(
        ui,
        "##cloud_ambient",
        0.0,
        CloudSettings::MAX_AMBIENT,
        "%.2f",
        &mut sky.ambient,
    );
    tooltip(ui, "Light from the rest of the sky, which fills the shade.");
    label(ui, column, "Base darkening");
    slider(
        ui,
        "##cloud_darkening",
        0.0,
        1.0,
        "%.2f",
        &mut sky.base_darkening,
    );
    tooltip(ui, "Darkens the underside of the clouds.");
    label(ui, column, "Scattering");
    slider(
        ui,
        "##cloud_forward",
        0.0,
        CloudSettings::MAX_FORWARD_SCATTER,
        "%.2f",
        &mut sky.forward_scatter,
    );
    tooltip(
        ui,
        "How narrowly droplets send sunlight on ahead: higher brightens the clouds around the Sun.",
    );
}

fn water_settings(ui: &Ui, water: &mut WaterSettings) {
    let column = value_column(
        ui,
        &["Visibility depth", "Maximum distance", "Reflection steps"],
    );
    label(ui, column, "Absorption");
    slider(
        ui,
        "##water_absorption",
        0.0,
        4.0,
        "%.2f",
        &mut water.absorption,
    );
    tooltip(
        ui,
        "How fast the water takes the light of the bed. It takes the red first, so that shallows stay clear and depths turn blue and green.",
    );
    label(ui, column, "Visibility depth");
    logarithmic(
        ui,
        "##water_visibility",
        WaterSettings::MIN_VISIBILITY,
        WaterSettings::MAX_VISIBILITY,
        "%.1f m",
        &mut water.visibility,
    );
    tooltip(
        ui,
        "Depth at which the bed fades into the colour of deep water. Small values give a murky water, large ones a clear one.",
    );
    label(ui, column, "Deep water color");
    ui.set_next_item_width(-1.0);
    ui.color_edit3("##water_tint", &mut water.tint);
    tooltip(ui, "The light that deep water scatters back.");
    label(ui, column, "Refraction");
    slider(
        ui,
        "##water_refraction",
        0.0,
        2.0,
        "%.2f",
        &mut water.refraction,
    );
    tooltip(
        ui,
        "How far the waves shift the bed that is seen through them. Zero shows it where it lies.",
    );
    toggle(
        ui,
        column,
        "Reflect the scene",
        "##reflect",
        &mut water.reflect,
    );
    tooltip(
        ui,
        "Lakes and rivers mirror the terrain, the trees and the sky that are on screen. Off, they only mirror the sky.",
    );
    {
        let _disabled = ui.begin_disabled_with_cond(!water.reflect);
        label(ui, column, "Reflection steps");
        count(
            ui,
            "##reflection_steps",
            4,
            WaterSettings::MAX_STEPS,
            &mut water.steps,
        );
        tooltip(
            ui,
            "Steps of each reflected ray through the image. More steps find thin objects such as trees, at a higher GPU cost.",
        );
        label(ui, column, "Thickness");
        slider(
            ui,
            "##reflection_thickness",
            0.5,
            40.0,
            "%.1f m",
            &mut water.thickness,
        );
        tooltip(
            ui,
            "How far behind a surface a ray still counts as touching it. Small values lose thin objects, large ones smear the edges of what stands in front.",
        );
        label(ui, column, "Maximum distance");
        logarithmic(
            ui,
            "##reflection_distance",
            WaterSettings::MIN_DISTANCE,
            WaterSettings::MAX_DISTANCE,
            "%.0f m",
            &mut water.max_distance,
        );
        tooltip(ui, "Farthest point of the scene that a reflected ray looks for. Beyond it the water shows the sky.");
    }
    label(ui, column, "Reflection intensity");
    slider(
        ui,
        "##reflection_intensity",
        0.0,
        2.0,
        "%.2f",
        &mut water.intensity,
    );
    tooltip(
        ui,
        "Scales the mirror image. The Fresnel effect still shows more of it at grazing angles.",
    );
    if ui.button_with_size("Reset water", [-1.0, 0.0]) {
        *water = WaterSettings::default();
    }
}

fn god_ray_settings(ui: &Ui, enabled: &mut bool, rays: &mut GodRaySettings) {
    let column = value_column(ui, &["Intensity"]);
    toggle(ui, column, "Enabled", "##god_rays_enabled", enabled);
    tooltip(
        ui,
        "Beams of sunlight in the haze, shaded by the clouds and the land. Off, they cost nothing.",
    );
    let disabled = ui.begin_disabled_with_cond(!*enabled);
    label(ui, column, "Intensity");
    slider(
        ui,
        "##ray_intensity",
        0.0,
        GodRaySettings::MAX_INTENSITY,
        "%.2f",
        &mut rays.intensity,
    );
    tooltip(
        ui,
        "How much the air in the Sun glows and the air in shadow darkens.",
    );
    label(ui, column, "Samples");
    count(
        ui,
        "##ray_samples",
        0,
        GodRaySettings::MAX_SAMPLES,
        &mut rays.samples,
    );
    tooltip(
        ui,
        "Steps through the air along each view. More give finer beams at a higher GPU cost.",
    );
    drop(disabled);
    if ui.button_with_size("Reset god rays settings", [-1.0, 0.0]) {
        *enabled = true;
        *rays = GodRaySettings::default();
    }
}

fn atmosphere_settings(ui: &Ui, animation: &mut Animation, atmosphere: &mut Atmosphere) {
    let column = value_column(ui, &["Animate time of day", "Sky depth"]);
    let look = &mut atmosphere.look;
    let mut minutes = atmosphere.day_minutes as i32;
    let time = format!("{:02}:{:02}", minutes / 60, minutes % 60);
    label(ui, column, "Time of day");
    ui.set_next_item_width(-1.0);
    if ui
        .slider_config("##time", 0, 1439)
        .flags(SliderFlags::NO_INPUT)
        .display_format(format(time))
        .build(&mut minutes)
    {
        atmosphere.day_minutes = minutes as f32;
    }
    toggle(
        ui,
        column,
        "Animate time of day",
        "##animate",
        animation.time_of_day_running(),
    );
    let row =
        |name: &str, id: &str, min: f32, max: f32, unit: &str, value: &mut f32, help: &str| {
            label(ui, column, name);
            slider(ui, id, min, max, unit, value);
            tooltip(ui, help);
        };
    row(
        "Sun size",
        "##sun_size",
        LookSettings::MIN_SUN_SIZE,
        LookSettings::MAX_SUN_SIZE,
        "%.2f deg",
        &mut look.sun_size,
        "Apparent diameter of the Sun. The real one is 0.53 degrees.",
    );
    row(
        "Sun glow",
        "##sun_glow",
        0.0,
        3.0,
        "%.2f",
        &mut look.sun_glow,
        "The bright aureole that the haze scatters around the Sun.",
    );
    row(
        "Haze",
        "##haze",
        0.0,
        3.0,
        "%.2f",
        &mut look.haze,
        "How much aerosol the air holds: the aureole, and how soon the land fades into the horizon. Zero is perfectly clear air.",
    );
    row(
        "Sky depth",
        "##sky_depth",
        0.0,
        1.0,
        "%.2f",
        &mut look.sky_depth,
        "How much deeper and darker the sky is away from the Sun.",
    );
    row(
        "Curvature",
        "##curvature",
        0.0,
        LookSettings::MAX_CURVATURE,
        "%.1f",
        &mut look.curvature,
        "How round the Earth looks: 1 is its real size, which shows little from low down, and 0 is flat. The land is lit and edited the same.",
    );
    row(
        "Bloom",
        "##bloom",
        0.0,
        1.0,
        "%.2f",
        &mut look.bloom,
        "The light that a lens spreads around bright places. Zero turns it off.",
    );
    row(
        "Sun rays",
        "##starburst",
        0.0,
        LookSettings::MAX_SUN_RAYS,
        "%.2f",
        &mut look.starburst,
        "The star of rays around the Sun, shown while the Sun is in view: higher is longer, wider and brighter.",
    );
    row(
        "Ray softness",
        "##ray_softness",
        0.0,
        1.0,
        "%.2f",
        &mut look.ray_softness,
        "How soft the edges of the Sun rays are. Zero is narrow and crisp.",
    );
    row(
        "Vignette",
        "##vignette",
        0.0,
        1.0,
        "%.2f",
        &mut look.vignette,
        "Darkening of the corners of the picture.",
    );
    row(
        "Film grain",
        "##grain",
        0.0,
        1.0,
        "%.2f",
        &mut look.grain,
        "A fine grain over the picture.",
    );
    if ui.button_with_size("Reset atmosphere", [-1.0, 0.0]) {
        *look = LookSettings::default();
    }
}

fn rendering_settings(ui: &Ui, shadow_size: &mut u32, max_fps: &mut u32) {
    let column = value_column(ui, &["Shadow map size"]);
    label(ui, column, "Max FPS");
    ui.set_next_item_width(-1.0);
    ui.slider_config("##max_fps", MIN_FPS_LIMIT, MAX_FPS_LIMIT)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(format("%u FPS"))
        .build(max_fps);
    label(ui, column, "Shadow map size");
    let mut choice = SHADOW_MAP_SIZES
        .iter()
        .position(|&(size, _)| size == *shadow_size)
        .unwrap();
    let resolutions = SHADOW_MAP_SIZES.map(|(_, label)| label);
    ui.set_next_item_width(-1.0);
    if ui.combo_simple_string("##shadow_size", &mut choice, &resolutions) {
        *shadow_size = SHADOW_MAP_SIZES[choice].0;
    }
}

fn camera_settings(ui: &Ui, camera: &mut Camera) {
    let column = value_column(ui, &["Camera speed"]);
    label(ui, column, "Camera speed");
    logarithmic(
        ui,
        "##speed",
        MIN_CAMERA_SPEED_KMH,
        MAX_CAMERA_SPEED_KMH,
        "%.0f km/h",
        &mut camera.speed_kmh,
    );
}

fn grass_settings(ui: &Ui, grass: &mut GrassSettings, look: &mut GrassLook) {
    let column = value_column(ui, &["Grass draw distance"]);
    toggle(ui, column, "Enabled", "##grass_enabled", &mut grass.enabled);
    tooltip(ui, "The blades of grass. Off, they cost nothing.");
    let disabled = ui.begin_disabled_with_cond(!grass.enabled);
    label(ui, column, "Grass density");
    ui.set_next_item_width(-1.0);
    ui.slider_config("##density", 0, MAX_DENSITY_PERCENT)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(format("%u%%"))
        .build(&mut look.density_percent);
    label(ui, column, "Grass height");
    ui.set_next_item_width(-1.0);
    ui.slider_config("##height", MIN_HEIGHT_PERCENT, MAX_HEIGHT_PERCENT)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(format("%u%%"))
        .build(&mut look.height_percent);
    label(ui, column, "Grass color");
    ui.set_next_item_width(-1.0);
    ui.color_edit3("##color", &mut look.color);
    label(ui, column, "Grass draw distance");
    ui.set_next_item_width(-1.0);
    ui.slider_config("##grass_distance", MIN_DRAW_DISTANCE, MAX_DRAW_DISTANCE)
        .flags(SliderFlags::ALWAYS_CLAMP)
        .display_format(format("%.0f m"))
        .build(&mut grass.draw_distance);
    tooltip(ui, "Caps all grass geometry distances.");
    ui.spacing();
    ui.separator_with_text("LOD end distances");
    for (level, mut end) in grass.lod_ends().into_iter().enumerate() {
        let [min, max] = grass.lod_end_bounds(level);
        label(ui, column, &format!("LOD {level}"));
        ui.set_next_item_width(-1.0);
        if ui
            .slider_config(format!("##lod{level}"), min, max)
            .flags(SliderFlags::ALWAYS_CLAMP)
            .display_format(format("%.0f m"))
            .build(&mut end)
        {
            grass.set_lod_end(level, end);
        }
    }
    drop(disabled);
    if ui.button_with_size("Reset grass settings", [-1.0, 0.0]) {
        *grass = GrassSettings::default();
        *look = GrassLook::default();
    }
}
