//! The air and the sky of a map: the time of day, the look of the sun, the haze and
//! the lens, the clouds and the god rays. A map holds one, `TerrainMap::atmosphere`,
//! and the editor gives it to the renderer. CPU only, no Direct3D.

use crate::{
    clouds::{CloudLayer, CloudSettings, Shape},
    scene::{GodRaySettings, LookSettings},
    trees::params::Field,
};

/// The time of day that a new map starts at.
pub const DEFAULT_DAY_MINUTES: f32 = 9.75 * 60.0;
const MINUTES_PER_DAY: f32 = 24.0 * 60.0;

/// What the sky of a scene is made of.
#[derive(Clone, Copy, PartialEq)]
pub struct Atmosphere {
    /// Minutes since midnight, 0 to 1 440.
    pub day_minutes: f32,
    pub look: LookSettings,
    pub clouds_enabled: bool,
    pub clouds: CloudSettings,
    pub god_rays_enabled: bool,
    pub god_rays: GodRaySettings,
}

impl Default for Atmosphere {
    fn default() -> Self {
        Self {
            day_minutes: DEFAULT_DAY_MINUTES,
            look: LookSettings::default(),
            clouds_enabled: true,
            clouds: CloudSettings::default(),
            god_rays_enabled: true,
            god_rays: GodRaySettings::default(),
        }
    }
}

/// Lets a visitor see a flag as the count 0 or 1.
fn flag(v: &mut dyn FnMut(&str, Field), key: &str, value: &mut bool) {
    let mut word = u32::from(*value);
    v(key, Field::Count(&mut word, 0, 1));
    *value = word != 0;
}

impl Atmosphere {
    /// Every number of the atmosphere, in file order, with the range that it
    /// keeps to. It is the only list of them: the file and the clamping read it.
    pub fn visit(&mut self, v: &mut dyn FnMut(&str, Field)) {
        use Field::{Count, Number};
        v(
            "day_minutes",
            Number(&mut self.day_minutes, 0.0, MINUTES_PER_DAY),
        );
        let look = &mut self.look;
        v(
            "sun_size",
            Number(
                &mut look.sun_size,
                LookSettings::MIN_SUN_SIZE,
                LookSettings::MAX_SUN_SIZE,
            ),
        );
        v("sun_glow", Number(&mut look.sun_glow, 0.0, 3.0));
        v("haze", Number(&mut look.haze, 0.0, 3.0));
        v("sky_depth", Number(&mut look.sky_depth, 0.0, 1.0));
        v("bloom", Number(&mut look.bloom, 0.0, 1.0));
        v(
            "sun_rays",
            Number(&mut look.starburst, 0.0, LookSettings::MAX_SUN_RAYS),
        );
        v("ray_softness", Number(&mut look.ray_softness, 0.0, 1.0));
        v("vignette", Number(&mut look.vignette, 0.0, 1.0));
        v("grain", Number(&mut look.grain, 0.0, 1.0));
        v(
            "curvature",
            Number(&mut look.curvature, 0.0, LookSettings::MAX_CURVATURE),
        );
        flag(v, "clouds_enabled", &mut self.clouds_enabled);
        let clouds = &mut self.clouds;
        for (number, layer) in (1..).zip(&mut clouds.layers) {
            let key = |name: &str| format!("cloud_layer{number}_{name}");
            flag(v, &key("enabled"), &mut layer.enabled);
            let mut shape = layer.shape as u32;
            v(
                &key("shape"),
                Count(&mut shape, 0, Shape::ALL.len() as u32 - 1),
            );
            layer.shape = Shape::ALL[(shape as usize).min(Shape::ALL.len() - 1)];
            v(
                &key("base_m"),
                Number(
                    &mut layer.base_m,
                    CloudLayer::MIN_BASE_M,
                    CloudLayer::MAX_BASE_M,
                ),
            );
            v(
                &key("thickness_m"),
                Number(
                    &mut layer.thickness_m,
                    CloudLayer::MIN_THICKNESS_M,
                    CloudLayer::MAX_THICKNESS_M,
                ),
            );
            v(
                &key("cover"),
                Number(&mut layer.cover, 0.0, CloudLayer::MAX_COVER),
            );
            v(
                &key("density"),
                Number(
                    &mut layer.density,
                    CloudLayer::MIN_DENSITY,
                    CloudLayer::MAX_DENSITY,
                ),
            );
            v(
                &key("size_km"),
                Number(
                    &mut layer.size_km,
                    CloudLayer::MIN_SIZE_KM,
                    CloudLayer::MAX_SIZE_KM,
                ),
            );
            v(
                &key("detail"),
                Number(&mut layer.detail, 0.0, CloudLayer::MAX_DETAIL),
            );
        }
        v(
            "cloud_wind_speed",
            Number(&mut clouds.wind_speed, 0.0, CloudSettings::MAX_WIND_SPEED),
        );
        v(
            "cloud_wind_direction",
            Number(&mut clouds.wind_direction, 0.0, 360.0),
        );
        v(
            "cloud_seed",
            Count(&mut clouds.seed, 0, CloudSettings::MAX_SEED),
        );
        v(
            "cloud_silver_lining",
            Number(
                &mut clouds.silver_lining,
                0.0,
                CloudSettings::MAX_SILVER_LINING,
            ),
        );
        v(
            "cloud_ambient",
            Number(&mut clouds.ambient, 0.0, CloudSettings::MAX_AMBIENT),
        );
        v(
            "cloud_base_darkening",
            Number(&mut clouds.base_darkening, 0.0, 1.0),
        );
        v(
            "cloud_forward_scatter",
            Number(
                &mut clouds.forward_scatter,
                0.0,
                CloudSettings::MAX_FORWARD_SCATTER,
            ),
        );
        flag(v, "god_rays_enabled", &mut self.god_rays_enabled);
        let rays = &mut self.god_rays;
        v(
            "god_rays_samples",
            Count(&mut rays.samples, 0, GodRaySettings::MAX_SAMPLES),
        );
        v(
            "god_rays_intensity",
            Number(&mut rays.intensity, 0.0, GodRaySettings::MAX_INTENSITY),
        );
    }

