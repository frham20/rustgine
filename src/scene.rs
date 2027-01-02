use crate::{
    biomes::biome::MAX_PLANTS,
    camera::{frustum_planes, Camera},
    clouds::CloudSettings,
    ecs::id::ModelId,
    ocean::OceanSettings,
    profiler::Bypass,
    renderer::MovingShadow,
    terrain::{
        ground::{Detail, Ground, Look, TilingMethod, LAYERS, MAX_BIOMES, REPEAT_M, RULES},
        quadtree::{Lod, View},
        TerrainConstants,
    },
    upscale,
};
use glam::{Mat4, Vec3};
use std::{
    f64::consts::TAU,
    sync::{Arc, LazyLock},
};

// Both wind oscillations in grass.hlsl repeat at this period.
const WIND_PERIOD: f64 = TAU / 0.65;
/// Outer radius of the farthest shadow cascade.
const SHADOW_RANGE_M: f32 = 18_000.0;
pub const SHADOW_CASCADES: usize = 4;
/// The half side of the box of a cascade, in its radii.
pub const SHADOW_BOX: f32 = 1.02;
/// Texels a side of the shadow map of what moves (`renderer/models/moving.rs`).
pub const MOVING_SHADOW_SIZE: u32 = 1024;
/// The map of the shadows of the particles, and half the width of the box around the
/// camera that it covers, in metres.
pub const PARTICLE_SHADOW_SIZE: u32 = 1024;
const PARTICLE_SHADOW_RANGE_M: f32 = 96.0;
/// How far toward the Sun and away from it the box reaches.
const PARTICLE_SHADOW_DEPTH_M: f32 = 500.0;
/// How many lights the lighting pass takes in one frame. Kept equal by hand to
/// the size of `lights` in `lighting.hlsli`.
pub const MAX_LIGHTS: usize = 32;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CloudQuality {
    pub resolution_divisor: u32,
    pub view_steps: u32,
    pub light_steps: u32,
    pub shadow_steps: u32,
}

impl Default for CloudQuality {
    fn default() -> Self {
        Self {
            resolution_divisor: 4,
            view_steps: 40,
            light_steps: 4,
            shadow_steps: 16,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct GodRaySettings {
    /// Steps of the march through the air along each view ray.
    pub samples: u32,
    pub intensity: f32,
}

impl GodRaySettings {
    pub const MAX_SAMPLES: u32 = 96;
    pub const MAX_INTENSITY: f32 = 3.0;
}

impl Default for GodRaySettings {
    fn default() -> Self {
        Self {
            samples: 32,
            intensity: 1.0,
        }
    }
}

/// Effects that can be turned off altogether. One that is off is not computed.
pub struct Effects {
    pub clouds: bool,
    pub god_rays: bool,
    /// The lights of the scene's entities.
    pub lights: bool,
    /// The particles of the effects of the scene's entities.
    pub particles: bool,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            clouds: true,
            god_rays: true,
            lights: true,
            particles: true,
        }
    }
}

/// How closely the transparent surfaces follow the order of their layers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TransparencyQuality {
    /// A weighted blend, which only approximates that order.
    Blend,
    /// Each pixel sorts its layers, up to so many; those past it are blended behind them.
    Layers8,
    Layers16,
    Layers32,
}

impl TransparencyQuality {
    pub const ALL: [Self; 4] = [Self::Blend, Self::Layers8, Self::Layers16, Self::Layers32];
    /// The most fragments that the pool can be made for.
    const MOST_FRAGMENTS: u64 = 1 << 24;

    pub fn label(self) -> &'static str {
        match self {
            Self::Blend => "Low (weighted blend)",
            Self::Layers8 => "Medium (8 layers)",
            Self::Layers16 => "High (16 layers)",
            Self::Layers32 => "Ultra (32 layers)",
        }
    }

    /// The most layers of a pixel that are sorted, none for the blend.
    pub fn layers(self) -> u32 {
        match self {
            Self::Blend => 0,
            Self::Layers8 => 8,
            Self::Layers16 => 16,
            Self::Layers32 => 32,
        }
    }

    /// The fragments that the pool holds for a scene of `size`: so many a pixel on
    /// average. What does not fit is blended.
    pub fn room(self, [width, height]: [u32; 2]) -> u32 {
        let per_pixel = u64::from(self.layers() / 4);
        (u64::from(width) * u64::from(height) * per_pixel).min(Self::MOST_FRAGMENTS) as u32
    }
}

/// How the transparent materials are drawn: seen through, in whatever order their triangles
/// come, or else opaque.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TransparencySettings {
    pub enabled: bool,
    pub quality: TransparencyQuality,
}

impl Default for TransparencySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            quality: TransparencyQuality::Layers16,
        }
    }
}

/// How the water looks: how it mirrors the rest of the scene on screen, and how
/// much of the bed it lets through.
#[derive(Clone, Copy, PartialEq)]
pub struct WaterSettings {
    pub reflect: bool,
    /// Steps of the ray through the image, before the hit is refined.
    pub steps: u32,
    /// How far behind a surface, in metres, a ray still counts as touching it.
    pub thickness: f32,
    /// Share of the mirror image that the water shows, from 0 to 2.
    pub intensity: f32,
    /// Farthest point of the scene that a ray looks for, in metres.
    pub max_distance: f32,
    /// Scale of the absorption of light by the water, which takes the red first.
    pub absorption: f32,
    /// Depth in metres at which the bed fades into the colour of deep water.
    pub visibility: f32,
    /// Colour of deep water, the light that it scatters back.
    pub tint: [f32; 3],
    /// Scale of the shift that the waves give to the bed seen through them.
    pub refraction: f32,
}

