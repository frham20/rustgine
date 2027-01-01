//! The Settings panel: the rendering, camera and water settings of the editor, a
//! docked panel made of collapsible groups. What belongs to the scene, such as its
//! sky, is in the Properties panel.

use super::{
    form::{Panel, Scale, Ui},
    hdr_panel,
    panels::{count, label, logarithmic, section, slider, toggle, tooltip, value_column},
    view_panel::{MAX_CAMERA_SPEED_KMH, MIN_CAMERA_SPEED_KMH},
    Shell,
};
use crate::{
    camera::Camera,
    dof::{
        Aperture, DofQuality, DofSettings, MAX_BLUR, MAX_DISTANCE_M, MAX_ROTATION, MAX_TRANSITION,
        MIN_BLUR, MIN_DISTANCE_M,
    },
    fps::{DEFAULT_FPS_LIMIT, MAX_FPS_LIMIT, MIN_FPS_LIMIT},
    grass::{GrassSettings, MAX_DRAW_DISTANCE, MIN_DRAW_DISTANCE},
    renderer::{Renderer, SHADOW_MAP_SIZES},
    scene::{CloudQuality, TransparencyQuality, TransparencySettings, WaterSettings},
    terrain::quadtree::Lod,
    upscale::{UpscaleMode, MAX_SHARPNESS},
};

/// What the panel keeps between frames. The values themselves live in the
/// renderer and the camera.
pub struct SettingsState {
    shadow_resize_failed: bool,
    cloud_resize_failed: bool,
    transparency_failed: bool,
    pub max_fps: u32,
    /// Whether the HDR calibration window is open.
    calibrating: bool,
    /// Whether the editor listens for clients of the Model Context Protocol.
    pub mcp: bool,
    /// Where the server listens, or why it does not.
    pub mcp_status: String,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            shadow_resize_failed: false,
            cloud_resize_failed: false,
            transparency_failed: false,
            max_fps: DEFAULT_FPS_LIMIT,
            calibrating: false,
            mcp: true,
            mcp_status: String::new(),
        }
    }
}

impl SettingsState {
    /// The most frames per second that the editor draws.
    pub fn max_fps(&self) -> u32 {
        self.max_fps
    }
}

