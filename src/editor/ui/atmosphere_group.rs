//! The atmosphere of the scene as the Properties panel shows it: the place
//! of the Sun and the look of the sky and the lens, the clouds, the god rays and the waves
//! of the sea. They are saved in the map; how well the clouds are drawn is not, and stays in Settings.

use super::form::{Picture, Ui};
use super::panels::{count, label, logarithmic, section, slider, toggle, tooltip, value_column};
use crate::{
    atmosphere::Atmosphere,
    clouds::{CloudLayer, CloudSettings, Shape, CUSTOM, PRESETS},
    ocean::OceanSettings,
    scene::{GodRaySettings, LookSettings},
};

/// The groups of the atmosphere.
pub fn draw(ui: &Ui, atmosphere: &mut Atmosphere) {
    if section(ui, "Atmosphere", true) {
        atmosphere_settings(ui, &mut atmosphere.look);
        ground_wind(ui, atmosphere);
    }
    if section(ui, "Clouds", false) {
        clouds(ui, &mut atmosphere.clouds_enabled, &mut atmosphere.clouds);
    }
    if section(ui, "God rays", false) {
        god_rays(
            ui,
            &mut atmosphere.god_rays_enabled,
            &mut atmosphere.god_rays,
        );
    }
    if section(ui, "Ocean", false) {
        ocean(ui, &mut atmosphere.ocean);
    }
}

fn atmosphere_settings(ui: &Ui, look: &mut LookSettings) {
    let column = value_column(ui, &["Sun elevation"]);
    let row =
        |name: &str, id: &str, min: f32, max: f32, unit: &str, value: &mut f32, help: &str| {
            label(ui, column, name);
            slider(ui, id, min, max, unit, value);
            tooltip(ui, help);
        };
    row(
        "Sun elevation",
        "##sun_elevation",
        -LookSettings::MAX_SUN_ELEVATION,
        LookSettings::MAX_SUN_ELEVATION,
        "%.1f deg",
        &mut look.sun_elevation,
        "Angle of the Sun above the horizon: 0 is on the horizon, 90 straight overhead, and below 0 it is night.",
    );
    row(
        "Sun azimuth",
        "##sun_azimuth",
        0.0,
        LookSettings::MAX_SUN_AZIMUTH,
        "%.1f deg",
        &mut look.sun_azimuth,
        "Angle of the Sun around the horizon, from +x toward +z: 0 is +x, 90 is +z.",
    );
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
    if ui.wide_button("Reset atmosphere") {
        *look = LookSettings {
            sun_elevation: look.sun_elevation,
            sun_azimuth: look.sun_azimuth,
            ..LookSettings::default()
        };
    }
    tooltip(ui, "Everything in this group but the place of the Sun.");
}

fn ground_wind(ui: &Ui, atmosphere: &mut Atmosphere) {
    ui.separator("Ground wind");
    let column = value_column(ui, &["Wind direction"]);
    label(ui, column, "Wind speed");
    slider(
        ui,
        "##ground_wind_speed",
        0.0,
        Atmosphere::MAX_GROUND_WIND,
        "%.1f m/s",
        &mut atmosphere.ground_wind_speed,
    );
    tooltip(
        ui,
        "The wind near the ground, which carries smoke and other particles.",
    );
    label(ui, column, "Wind direction");
    slider(
        ui,
        "##ground_wind_direction",
        0.0,
        360.0,
        "%.0f deg",
        &mut atmosphere.ground_wind_direction,
    );
    tooltip(ui, "Where it blows to, from +x toward +z.");
}

fn clouds(ui: &Ui, enabled: &mut bool, sky: &mut CloudSettings) {
    // Short labels leave the presets room to show their names.
    let column = value_column(ui, &["Base darkening"]);
    toggle(ui, column, "Enabled", "##clouds_enabled", enabled);
    tooltip(ui, "Clouds and their shadows. Off, they cost nothing.");
    let disabled = ui.disabled(!*enabled);
    cloud_preset(ui, column, sky);
    for (number, layer) in (1..).zip(&mut sky.layers) {
        cloud_layer(ui, column, number, layer);
    }
    cloud_wind_and_light(ui, column, sky);
    drop(disabled);
    if ui.wide_button("Reset clouds") {
        *enabled = true;
        *sky = CloudSettings::default();
    }
}