impl WaterSettings {
    pub const MAX_STEPS: u32 = 96;
    pub const MIN_DISTANCE: f32 = 100.0;
    pub const MAX_DISTANCE: f32 = 20_000.0;
    pub const MIN_VISIBILITY: f32 = 1.0;
    pub const MAX_VISIBILITY: f32 = 80.0;
}

impl Default for WaterSettings {
    fn default() -> Self {
        Self {
            reflect: true,
            steps: 40,
            thickness: 0.5,
            intensity: 1.0,
            max_distance: 8_000.0,
            absorption: 1.0,
            visibility: 14.0,
            tint: [0.012, 0.17, 0.22],
            refraction: 1.0,
        }
    }
}

/// The look of the air, the sky and the lens.
#[derive(Clone, Copy, PartialEq)]
pub struct LookSettings {
    /// Angle of the Sun above the horizon in degrees: 90 is straight overhead, and
    /// below 0 it is under the horizon.
    pub sun_elevation: f32,
    /// Angle of the Sun around the horizon in degrees, from +x toward +z, like the
    /// direction of the wind.
    pub sun_azimuth: f32,
    /// Apparent diameter of the Sun's disk in degrees. The real one is 0.53.
    pub sun_size: f32,
    /// Strength of the bright aureole that the aerosol scatters around the Sun.
    pub sun_glow: f32,
    /// Scale of the aerosol in the air: the aureole, the haze and its reach.
    pub haze: f32,
    /// How much deeper and darker the sky is away from the Sun.
    pub sky_depth: f32,
    /// Share of the light that the lens spreads around bright places.
    pub bloom: f32,
    /// Length, width and brightness of the star of rays around the Sun.
    pub starburst: f32,
    /// How soft the edges of those rays are: 0 narrow, 1 very soft.
    pub ray_softness: f32,
    /// Darkening of the corners of the picture.
    pub vignette: f32,
    /// Film grain.
    pub grain: f32,
    /// How round the Earth looks: 1 its real size, 0 flat. The land is only
    /// drawn lower with the distance; it is lit and edited flat.
    pub curvature: f32,
}

impl LookSettings {
    pub const MAX_SUN_ELEVATION: f32 = 90.0;
    pub const MAX_SUN_AZIMUTH: f32 = 360.0;
    pub const MIN_SUN_SIZE: f32 = 0.5;
    pub const MAX_SUN_SIZE: f32 = 3.0;
    pub const MAX_SUN_RAYS: f32 = 6.0;
    pub const MAX_CURVATURE: f32 = 10.0;

    /// The unit vector from the ground to the Sun.
    pub fn sun_direction(&self) -> Vec3 {
        let (up, along) = self.sun_elevation.to_radians().sin_cos();
        let (z, x) = self.sun_azimuth.to_radians().sin_cos();
        Vec3::new(along * x, up, along * z)
    }

    /// Metres that a point drops per square metre of its distance to the camera.
    pub fn drop_per_square_metre(&self) -> f32 {
        const EARTH_RADIUS_M: f32 = 6_360_000.0;
        self.curvature * 0.5 / EARTH_RADIUS_M
    }
}