/// Draws the panel window, once per frame, and applies what it changed. The sky
/// of the map and the grass of its biome are in the Properties panel.
pub fn draw(ui: &Ui, shell: &mut Shell, renderer: &mut Renderer) {
    let mut shadow_size = renderer.shadow_size();
    let mut clouds = renderer.cloud_quality();
    let mut transparency = renderer.transparency();
    let state = &mut shell.settings;
    let camera = &mut shell.camera;
    ui.panel(Panel::Settings, || {
        if section(ui, "Rendering", true) {
            let detail = renderer.terrain_detail();
            rendering_settings(ui, &mut shadow_size, detail, &mut state.max_fps);
            upscaling_settings(ui, renderer);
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
        if section(ui, "Depth of field", false) {
            dof_settings(ui, renderer.dof());
        }
        if section(ui, "Cloud quality", false) {
            cloud_quality_settings(ui, &mut clouds);
            if state.cloud_resize_failed {
                ui.text_wrapped("Could not allocate the selected cloud resolution.");
            }
        }
        if section(ui, "Grass", false) {
            if let Some(grass) = renderer.grass_settings() {
                grass_settings(ui, grass);
            } else {
                ui.text_dim("Grass rendering is disabled");
            }
        }
        if section(ui, "Lights", false) {
            lights_settings(ui, &mut renderer.effects().lights);
        }
        if section(ui, "Particles", false) {
            particle_settings(ui, &mut renderer.effects().particles);
        }
        if section(ui, "Transparency", false) {
            transparency_settings(ui, &mut transparency);
            if state.transparency_failed {
                ui.text_wrapped("Could not change the quality of the transparency.");
            }
        }
        if section(ui, "Water", false) {
            water_settings(ui, renderer.water());
        }
        if section(ui, "MCP server", false) {
            mcp_settings(ui, &mut state.mcp, &state.mcp_status);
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
    if transparency != renderer.transparency() {
        let result = unsafe { renderer.set_transparency(transparency) };
        state.transparency_failed = result.is_err();
        if let Err(error) = result {
            eprintln!("Transparency change failed: {error}");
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

/// The server by which Claude Code and other programs act on the editor.
fn mcp_settings(ui: &Ui, enabled: &mut bool, status: &str) {
    let column = value_column(ui, &["Enabled"]);
    toggle(ui, column, "Enabled", "##mcp_enabled", enabled);
    tooltip(
        ui,
        "Lets programs on this computer, such as Claude Code, read and edit what is open \
         through the Model Context Protocol.",
    );
    if !status.is_empty() {
        ui.text_wrapped(status);
    }
}

/// The lights of the entities in the lighting pass.
fn lights_settings(ui: &Ui, enabled: &mut bool) {
    let column = value_column(ui, &["Enabled"]);
    toggle(ui, column, "Enabled", "##lights_enabled", enabled);
    tooltip(
        ui,
        "The Point and Spot lights of the entities light the ground, the trees and the \
         grass, 32 at most per frame, with no shadows. Off, they cost nothing.",
    );
}

fn particle_settings(ui: &Ui, enabled: &mut bool) {
    let column = value_column(ui, &["Enabled"]);
    toggle(ui, column, "Enabled", "##particles_enabled", enabled);
    tooltip(
        ui,
        "The particles of the effects of the entities, moved and drawn by the GPU. Off, \
         they cost nothing.",
    );
}

/// How the transparent materials are drawn, which depends on the machine and not on the
/// map.
fn transparency_settings(ui: &Ui, transparency: &mut TransparencySettings) {
    let column = value_column(ui, &["Enabled", "Quality"]);
    toggle(
        ui,
        column,
        "Enabled",
        "##transparency_enabled",
        &mut transparency.enabled,
    );
    tooltip(
        ui,
        "Materials marked as transparent are seen through, in whatever order their \
         triangles come. Off, they are opaque and this costs nothing.",
    );
    let _off = ui.disabled(!transparency.enabled);
    label(ui, column, "Quality");
    let mut choice = transparency.quality as usize;
    if ui.combo(
        "##transparency_quality",
        &mut choice,
        &TransparencyQuality::ALL.map(TransparencyQuality::label),
    ) {
        transparency.quality = TransparencyQuality::ALL[choice];
    }
    tooltip(
        ui,
        "How many layers of a pixel are put in order, at the cost of video memory and GPU \
         time. Low only approximates their order, for the least of both. Nothing is spent \
         while no transparent surface is seen.",
    );
}

/// How well the clouds are drawn, which depends on the machine and not on the map.
fn cloud_quality_settings(ui: &Ui, clouds: &mut CloudQuality) {
    let column = value_column(ui, &["Shadow samples"]);
    let resolutions = [("1/8", 8), ("1/4", 4), ("1/2", 2), ("Full", 1)];
    let mut choice = resolutions
        .iter()
        .position(|&(_, divisor)| divisor == clouds.resolution_divisor)
        .unwrap_or(0);
    label(ui, column, "Sky resolution");
    if ui.combo(
        "##cloud_resolution",
        &mut choice,
        &resolutions.map(|(name, _)| name),
    ) {
        clouds.resolution_divisor = resolutions[choice].1;
    }
    tooltip(
        ui,
        "Fraction of the screen width and height. Higher values sharpen cloud edges.",
    );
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
    if ui.wide_button("Reset cloud quality") {
        *clouds = CloudQuality::default();
    }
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
    ui.color("##water_tint", &mut water.tint);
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
        let _disabled = ui.disabled(!water.reflect);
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
    if ui.wide_button("Reset water") {
        *water = WaterSettings::default();
    }
}

fn rendering_settings(ui: &Ui, shadow_size: &mut u32, detail: &mut u32, max_fps: &mut u32) {
    let column = value_column(ui, &["Shadow map size"]);
    label(ui, column, "Max FPS");
    ui.count(
        "##max_fps",
        [MIN_FPS_LIMIT, MAX_FPS_LIMIT],
        "%u FPS",
        max_fps,
    );
    label(ui, column, "Shadow map size");
    let mut choice = SHADOW_MAP_SIZES
        .iter()
        .position(|&(size, _)| size == *shadow_size)
        .unwrap();
    let resolutions = SHADOW_MAP_SIZES.map(|(_, label)| label);
    if ui.combo("##shadow_size", &mut choice, &resolutions) {
        *shadow_size = SHADOW_MAP_SIZES[choice].0;
    }
    label(ui, column, "Terrain detail");
    count(
        ui,
        "##terrain_detail",
        Lod::MIN_DETAIL,
        Lod::MAX_DETAIL,
        detail,
    );
    tooltip(
        ui,
        "How many cells of the map around the camera are drawn whole. Beyond, the cells \
         double in size each time the distance does. Higher values keep small relief \
         farther away, for more triangles.",
    );
}

/// The scene drawn with fewer pixels than the picture, which FSR makes from them.
fn upscaling_settings(ui: &Ui, renderer: &mut Renderer) {
    let column = value_column(ui, &["Shadow map size"]);
    let missing = renderer.upscaling_missing().map(str::to_owned);
    let mut upscale = *renderer.upscaling();
    {
        let _disabled = ui.disabled(missing.is_some());
        label(ui, column, "Upscaling");
        let mut choice = upscale.mode as usize;
        if ui.combo(
            "##upscaling",
            &mut choice,
            &UpscaleMode::ALL.map(UpscaleMode::label),
        ) {
            upscale.mode = UpscaleMode::ALL[choice];
        }
        tooltip(
            ui,
            "AMD FidelityFX Super Resolution. The scene is drawn with fewer pixels, and the \
             picture is built from them over several frames, which also smooths its edges. \
             Native draws every pixel and only smooths.",
        );
        let _sharpness = ui.disabled(upscale.mode == UpscaleMode::Off);
        label(ui, column, "Sharpness");
        slider(
            ui,
            "##upscaling_sharpness",
            0.0,
            MAX_SHARPNESS,
            "%.2f",
            &mut upscale.sharpness,
        );
        tooltip(
            ui,
            "Sharpens the upscaled picture. Zero leaves it as it is.",
        );
    }
    if let Some(reason) = missing {
        ui.text_wrapped(format!("Upscaling is not available: {reason}."));
    } else if let Some((version, [width, height])) = renderer.upscaled() {
        ui.text_dim(format!("FSR {version}, drawn at {width} x {height}"));
    }
    *renderer.upscaling() = upscale;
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

/// The blur of what is out of focus: nearer than one distance, or farther than another.
fn dof_settings(ui: &Ui, dof: &mut DofSettings) {
    let column = value_column(ui, &["Near distance"]);
    toggle(ui, column, "Enabled", "##dof_enabled", &mut dof.enabled);
    tooltip(
        ui,
        "Blurs what is out of focus, with the bokeh of a lens. Off, it costs nothing.",
    );
    let disabled = ui.disabled(!dof.enabled);
    label(ui, column, "Near distance");
    if ui.slider(
        "##dof_near",
        [MIN_DISTANCE_M, MAX_DISTANCE_M],
        Scale::Logarithmic,
        "%.1f m",
        &mut dof.near_distance,
    ) {
        dof.far_distance = dof.far_distance.max(dof.near_distance);
    }
    tooltip(ui, "What is nearer than this along the view is blurred.");
    label(ui, column, "Far distance");
    if ui.slider(
        "##dof_far",
        [MIN_DISTANCE_M, MAX_DISTANCE_M],
        Scale::Logarithmic,
        "%.1f m",
        &mut dof.far_distance,
    ) {
        dof.near_distance = dof.near_distance.min(dof.far_distance);
    }
    tooltip(
        ui,
        "What is farther than this is blurred. All between the two distances is sharp.",
    );
    label(ui, column, "Transition");
    slider(
        ui,
        "##dof_transition",
        0.0,
        MAX_TRANSITION,
        "%.0f %%",
        &mut dof.transition,
    );
    tooltip(
        ui,
        "How smoothly the blur comes in past the two distances. At 100 %, it is full at half \
         the near distance and at twice the far one. At 0 %, it starts at once.",
    );
    label(ui, column, "Blur size");
    slider(
        ui,
        "##dof_blur",
        MIN_BLUR,
        MAX_BLUR,
        "%.1f %%",
        &mut dof.blur,
    );
    tooltip(
        ui,
        "The radius of the full blur, as a share of the height of the view.",
    );
    label(ui, column, "Aperture");
    let mut choice = dof.aperture as usize;
    if ui.combo(
        "##dof_aperture",
        &mut choice,
        &Aperture::ALL.map(Aperture::label),
    ) {
        dof.aperture = Aperture::ALL[choice];
    }
    tooltip(
        ui,
        "The shape of the hole of the lens, which out of focus lights take.",
    );
    {
        let _round = ui.disabled(dof.aperture == Aperture::Round);
        label(ui, column, "Rotation");
        slider(
            ui,
            "##dof_rotation",
            0.0,
            MAX_ROTATION,
            "%.0f deg",
            &mut dof.rotation,
        );
        tooltip(ui, "Turns the blades of the aperture.");
    }
    label(ui, column, "Quality");
    let mut choice = dof.quality as usize;
    if ui.combo(
        "##dof_quality",
        &mut choice,
        &DofQuality::ALL.map(DofQuality::label),
    ) {
        dof.quality = DofQuality::ALL[choice];
    }
    tooltip(
        ui,
        "More samples make smoother disks, at a higher GPU cost.",
    );
    drop(disabled);
    if ui.wide_button("Reset depth of field") {
        *dof = DofSettings::default();
    }
}

fn grass_settings(ui: &Ui, grass: &mut GrassSettings) {
    let column = value_column(ui, &["Grass draw distance"]);
    toggle(ui, column, "Enabled", "##grass_enabled", &mut grass.enabled);
    tooltip(ui, "The blades of grass. Off, they cost nothing.");
    let disabled = ui.disabled(!grass.enabled);
    label(ui, column, "Grass draw distance");
    ui.slider(
        "##grass_distance",
        [MIN_DRAW_DISTANCE, MAX_DRAW_DISTANCE],
        Scale::Linear,
        "%.0f m",
        &mut grass.draw_distance,
    );
    tooltip(ui, "Caps all grass geometry distances.");
    ui.space();
    ui.separator("LOD end distances");
    for (level, mut end) in grass.lod_ends().into_iter().enumerate() {
        let [min, max] = grass.lod_end_bounds(level);
        label(ui, column, &format!("LOD {level}"));
        if ui.slider(
            &format!("##lod{level}"),
            [min, max],
            Scale::Linear,
            "%.0f m",
            &mut end,
        ) {
            grass.set_lod_end(level, end);
        }
    }
    drop(disabled);
    if ui.wide_button("Reset grass settings") {
        *grass = GrassSettings::default();
    }
}
