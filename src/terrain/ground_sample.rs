//! Where the layers of the ground lie, worked out on the CPU for what the forest sows:
//! the rules of `ground_stack.hlsli`, which places what is drawn.

use super::{
    ground::{Ground, Layer, ALTITUDE, LAYERS, MAX_BIOMES, RULES, SLOPE},
    map::TerrainMap,
    math::smoothstep,
};
use glam::Vec2;

/// What the rules know of a place of the ground.
pub struct Place {
    xz: Vec2,
    /// By `RULES`.
    values: [f32; RULES.len()],
}

impl Place {
    /// The place at `xz`, of elevation `height`, where the ground rises by `gradient`
    /// metres a metre, with `wet`, how much of it is water and banks.
    pub fn new(xz: Vec2, height: f32, gradient: Vec2, wet: f32, water_level: f32) -> Self {
        // The part of the unit normal of the ground that lies in the plane.
        let normal = -gradient / (1.0 + gradient.length_squared()).sqrt();
        let slope = normal.length();
        let altitude = height - water_level;
        let altitude = altitude.min(altitude * (1.0 - smoothstep(0.04, 0.5, wet)));
        let mut values = [0.0; RULES.len()];
        values[ALTITUDE] = altitude;
        values[SLOPE] = slope.min(1.0).asin().to_degrees();
        Self { xz, values }
    }

    /// The place at `xz` of a map whose water stands at `water_level`, away from the
    /// banks of its water.
    pub fn of_map(map: &TerrainMap, xz: Vec2, water_level: f32) -> Self {
        let height = map.height_at(xz);
        let gradient = Vec2::new(
            map.height_at(xz + Vec2::X * 4.0) - height,
            map.height_at(xz + Vec2::Y * 4.0) - height,
        ) / 4.0;
        Self::new(xz, height, gradient, 0.0, water_level)
    }
}

/// The share of what is above the layers under it that the rules give to a layer.
fn rule_weight(layer: &Layer, place: &Place) -> f32 {
    if !layer.automatic {
        return 0.0;
    }
    let mut weight = layer.amount;
    for ((band, rule), value) in layer.rules.iter().zip(&RULES).zip(place.values) {
        let [low, full, last, gone] = rule.edges(*band);
        weight *= smoothstep(low, full, value) * (1.0 - smoothstep(last, gone, value));
    }
    weight
}

impl Ground {
    /// The share of each layer at a place, by slot: `groundShares` of the shaders. `paint`
    /// is the texel of the paint there.
    pub fn shares(&self, place: &Place, paint: [u8; 2]) -> [f32; LAYERS] {
        let mut shares = [0.0; LAYERS];
        let [painted, coverage] = paint;
        let coverage = f32::from(coverage) / 255.0;
        let mut left = 1.0 - coverage;
        for (at, layer) in self.layers.iter().enumerate().rev() {
            let weight = if at == 0 {
                1.0
            } else {
                rule_weight(layer, place)
            };
            shares[usize::from(layer.slot)] = left * weight;
            left *= 1.0 - weight;
        }
        if let Some(share) = shares.get_mut(usize::from(painted)) {
            *share += coverage;
        }
        shares
    }

    /// The layer that covers the most of the ground at a place of `map`.
    pub fn layer_at(&self, map: &TerrainMap, xz: Vec2) -> &Layer {
        let place = Place::of_map(map, xz, map.water_level);
        let shares = self.shares(&place, map.paint.at(map.side_m(), xz));
        let share = |layer: &Layer| shares[usize::from(layer.slot)];
        (self.layers.iter())
            .max_by(|a, b| share(a).total_cmp(&share(b)))
            .expect("a ground has a layer")
    }

    /// How much of the forest of each biome a place of `map` takes: the share of the
    /// ground that its layers cover there, thinned across mixed ground as the grass is,
    /// so that a little of a layer on a rock wall grows no tree.
    pub fn forest_shares(&self, map: &TerrainMap, place: &Place) -> [f32; MAX_BIOMES] {
        let shares = self.shares(place, map.paint.at(map.side_m(), place.xz));
        let mut biomes = [0.0; MAX_BIOMES];
        for layer in &self.layers {
            if let Some(biome) = layer.biome.and_then(|at| biomes.get_mut(usize::from(at))) {
                *biome += shares[usize::from(layer.slot)];
            }
        }
        biomes.map(|share| smoothstep(0.22, 0.82, share))
    }

    /// How much of the forest that the ground can take grows as conifers at a place.
    pub fn canopy_at(&self, map: &TerrainMap, place: &Place) -> f32 {
        let shares = self.forest_shares(map, place);
        (self.biomes.iter().zip(shares))
            .filter_map(|(biome, share)| {
                let biome = biome.as_ref().filter(|biome| biome.has_conifer())?;
                Some(share * biome.forest_density)
            })
            .sum()
    }
}