impl Default for LookSettings {
    fn default() -> Self {
        Self {
            sun_elevation: 53.4,
            sun_azimuth: 212.1,
            sun_size: 1.0,
            sun_glow: 1.0,
            haze: 1.0,
            sky_depth: 0.7,
            bloom: 0.5,
            starburst: 0.5,
            ray_softness: 0.6,
            vignette: 0.4,
            grain: 0.25,
            curvature: 1.0,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct SceneOptions {
    pub grass_path: crate::grass::GrassPath,
    pub grass_full_density: bool,
}

/// The clocks of the wind: what sways in it, and the clouds that it carries.
#[derive(Clone, Copy)]
pub struct Animation {
    wind_time: f64,
    ocean_time: f64,
    cloud_wind: f64,
}

impl Animation {
    pub fn new(time: f64) -> Self {
        Self {
            wind_time: time.rem_euclid(WIND_PERIOD),
            ocean_time: time.rem_euclid(crate::ocean::PERIOD_S),
            cloud_wind: (time * 0.001).rem_euclid(2.0),
        }
    }

    pub fn advance(&mut self, seconds: f64) {
        self.wind_time = (self.wind_time + seconds).rem_euclid(WIND_PERIOD);
        self.ocean_time = (self.ocean_time + seconds).rem_euclid(crate::ocean::PERIOD_S);
        self.cloud_wind = (self.cloud_wind + seconds * 0.001).rem_euclid(2.0);
    }

    /// The clock of the waves of the sea, which wraps with them.
    pub fn ocean_time(&self) -> f64 {
        self.ocean_time
    }

    /// The clock of the clouds' drift, which wraps at 2.
    pub fn cloud_wind(&self) -> f64 {
        self.cloud_wind
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

/// A cone of light, in the world.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot {
    /// The unit direction in which it shines.
    pub direction: Vec3,
    /// The whole opening, in degrees.
    pub angle_deg: f32,
}

/// A light of the scene that the lighting pass takes into account: a point, or a
/// spot when `spot` is set.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SceneLight {
    pub position: Vec3,
    /// Linear red, green and blue.
    pub color: [f32; 3],
    /// The irradiance at one metre, in the unit of the Sun's (5 at noon).
    pub intensity: f32,
    /// Beyond it the light is nothing, in metres.
    pub range_m: f32,
    pub spot: Option<Spot>,
}

/// A model of the scene, at a place. Copies of the same model are drawn together.
#[derive(Clone, PartialEq, Debug)]
pub struct ModelInstance {
    pub model: ModelId,
    /// From the space of the model to the world.
    pub world: Mat4,
    pub cast_shadows: bool,
    /// What takes the model itself, then each of its bones, from rest to where it is now,
    /// in the space of the model; `None` at rest. The model does not leave the ball around
    /// its box by much.
    pub pose: Option<Arc<[Mat4]>>,
    /// Play may move it at any frame: its shadow is drawn apart, so that those of what
    /// stands still are kept.
    pub moving: bool,
}

/// What a frame sees, in the form that tests a box quickly and never misses
/// a box that is in view.
pub struct Sight {
    planes: [[f32; 4]; 6],
    eye: Vec3,
    /// The directions of the corners of the view.
    rays: [Vec3; 4],
}

impl Sight {
    /// Whether a box may touch the view: no side of the frustum has it wholly
    /// outside, nor does the whole box lie above or below the view, to within
    /// a few metres.
    pub fn sees_box(&self, lo: Vec3, hi: Vec3) -> bool {
        const MARGIN: f32 = 4.0;
        let above = self.eye.y > hi.y + MARGIN && self.rays.iter().all(|ray| ray.y >= 0.0);
        let below = self.eye.y < lo.y - MARGIN && self.rays.iter().all(|ray| ray.y <= 0.0);
        !above
            && !below
            && self.planes.iter().all(|&[a, b, c, d]| {
                let far = Vec3::new(
                    if a > 0.0 { hi.x } else { lo.x },
                    if b > 0.0 { hi.y } else { lo.y },
                    if c > 0.0 { hi.z } else { lo.z },
                );
                a * far.x + b * far.y + c * far.z + d >= -MARGIN
            })
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Frame {
    pub view_projection: [f32; 16],
    pub light_projection: [[f32; 16]; SHADOW_CASCADES],
    /// The layer of what moves, the last of `lightProjection` in the shaders.
    moving_projection: [f32; 16],
    pub camera: [f32; 4],
    pub sun: [f32; 4],
    pub grass: [f32; 4],
    pub output: [f32; 4],
    terrain_params: [f32; 4],
    terrain_grid: [u32; 2],
    terrain_lod: [f32; 2],
    pub fps_hud: [u32; 4],
    depth_projection: [f32; 4],
    terrain_frustum: [[f32; 4]; 6],
    shadow_ranges: [f32; SHADOW_CASCADES],
    /// Of the layer of what moves: the width of a texel in metres, zero without the
    /// layer, then the depth bias.
    moving_shadow: [f32; 4],
    pub cloud_quality: CloudQuality,
    pub god_rays: GodRaySettings,
    /// One when the user turned the blades of grass off.
    pub grass_off: u32,
    _god_rays_padding: u32,
    map_extent: [f32; 4],
    /// Steps, thickness, intensity and farthest distance of the water reflection.
    water_reflection: [f32; 4],
    /// Absorption scale, visibility depth and refraction scale.
    water_optics: [f32; 4],
    /// Colour of deep water, then 1 if any water is drawn, or 2 if open water
    /// reaches the horizon.
    water_tint: [f32; 4],
    /// Angular radius of the Sun in radians, aureole, haze and sky depth.
    look_sky: [f32; 4],
    /// Bloom, starburst, vignette and grain.
    look_lens: [f32; 4],
    /// Unused, then the softness of the Sun's rays.
    look_clouds: [f32; 4],
    /// The layers of clouds and their sky.
    cloud_params: [[f32; 4]; 9],
    light_count: u32,
    _light_padding: [u32; 3],
    /// Per light: its place and range; its colour times intensity and the cosine
    /// of the inner cone; its direction and the cosine of the outer cone, which is
    /// -2 for a point.
    lights: [[f32; 4]; 3 * MAX_LIGHTS],
    pub ground: GroundConstants,
    /// The grass of each biome.
    pub grass_biomes: [GrassBiome; MAX_BIOMES],
    /// For each biome, the blades of grass, then the plants among them.
    pub grass_species: [GrassSpecies; GRASS_SPECIES * MAX_BIOMES],
    /// How the textures are sampled: the scale of their derivatives, then the bias of
    /// their mip level (`upscale::texture_detail`). Then the pixels of the picture for one
    /// of the scene, along a side, and one unused.
    texture_detail: [f32; 4],
    /// The camera of the last frame, for its clouds to be found again, then where its
    /// eye was and which texel of four of the clouds this frame marches, below zero to
    /// march them all.
    cloud_previous: [f32; 16],
    cloud_reuse: [f32; 4],
    /// `TransparencyQuality::room`, then three unused.
    pub transparency_room: [u32; 4],
    /// From the world to the map of the shadows of the particles.
    particle_shadow_projection: [f32; 16],
    /// The half width of what that map covers in metres, zero without the map, then its
    /// depth in metres and two unused.
    particle_shadow: [f32; 4],
    /// The side of each cascade of the waves of the sea in metres, then one if the sea has
    /// waves.
    pub ocean_patch: [f32; 4],
    /// The first slice of the displacement of the sea that this frame wrote, the variance
    /// of the slope of its shortest waves, the speed of its wind and the significant height.
    pub ocean_state: [f32; 4],
    /// `view_projection` without the jitter of the upscaling. No shader reads it: it
    /// tells what stands still, and it draws what goes over the upscaled picture.
    pub steady_view_projection: [f32; 16],
}

/// What a frame leaves to the next one to reuse its clouds.
#[derive(Clone, Copy)]
pub struct CloudPast {
    view_projection: [f32; 16],
    eye: [f32; 4],
    /// Which texel of four it marched.
    phase: u32,
}

/// The vectors that say what one layer of the ground is: `GROUND_VECTORS` of
/// ground_paint.hlsli.
pub const GROUND_VECTORS: usize = 12;
/// Where the tiling of a layer is among them, then the first of the vectors of its
/// details, `DETAIL_VECTORS` for each.
const TILING_VECTOR: usize = 5;
const DETAIL_VECTOR: usize = 6;
const DETAIL_VECTORS: usize = 3;
/// The looks, as ground_paint.hlsli numbers them.
const LOOK_CHECKER: u32 = 0;
const LOOK_COLOR: u32 = 1;
const LOOK_MATERIAL: u32 = 2;
/// The roughness of a layer of a plain colour.
const PLAIN_ROUGHNESS: f32 = 0.95;
/// What `groundBiomes` says of a layer without a biome.
const NO_BIOME: u32 = 15;

/// `groundLayers` to `groundPaintSide` of `lighting.hlsli`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GroundConstants {
    /// By slot: the colour and roughness of the layer; its repeats per metre, the
    /// strength of its relief and its flags, or for a checker how much larger than its
    /// own its squares are; the edges of each of the `RULES`; its amount, the exponent
    /// of the weights of its hex tiles, a bit for each detail that may be cut into them and
    /// its look; its method of tiling,
    /// the size, turn and shift of its hex tiles. Then for each of its details: its
    /// repeats per metre and the cosine and sine of its turn; the strength of its
    /// relief, how much colour and roughness it varies and its flags; and the edges of
    /// its distances.
    pub layers: [[f32; 4]; GROUND_VECTORS * LAYERS],
    /// The slots of the stack, from the bottom up.
    order: [[u32; 4]; LAYERS / 4],
    count: u32,
    /// Bit of each slot whose layer grass grows on.
    grass: u32,
    /// Texels per side of the paint on the GPU, zero without any.
    pub paint_side: u32,
    /// Four bits for each slot: the biome of its layer, or `NO_BIOME`.
    biomes: [u32; 2],
    /// The slot of the layer that the view lights up, `LAYERS` for none.
    pub highlight: u32,
    _padding: [u32; 2],
}

/// Those of the ground of a new map, whose layers each frame would else make again.
static NEW_GROUND: LazyLock<GroundConstants> =
    LazyLock::new(|| GroundConstants::new(&Ground::default()));

impl GroundConstants {
    /// What `ground` says without its materials, whose layers take the look that
    /// they have without one.
    pub fn new(ground: &Ground) -> Self {
        let mut constants = Self {
            layers: [[0.0; 4]; GROUND_VECTORS * LAYERS],
            order: [[0; 4]; LAYERS / 4],
            count: ground.layers.len().min(LAYERS) as u32,
            grass: ground.grassy(),
            paint_side: 0,
            biomes: [u32::MAX; 2],
            highlight: LAYERS as u32,
            _padding: [0; 2],
        };
        for (place, layer) in ground.layers.iter().take(LAYERS).enumerate() {
            let slot = usize::from(layer.slot);
            constants.order[place / 4][place % 4] = slot as u32;
            let biome = layer.biome.map_or(NO_BIOME, u32::from);
            constants.biomes[slot / 8] &= !(NO_BIOME << (4 * (slot % 8)));
            constants.biomes[slot / 8] |= biome << (4 * (slot % 8));
            let out = &mut constants.layers[GROUND_VECTORS * slot..][..GROUND_VECTORS];
            let [r, g, b] = layer.tint;
            let look = match layer.look {
                Look::Checker => {
                    out[0] = [r, g, b, 0.0];
                    out[1] = [layer.repeat_m / REPEAT_M, 0.0, 0.0, 0.0];
                    LOOK_CHECKER
                }
                // A material that is not there yet, or not any more, leaves the layer
                // its checker.
                Look::Material(_) => {
                    out[0] = [r, g, b, 0.0];
                    out[1] = [1.0, 0.0, 0.0, 0.0];
                    LOOK_CHECKER
                }
                Look::Color => {
                    out[0] = [r, g, b, PLAIN_ROUGHNESS];
                    out[1] = [1.0, 1.0, 0.0, 0.0];
                    LOOK_COLOR
                }
            };
            for (rule, (band, spec)) in layer.rules.iter().zip(&RULES).enumerate() {
                out[2 + rule] = spec.edges(*band);
            }
            let amount = match layer.automatic {
                true => layer.amount,
                false => 0.0,
            };
            let tiling = layer.tiling;
            // From weights that go evenly from tile to tile to all but a hard edge.
            let exponent = (4.5 * tiling.sharpness).exp2();
            let hex = (layer.details.iter().enumerate()).fold(0, |bits, (which, detail)| {
                bits | u32::from(detail.hex) << which
            });
            out[4] = [amount, exponent, hex as f32, look as f32];
            out[TILING_VECTOR] = [
                if Bypass::HexTiles.on() {
                    TilingMethod::Shifted as u32 as f32
                } else {
                    tiling.method as u32 as f32
                },
                tiling.patch,
                tiling.rotation_deg.to_radians(),
                tiling.offset,
            ];
        }
        constants
    }

    /// Gives the layer of `slot` the material of the constants of a model: its colour
    /// and roughness, then its repeats per metre, the strength of its relief and its
    /// flags.
    pub fn wear(&mut self, slot: u8, color: [f32; 4], maps: [f32; 4]) {
        let out = &mut self.layers[GROUND_VECTORS * usize::from(slot)..][..GROUND_VECTORS];
        out[0] = color;
        out[1] = maps;
        out[4][3] = LOOK_MATERIAL as f32;
    }

    /// Lays `detail`, the one of `DETAILS` at `which`, over the layer of `slot` with the
    /// material of the constants of a model: its repeats across and down, the strength
    /// of its relief and its flags, as `wear` takes them, then its roughness.
    pub fn lay(
        &mut self,
        slot: u8,
        which: usize,
        detail: &Detail,
        [across, down, normal_strength, bits]: [f32; 4],
        roughness: f32,
    ) {
        let first = GROUND_VECTORS * usize::from(slot) + DETAIL_VECTOR + DETAIL_VECTORS * which;
        let out = &mut self.layers[first..][..DETAIL_VECTORS];
        let (sine, cosine) = detail.rotation_deg.to_radians().sin_cos();
        out[0] = [
            across / detail.repeat_m,
            down / detail.repeat_m,
            cosine,
            sine,
        ];
        out[1] = [
            detail.relief * normal_strength,
            detail.color,
            detail.roughness * roughness,
            bits,
        ];
        out[2] = detail.edges();
    }
}

/// What `grassBiomes` in lighting.hlsli holds of the grass of one biome.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GrassBiome {
    /// The linear scale of the colour of its grass, then how dense it is next to the
    /// densest grass of the map.
    pub color_density: [f32; 4],
    /// How tall it is next to the tallest, then unused.
    pub height: [f32; 4],
}

impl Default for GrassBiome {
    /// No grass, which tints nothing.
    fn default() -> Self {
        Self {
            color_density: [1.0, 1.0, 1.0, 0.0],
            height: [0.0; 4],
        }
    }
}

/// The blades of grass and each plant that can grow among them.
pub const GRASS_SPECIES: usize = 1 + MAX_PLANTS;

/// What `grassSpecies` in lighting.hlsli holds of one of them. Zeros are the plain blades.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GrassSpecies {
    /// The shape as `SHAPE_*` in grass.hlsl, the share and the cover in `0..=1`, and the
    /// size of its patches in metres.
    pub patches: [f32; 4],
    /// The height and width in metres, and the columns and rows of the atlas.
    pub size: [f32; 4],
    /// Linear, and the roughness.
    pub color: [f32; 4],
    /// The linear colour of the heart of a flower, and the strength of the relief.
    pub heart: [f32; 4],
    /// The flags of the material, as bits, and the alpha under which it is cut out.
    pub material: [f32; 4],
}

impl Frame {
    pub fn new(
        [width, height]: [u32; 2],
        camera: &Camera,
        animation: Animation,
        exposure_ev: f32,
        hdr: bool,
        white_nits: f32,
        peak_nits: f32,
    ) -> Self {
        let aspect = width as f32 / height as f32;
        // Reverse camera depth, with no far plane, so that D32_FLOAT keeps its
        // precision for world-space reconstruction on distant terrain and nothing
        // is cut at a distance. Light projections stay conventional.
        let projection = camera.lens.projection(aspect);
        let view_projection = projection * camera.view();
        Self {
            view_projection: view_projection.to_cols_array(),
            light_projection: [[0.0; 16]; SHADOW_CASCADES],
            moving_projection: [0.0; 16],
            camera: camera.eye.extend(1.0).to_array(),
            // `set_look` turns it to where the Sun stands.
            sun: Vec3::Y.extend(5.0).to_array(),
            grass: [animation.wind_time as f32, 1.0, 1.0, 1.0],
            output: [exposure_ev.exp2(), hdr as u8 as f32, white_nits, peak_nits],
            // The zeros of the terrain's fields are filled by `set_terrain`.
            terrain_params: [
                0.0,
                height as f32,
                0.5 * height as f32 * projection.y_axis.y,
                width as f32,
            ],
            terrain_grid: [0; 2],
            terrain_lod: [0.0; 2],
            fps_hud: [0; 4],
            depth_projection: [projection.z_axis.z, projection.w_axis.z, 0.0, 0.0],
            terrain_frustum: frustum_planes(view_projection).map(|plane| plane.to_array()),
            shadow_ranges: [0.0; SHADOW_CASCADES],
            moving_shadow: [0.0; 4],
            cloud_quality: CloudQuality::default(),
            god_rays: GodRaySettings::default(),
            grass_off: 0,
            _god_rays_padding: 0,
            map_extent: [0.0; 4],
            water_reflection: [0.0; 4],
            water_optics: [0.0; 4],
            water_tint: [0.0; 4],
            look_sky: [0.0; 4],
            look_lens: [0.0; 4],
            look_clouds: [0.0; 4],
            cloud_params: [[0.0; 4]; 9],
            light_count: 0,
            _light_padding: [0; 3],
            lights: [[0.0; 4]; 3 * MAX_LIGHTS],
            // The ground of a new map, until the frame takes that of the map on screen.
            ground: *NEW_GROUND,
            grass_biomes: Default::default(),
            grass_species: [GrassSpecies::default(); GRASS_SPECIES * MAX_BIOMES],
            texture_detail: [1.0, 0.0, 1.0, 0.0],
            cloud_previous: [0.0; 16],
            cloud_reuse: [0.0, 0.0, 0.0, -1.0],
            transparency_room: [0; 4],
            particle_shadow_projection: [0.0; 16],
            particle_shadow: [0.0; 4],
            ocean_patch: [0.0; 4],
            ocean_state: [0.0; 4],
            steady_view_projection: view_projection.to_cols_array(),
        }
    }

    /// Has the clouds take three texels in four from the last frame, `past`, or march
    /// them all without it. Returns what the next frame needs for that. Call it once the
    /// camera of the frame is set.
    pub fn reuse_clouds(&mut self, past: Option<CloudPast>) -> CloudPast {
        let phase = past.map_or(0, |past| (past.phase + 1) % 4);
        if let Some(past) = past {
            self.cloud_previous = past.view_projection;
            let [x, y, z, _] = past.eye;
            self.cloud_reuse = [x, y, z, phase as f32];
        }
        CloudPast {
            view_projection: self.view_projection,
            eye: self.camera,
            phase,
        }
    }

    /// Whether the clouds of the frame reuse those of the last one.
    pub fn reuses_clouds(&self) -> bool {
        self.cloud_reuse[3] >= 0.0
    }

    /// Shifts the picture of the camera by `offset` pixels of the scene, for the
    /// upscaling to see another place of each pixel at each frame, and samples the
    /// textures for a picture of `output` pixels.
    pub fn jitter(&mut self, offset: [f32; 2], output: [u32; 2]) {
        let [width, height] = self.size();
        let ndc = Vec3::new(2.0 * offset[0] / width, -2.0 * offset[1] / height, 0.0);
        let steady = Mat4::from_cols_array(&self.steady_view_projection);
        self.view_projection = (Mat4::from_translation(ndc) * steady).to_cols_array();
        let [scale, bias] = upscale::texture_detail([width as u32, height as u32], output);
        self.texture_detail = [scale, bias, output[1] as f32 / height, 0.0];
    }

    /// The frame of what goes over the upscaled picture, of `output` pixels: the same
    /// view, without the jitter.
    pub fn over_picture(&self, output: [u32; 2]) -> Self {
        let mut over = *self;
        let [width, height] = output.map(|side| side as f32);
        over.view_projection = self.steady_view_projection;
        over.terrain_params[2] *= height / self.terrain_params[1];
        over.terrain_params[1] = height;
        over.terrain_params[3] = width;
        over
    }

    /// The size of the scene, in pixels.
    pub fn size(&self) -> [f32; 2] {
        [self.terrain_params[3], self.terrain_params[1]]
    }

    /// Takes the lights that matter to this view: those whose reach touches what the
    /// camera sees, and of those the `MAX_LIGHTS` that light the camera's place
    /// most. Returns how many that matter did not fit.
    pub fn set_lights(&mut self, lights: &[SceneLight]) -> usize {
        // A margin for the round Earth, which lowers what is far.
        const MARGIN: f32 = 4.0;
        let eye = Vec3::from_array([self.camera[0], self.camera[1], self.camera[2]]);
        // The strongest, the strongest first, and in their order among those that are
        // alike. Held on the stack, as this runs at each frame.
        let mut seen: [Option<(f32, &SceneLight)>; MAX_LIGHTS] = [None; MAX_LIGHTS];
        let (mut held, mut dropped) = (0, 0);
        for light in lights.iter().filter(|light| {
            light.intensity > 0.0
                && light.range_m > 0.0
                && self.terrain_frustum.iter().all(|&[a, b, c, d]| {
                    a * light.position.x + b * light.position.y + c * light.position.z + d
                        >= -light.range_m - MARGIN
                })
        }) {
            let strength = light.intensity / (light.position.distance_squared(eye) + 1.0);
            let at = seen[..held].partition_point(|other| {
                other.is_some_and(|(other, _)| other.total_cmp(&strength).is_ge())
            });
            dropped += usize::from(held == MAX_LIGHTS);
            if at < MAX_LIGHTS {
                held = (held + 1).min(MAX_LIGHTS);
                seen[at..held].rotate_right(1);
                seen[at] = Some((strength, light));
            }
        }
        self.light_count = held as u32;
        for (slot, (_, light)) in seen.into_iter().flatten().enumerate() {
            let [r, g, b] = light.color.map(|channel| channel * light.intensity);
            let (direction, outer, inner) = match light.spot {
                Some(spot) => {
                    let half = 0.5 * spot.angle_deg.to_radians();
                    (spot.direction, half.cos(), (0.8 * half).cos())
                }
                None => (Vec3::ZERO, -2.0, -2.0),
            };
            let at = 3 * slot;
            self.lights[at] = light.position.extend(light.range_m).to_array();
            self.lights[at + 1] = [r, g, b, inner];
            self.lights[at + 2] = direction.extend(outer).to_array();
        }
        dropped
    }

    pub fn set_look(&mut self, look: LookSettings) {
        self.sun[..3].copy_from_slice(&look.sun_direction().to_array());
        self.look_sky = [
            (0.5 * look.sun_size).to_radians(),
            look.sun_glow,
            look.haze,
            look.sky_depth,
        ];
        self.look_lens = [look.bloom, look.starburst, look.vignette, look.grain];
        self.look_clouds = [0.0, look.ray_softness, 0.0, 0.0];
        self.depth_projection[2] = look.drop_per_square_metre();
    }

    /// `drift_km` is how far the wind has carried the clouds.
    pub fn set_clouds(&mut self, clouds: &CloudSettings, drift_km: [f64; 2]) {
        self.cloud_params = clouds.constants(drift_km);
    }

    /// Describes the terrain on screen and its levels of detail. A frame that is rendered needs it; one
    /// that only gives the view's matrices does not.
    pub fn set_terrain(&mut self, terrain: TerrainConstants, lod: &Lod) {
        self.terrain_params[0] = terrain.step_m;
        self.terrain_grid = [terrain.cells, lod.top];
        self.terrain_lod = [lod.reach_m, lod.near_m];
        self.depth_projection[3] = terrain.water_level;
        self.map_extent = terrain.landforms;
    }

    /// The view as a cone and a frustum, to test boxes against.
    pub fn sight(&self) -> Sight {
        let view_projection = Mat4::from_cols_array(&self.view_projection);
        let inverse = view_projection.inverse();
        let eye = Vec3::from_array([self.camera[0], self.camera[1], self.camera[2]]);
        // Reverse depth: the near plane is at 1.
        let rays = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)]
            .map(|(x, y)| inverse.project_point3(Vec3::new(x, y, 1.0)) - eye);
        Sight {
            planes: self.terrain_frustum,
            eye,
            rays,
        }
    }