/// The kind of sky to start from. It reads as custom once a layer differs.
fn cloud_preset(ui: &Ui, column: f32, sky: &mut CloudSettings) {
    let mut names: Vec<&str> = PRESETS.iter().map(|preset| preset.name).collect();
    names.push(CUSTOM);
    let current = sky.preset_name();
    let mut choice = names.iter().position(|&name| name == current).unwrap_or(0);
    label(ui, column, "Cloud type");
    let picked = ui.combo("##cloud_preset", &mut choice, &names);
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
    ui.separator(&format!("Layer {number}"));
    toggle(ui, column, "Show layer", &id("shown"), &mut layer.enabled);
    let disabled = ui.disabled(!layer.enabled);
    label(ui, column, "Shape");
    let mut shape = layer.shape as usize;
    if ui.combo(&id("shape"), &mut shape, &Shape::NAMES) {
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
    ui.separator("Wind and seed");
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
    ui.same_line();
    let random = ui.icon_button("Random seed##cloud", Picture::Dice);
    tooltip(ui, "Draw another seed.");
    if random {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.subsec_nanos());
        sky.seed = nanos % (CloudSettings::MAX_SEED + 1);
    }
    ui.separator("Lighting");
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

fn god_rays(ui: &Ui, enabled: &mut bool, rays: &mut GodRaySettings) {
    let column = value_column(ui, &["Intensity"]);
    toggle(ui, column, "Enabled", "##god_rays_enabled", enabled);
    tooltip(
        ui,
        "Beams of sunlight in the haze, shaded by the clouds and the land. Off, they cost nothing.",
    );
    let disabled = ui.disabled(!*enabled);
    label(ui, column, "Intensity");
    slider(
        ui,
        "##ray_intensity",
        0.0,
        GodRaySettings::MAX_INTENSITY,
        "%.2f",
        &mut rays.intensity,
    );
    tooltip(ui, "How much the air in the Sun glows.");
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
    if ui.wide_button("Reset god rays settings") {
        *enabled = true;
        *rays = GodRaySettings::default();
    }
}

fn ocean(ui: &Ui, sea: &mut OceanSettings) {
    let column = value_column(ui, &["Wind direction"]);
    toggle(ui, column, "Enabled", "##ocean_enabled", &mut sea.enabled);
    tooltip(
        ui,
        "Waves on the sea of the Water vista. Off, the sea is flat and they cost nothing.",
    );
    let disabled = ui.disabled(!sea.enabled);
    label(ui, column, "Wind speed");
    slider(
        ui,
        "##ocean_wind_speed",
        OceanSettings::MIN_WIND,
        OceanSettings::MAX_WIND,
        "%.1f m/s",
        &mut sea.wind_speed,
    );
    tooltip(
        ui,
        &format!(
            "The wind that raises the waves: 3 is a calm sea, 7 a breeze, 15 rough, 25 a storm. Waves here: about {:.1} m.",
            sea.significant_height()
        ),
    );
    label(ui, column, "Wind direction");
    slider(
        ui,
        "##ocean_wind_direction",
        0.0,
        360.0,
        "%.0f deg",
        &mut sea.wind_direction,
    );
    tooltip(ui, "Where the waves go, from +x toward +z.");
    label(ui, column, "Swell");
    slider(ui, "##ocean_swell", 0.0, 1.0, "%.2f", &mut sea.swell);
    tooltip(
        ui,
        "Long, regular waves with long crests, as after a far storm.",
    );
    label(ui, column, "Choppiness");
    slider(
        ui,
        "##ocean_choppiness",
        0.0,
        OceanSettings::MAX_CHOPPINESS,
        "%.2f",
        &mut sea.choppiness,
    );
    tooltip(ui, "How sharp the crests are. Zero is round waves.");
    drop(disabled);
    if ui.wide_button("Reset ocean settings") {
        *sea = OceanSettings::default();
    }
}
