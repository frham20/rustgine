//! Which layers of the ground lie at a place, as `ground_stack.hlsli` works it out for
//! what is drawn: the CPU needs it too, to grow at each place the forest of the biome of
//! the layer that lies there. Keep the two alike.

use super::{
    ground::{edges, Ground, ALTITUDE, LAYERS, MOISTURE, RELIEF, RULES, SLOPE},
    map::TerrainMap,
    math::smoothstep,
    water::Water,
};
use glam::Vec2;

/// The share of each layer, by slot.
pub type Shares = [f32; LAYERS];

/// The reaches of the samples around a place that its relief is read from, in metres:
/// those of the landform map of a terrain of 5 km.
pub const NEAR_M: f32 = 3.0 * 5_000.0 / 256.0;
pub const FAR_M: f32 = 8.0 * 5_000.0 / 256.0;

/// How sheltered a place is, and how much scree comes down to it from a cliff, both from
/// 0 to 1. `near` and `far` give the elevations at `NEAR_M` and `FAR_M`, or about, times
/// a direction of one or of the square root of two.
pub fn relief(
    center: f32,
    (near_m, far_m): (f32, f32),
    near: impl Fn(i32, i32) -> f32,
    far: impl Fn(i32, i32) -> f32,
) -> (f32, f32) {
    let mut hollow = 0.0;
    let mut cliff = 0.0_f32;
    for (dx, dz) in [
        (1, 0),
        (-1, 0),
        (0, 1),
        (0, -1),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
    ] {
        let length = (dx as f32).hypot(dz as f32);
        let mid = near(dx, dz);
        let high = far(dx, dz);
        hollow +=
            0.55 * (mid - center) / (length * near_m) + 0.45 * (high - center) / (length * far_m);
        if mid > center {
            cliff = cliff.max((high - mid) / (length * (far_m - near_m)));
        }
    }
    (
        smoothstep(-0.04, 0.20, hollow / 8.0),
        smoothstep(0.47, 1.02, cliff),
    )
}

/// What the rules know of a place of the ground: `GroundPlace` of the shader.
#[derive(Clone, Copy)]
pub struct Place {
    xz: Vec2,
    /// By `RULES`.
    values: [f32; RULES.len()],
}

impl Place {
    /// The place at `xz`, at the elevation `y`, where the ground rises by `gradient`
    /// metres a metre along x and z. `wet` is the share of water and of its banks there,
    /// `relief` what `relief` gives.
    pub fn new(
        xz: Vec2,
        y: f32,
        gradient: Vec2,
        water_level: f32,
        wet: f32,
        (shelter, source): (f32, f32),
    ) -> Self {
        // The part of the normal of the ground that lies along x and z.
        let normal = -gradient / (1.0 + gradient.length_squared()).sqrt();
        let slope = normal.length();
        let upland = smoothstep(water_level + 280.0, water_level + 650.0, y);
        let aspect = normal.dot(Vec2::new(-0.67, 0.50).normalize());
        let drainage = mottling(xz * 0.012);
        let moisture = 0.72 * (1.0 - upland)
            + 0.24 * (1.0 - (2.5 * slope * (0.55 + (0.92 - 0.55) * upland)).clamp(0.0, 1.0))
            + 0.42 * (drainage - 0.5)
            - 0.20 * aspect;
        // The banks of the rivers and of the lakes count as at the water.
        let above = y - water_level;
        let mut values = [0.0; RULES.len()];
        values[ALTITUDE] = above.min(above * (1.0 - smoothstep(0.04, 0.5, wet)));
        values[SLOPE] = slope.min(1.0).asin().to_degrees();
        values[MOISTURE] = moisture.clamp(0.0, 1.0);
        values[RELIEF] = (0.7 * shelter).max(source);
        Self { xz, values }
    }
}

/// The numbers of the layers of a ground, as the shader has them.
pub struct Rules {
    /// From the top of the stack down, the layer at the bottom last.
    layers: Vec<LayerRules>,
}

struct LayerRules {
    slot: usize,
    amount: f32,
    edges: [[f32; 4]; RULES.len()],
    /// The patches per metre and their strength.
    patches: (f32, f32),
}

impl Rules {
    pub fn new(ground: &Ground) -> Self {
        let layers = ground
            .layers
            .iter()
            .rev()
            .map(|layer| LayerRules {
                slot: usize::from(layer.slot),
                amount: if layer.automatic { layer.amount } else { 0.0 },
                edges: std::array::from_fn(|rule| edges(layer.rules[rule], &RULES[rule])),
                patches: (1.0 / layer.patches.size_m, layer.patches.strength),
            })
            .collect();
        Self { layers }
    }