    /// What sees the ground: the camera, then the shadow cascades that `cascades` picks.
    /// Only the camera sees the Earth round.
    /// What the camera sees of the ground.
    pub fn camera_view(&self) -> View {
        let eye = Vec3::from_array([self.camera[0], self.camera[1], self.camera[2]]);
        View::new(&self.view_projection, eye, self.depth_projection[2])
    }

    pub fn ground_views(
        &self,
        cascades: [bool; SHADOW_CASCADES],
    ) -> [Option<View>; 1 + SHADOW_CASCADES] {
        let eye = Vec3::from_array([self.camera[0], self.camera[1], self.camera[2]]);
        std::array::from_fn(|view| match view.checked_sub(1) {
            None => Some(self.camera_view()),
            Some(cascade) => {
                cascades[cascade].then(|| View::new(&self.light_projection[cascade], eye, 0.0))
            }
        })
    }

    /// Whether the camera may see something of a ball, which it sees lowered by the
    /// curve of the Earth.
    pub fn sees_ball(&self, center: Vec3, radius: f32) -> bool {
        let eye = Vec3::from_array([self.camera[0], self.camera[1], self.camera[2]]);
        let away = (center - eye).with_y(0.0).length_squared();
        let seen = center - Vec3::Y * (away * self.depth_projection[2]);
        self.terrain_frustum
            .iter()
            .all(|&[a, b, c, d]| a * seen.x + b * seen.y + c * seen.z + d >= -radius)
    }