    /// The same atmosphere with every number brought into its range.
    pub fn clamped(mut self) -> Self {
        self.visit(&mut |_, field| match field {
            Field::Number(value, min, max) => *value = value.clamp(min, max),
            Field::Count(value, min, max) => *value = (*value).clamp(min, max),
        });
        self
    }
}

/// The atmosphere as the `.rgterrain` file keeps it: the numbers of
/// `Atmosphere::visit`, in its order, one word of four bytes each (`f32`, or `u32`
/// for a count and a flag).
pub mod binary {
    use super::Atmosphere;
    use crate::trees::params::Field;

    /// The numbers of the atmosphere. A test keeps it true.
    pub const FIELDS: usize = 38;
    /// The length of the section in the file.
    pub const BYTES: usize = 4 * FIELDS;

    pub fn encode(atmosphere: &Atmosphere) -> Vec<u8> {
        let mut copy = *atmosphere;
        let mut bytes = Vec::with_capacity(BYTES);
        copy.visit(&mut |_, field| match field {
            Field::Number(value, ..) => bytes.extend(value.to_le_bytes()),
            Field::Count(value, ..) => bytes.extend(value.to_le_bytes()),
        });
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Result<Atmosphere, String> {
        if bytes.len() != BYTES {
            return Err("the atmosphere of the file has the wrong length".into());
        }
        let mut words = bytes.as_chunks::<4>().0.iter().copied();
        let mut atmosphere = Atmosphere::default();
        let mut finite = true;
        atmosphere.visit(&mut |_, field| {
            let word = words.next().unwrap_or_default();
            match field {
                Field::Number(value, ..) => {
                    *value = f32::from_le_bytes(word);
                    finite &= value.is_finite();
                }
                Field::Count(value, ..) => *value = u32::from_le_bytes(word),
            }
        });
        if !finite {
            return Err("the atmosphere of the file has a value that is not a number".into());
        }
        Ok(atmosphere.clamped())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The section has a fixed length in the file.
    #[test]
    fn the_fields_match_the_file() {
        let mut count = 0;
        Atmosphere::default().visit(&mut |_, _| count += 1);
        assert_eq!(count, binary::FIELDS);
    }

    /// An atmosphere comes back from its words, and a number that is out of range
    /// is brought back into it.
    #[test]
    fn an_atmosphere_comes_back_from_its_words() {
        let mut atmosphere = Atmosphere {
            day_minutes: 1200.0,
            ..Atmosphere::default()
        };
        atmosphere.look.haze = 2.0;
        atmosphere.clouds.layers[1].shape = Shape::Streaks;
        atmosphere.clouds.seed = 77;
        atmosphere.clouds_enabled = false;
        atmosphere.god_rays.samples = 10;
        assert!(binary::decode(&binary::encode(&atmosphere)).unwrap() == atmosphere);

        atmosphere.look.haze = 50.0;
        let back = binary::decode(&binary::encode(&atmosphere)).unwrap();
        assert_eq!(back.look.haze, 3.0);
    }
}