    /// Whether some layer is placed by the relief, which takes many samples to know.
    pub fn use_relief(&self) -> bool {
        self.layers
            .iter()
            .any(|layer| layer.amount > 0.0 && layer.edges[RELIEF] != edges(None, &RULES[RELIEF]))
    }

    /// The share that the rules give to each layer at `p` of a map, without the paint,
    /// with the water of the map if it is worked out.
    pub fn at(&self, map: &TerrainMap, water_level: f32, water: Option<&Water>, p: Vec2) -> Shares {
        let y = map.height_at(p);
        let step = map.step_m.max(1.0);
        let height = |dx: f32, dz: f32| map.height_at(p + Vec2::new(dx, dz));
        let gradient = Vec2::new(
            height(step, 0.0) - height(-step, 0.0),
            height(0.0, step) - height(0.0, -step),
        ) / (2.0 * step);
        let wet = water.map_or(0.0, |water| water.cover_at(map, p, 8.0));
        let around = if self.use_relief() {
            let sample =
                |reach: f32| move |dx: i32, dz: i32| height(dx as f32 * reach, dz as f32 * reach);
            relief(y, (NEAR_M, FAR_M), sample(NEAR_M), sample(FAR_M))
        } else {
            (0.0, 0.0)
        };
        self.shares(&Place::new(p, y, gradient, water_level, wet, around))
    }

    /// The share that the rules give to each layer at `place`, without the paint. They
    /// add up to 1.
    pub fn shares(&self, place: &Place) -> Shares {
        let mut shares = [0.0; LAYERS];
        let mut left = 1.0;
        for (above, layer) in self.layers.iter().enumerate() {
            // The layer at the bottom takes all that is left.
            let weight = if above + 1 == self.layers.len() {
                1.0
            } else {
                layer.weight(place)
            };
            shares[layer.slot] = left * weight;
            left *= 1.0 - weight;
        }
        shares
    }
}

impl LayerRules {
    fn weight(&self, place: &Place) -> f32 {
        let mut weight = self.amount;
        if weight <= 0.0 {
            return 0.0;
        }
        for (&value, &[a, b, c, d]) in place.values.iter().zip(&self.edges) {
            weight *= smoothstep(a, b, value) * (1.0 - smoothstep(c, d, value));
        }
        let (per_metre, strength) = self.patches;
        if weight <= 0.0 || strength <= 0.0 {
            return weight;
        }
        let shift = Vec2::new(17.0, 83.0) * (self.slot + 1) as f32;
        let patches = mottling(place.xz * per_metre + shift);
        weight * (1.0 + (smoothstep(0.35, 0.65, patches) - 1.0) * strength)
    }
}

/// The share of each layer at `p` of a map: what the rules give, and the paint over it.
pub fn shares_at(
    map: &TerrainMap,
    rules: &Rules,
    water_level: f32,
    water: Option<&Water>,
    p: Vec2,
) -> Shares {
    let [layer, cover] = map.paint.at(map.side_m(), p);
    let painted = f32::from(cover) / 255.0;
    let mut shares = rules
        .at(map, water_level, water, p)
        .map(|share| share * (1.0 - painted));
    if let Some(share) = shares.get_mut(usize::from(layer)) {
        *share += painted;
    }
    shares
}

/// The layer that covers the most of the ground at `p` of a map, by its slot.
pub fn layer_at(map: &TerrainMap, p: Vec2) -> u8 {
    let rules = Rules::new(&map.ground);
    let shares = shares_at(map, &rules, map.water_level, None, p);
    let most = (0..LAYERS).max_by(|&a, &b| shares[a].total_cmp(&shares[b]));
    most.map_or(0, |slot| slot as u8)
}

fn frac(v: f32) -> f32 {
    v - v.floor()
}

/// `terrainHash` of the shader.
fn hash(lattice: Vec2) -> f32 {
    let p = [
        frac(lattice.x * 0.1031),
        frac(lattice.y * 0.1030),
        frac(lattice.x * 0.0973),
    ];
    let shift = p[0] * (p[1] + 33.33) + p[1] * (p[0] + 33.33) + p[2] * (p[2] + 33.33);
    let [x, y, z] = p.map(|v| v + shift);
    frac((x + y) * z)
}

/// `mottling` of the shader: a smooth noise of one cell a unit, from 0 to 1.
fn mottling(p: Vec2) -> f32 {
    let lattice = p.floor();
    let f = p - lattice;
    let f = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let near = lerp(hash(lattice), hash(lattice + Vec2::X), f.x);
    let far = lerp(hash(lattice + Vec2::Y), hash(lattice + Vec2::ONE), f.x);
    lerp(near, far, f.y)
}