    /// Sets the water of this frame. `drawn` is whether any water is on the map,
    /// and `open` whether the map stands in a sea.
    pub fn set_water(&mut self, water: WaterSettings, drawn: bool, open: bool) {
        self.water_reflection = [
            if water.reflect {
                water.steps as f32
            } else {
                0.0
            },
            water.thickness,
            water.intensity,
            water.max_distance,
        ];
        self.water_optics = [water.absorption, water.visibility, water.refraction, 0.0];
        let [r, g, b] = water.tint;
        self.water_tint = [r, g, b, if open { 2.0 } else { drawn as u32 as f32 }];
    }

    /// Says that the sea of this frame has waves: which slice of their textures the frame
    /// wrote, the slope variance of the waves that those do not hold, and what turns a place
    /// into the texture coordinates of the depth of the water beyond the map.
    pub fn set_ocean(
        &mut self,
        settings: &OceanSettings,
        current: u32,
        fine_variance: f32,
        shore_scale: f32,
    ) {
        let [a, b, c] = crate::ocean::PATCH_M;
        self.ocean_patch = [a, b, c, shore_scale];
        self.ocean_state = [
            current as f32,
            fine_variance,
            settings.wind_speed,
            settings.significant_height(),
        ];
    }

    /// Sets the layer of what moves, if there is one.
    pub fn set_moving_shadow(&mut self, shadow: Option<&MovingShadow>) {
        if let Some(shadow) = shadow {
            self.moving_projection = shadow.projection.to_cols_array();
            self.moving_shadow = [shadow.texel_m, shadow.bias, 0.0, 0.0];
        }
    }

    /// The space in which the shadows are drawn: it looks along the light.
    pub fn light_basis(&self) -> Mat4 {
        let sun = Vec3::from_array([self.sun[0], self.sun[1], self.sun[2]]);
        let up = if sun.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
        Mat4::look_to_rh(Vec3::ZERO, -sun, up)
    }

    /// The camera in that space: the cascades are boxes around it.
    pub fn light_center(&self) -> Vec3 {
        let [x, y, z, _] = self.camera;
        self.light_basis().transform_point3(Vec3::new(x, y, z))
    }

    /// Makes the box of the map of the shadows of the particles, around the camera and
    /// along the Sun. Nothing is shaded by particles in a frame without this, nor while
    /// the Sun is down.
    pub fn set_particle_shadow(&mut self) {
        if self.sun[1] <= 0.02 {
            return;
        }
        let center = self.light_center();
        let extent = PARTICLE_SHADOW_RANGE_M;
        // Snapped to its texels, so that they stay still while the camera moves.
        let texel = 2.0 * extent / PARTICLE_SHADOW_SIZE as f32;
        let x = (center.x / texel).round() * texel;
        let y = (center.y / texel).round() * texel;
        let projection = Mat4::orthographic_rh(
            x - extent,
            x + extent,
            y - extent,
            y + extent,
            -center.z - PARTICLE_SHADOW_DEPTH_M,
            -center.z + PARTICLE_SHADOW_DEPTH_M,
        );
        self.particle_shadow_projection = (projection * self.light_basis()).to_cols_array();
        self.particle_shadow = [extent, 2.0 * PARTICLE_SHADOW_DEPTH_M, 0.0, 0.0];
    }

    /// Whether the frame has a map of the shadows of the particles.
    pub fn shades_by_particles(&self) -> bool {
        self.particle_shadow[0] > 0.0
    }

    /// Whether a ball of `radius` at `centre` can be in that map.
    pub fn in_particle_shadow(&self, centre: Vec3, radius: f32) -> bool {
        if !self.shades_by_particles() {
            return false;
        }
        let projection = Mat4::from_cols_array(&self.particle_shadow_projection);
        let at = projection.project_point3(centre);
        at.x.abs().max(at.y.abs()) <= 1.0 + radius / self.particle_shadow[0]
    }

    /// The outer radius of each shadow cascade, in metres.
    pub fn shadow_ranges(&self) -> [f32; SHADOW_CASCADES] {
        self.shadow_ranges
    }

    pub fn configure_scenery(&mut self, shadow_size: u32) {
        // Beyond the last cascade the ground is lit as if nothing shaded it. The
        // haze has taken over by then: it hides all but 3 % of the ground at
        // this distance, even in clear valley air.
        self.shadow_ranges = [120.0, 650.0, 3_200.0, SHADOW_RANGE_M];
        let basis = self.light_basis();
        let center = self.light_center();
        for (matrix, radius) in self.light_projection.iter_mut().zip(self.shadow_ranges) {
            // Snap in a fixed light basis so camera motion and rotation keep texels stable.
            let extent = radius * SHADOW_BOX;
            let texel = 2.0 * extent / shadow_size as f32;
            let x = (center.x / texel).round() * texel;
            let y = (center.y / texel).round() * texel;
            // Leave room toward the sun for ridges casting into a nearby slice.
            let projection = Mat4::orthographic_rh(
                x - extent,
                x + extent,
                y - extent,
                y + extent,
                -center.z - extent - 3500.0,
                -center.z + extent,
            );
            *matrix = (projection * basis).to_cols_array();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(position: Vec3, intensity: f32) -> SceneLight {
        SceneLight {
            position,
            color: [1.0; 3],
            intensity,
            range_m: 20.0,
            spot: None,
        }
    }

    /// The frame takes the lights that reach what the camera sees, the strongest
    /// 32 of them, and counts the rest.
    #[test]
    fn the_frame_keeps_the_strongest_lights_in_view() {
        let camera = Camera::start(1000.0, 0.0);
        let mut frame = Frame::new(
            [1280, 720],
            &camera,
            Animation::new(0.0),
            0.0,
            false,
            80.0,
            80.0,
        );
        let ahead = camera.eye + camera.forward() * 100.0;
        let mut lights: Vec<SceneLight> = (0..40)
            .map(|i| light(ahead + Vec3::X * i as f32, 10.0 + i as f32))
            .collect();
        // Behind the camera, out of reach of the view.
        lights.push(light(camera.eye - camera.forward() * 500.0, 1000.0));
        // In view, but with no light to give.
        lights.push(light(ahead, 0.0));
        let dropped = frame.set_lights(&lights);
        assert_eq!((frame.light_count as usize, dropped), (MAX_LIGHTS, 8));
        // The weakest of the lights in view were the ones left out.
        let weakest = (0..MAX_LIGHTS)
            .map(|slot| frame.lights[3 * slot + 1][0])
            .fold(f32::MAX, f32::min);
        assert!(weakest >= 10.0 + 8.0 - 1e-3, "{weakest}");
        assert!(frame.set_lights(&[]) == 0 && frame.light_count == 0);
    }
}
