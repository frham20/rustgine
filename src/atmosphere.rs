//! The air and the sky of a map: where the Sun stands and how it looks, the haze
//! and the lens, the clouds, the god rays and the wind on the ground. A map holds one, `TerrainMap::atmosphere`,
//! and the editor gives it to the renderer. CPU only, no Direct3D.

use crate::{
    clouds::{CloudLayer, CloudSettings, Shape},
    ocean::OceanSettings,
    scene::{GodRaySettings, LookSettings},
    trees::params::Field,
};

/// What the sky of a scene is made of.
#[derive(Clone, Copy, PartialEq)]
pub struct Atmosphere {
    pub look: LookSettings,
    pub clouds_enabled: bool,
    pub clouds: CloudSettings,
    pub god_rays_enabled: bool,
    pub god_rays: GodRaySettings,
    /// The wind on the ground, which carries particles, in m/s.
    pub ground_wind_speed: f32,
    /// Where it blows to in degrees, from +x toward +z, as the wind of the clouds.
    pub ground_wind_direction: f32,
    /// The waves of the open sea.
    pub ocean: OceanSettings,
}

impl Default for Atmosphere {
    fn default() -> Self {
        Self {
            look: LookSettings::default(),
            clouds_enabled: true,
            clouds: CloudSettings::default(),
            god_rays_enabled: true,
            god_rays: GodRaySettings::default(),
            ground_wind_speed: 1.0,
            ground_wind_direction: 30.0,
            ocean: OceanSettings::default(),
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
    pub const MAX_GROUND_WIND: f32 = 30.0;

    /// The wind on the ground as a velocity along x and z, in m/s.
    pub fn ground_wind(&self) -> [f32; 2] {
        let (sin, cos) = self.ground_wind_direction.to_radians().sin_cos();
        [cos, sin].map(|axis| axis * self.ground_wind_speed)
    }

    /// Every number of the atmosphere, in file order, with the range that it
    /// keeps to. It is the only list of them: the file and the clamping read it.
    pub fn visit(&mut self, v: &mut dyn FnMut(&str, Field)) {
        use Field::{Count, Number};
        let look = &mut self.look;
        v(
            "sun_elevation",
            Number(
                &mut look.sun_elevation,
                -LookSettings::MAX_SUN_ELEVATION,
                LookSettings::MAX_SUN_ELEVATION,
            ),
        );
        v(
            "sun_azimuth",
            Number(&mut look.sun_azimuth, 0.0, LookSettings::MAX_SUN_AZIMUTH),
        );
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
        // What was added since the binary files comes after what they hold.
        v(
            "ground_wind_speed",
            Number(&mut self.ground_wind_speed, 0.0, Self::MAX_GROUND_WIND),
        );
        v(
            "ground_wind_direction",
            Number(&mut self.ground_wind_direction, 0.0, 360.0),
        );
        let ocean = &mut self.ocean;
        flag(v, "ocean_enabled", &mut ocean.enabled);
        v(
            "ocean_wind_speed",
            Number(
                &mut ocean.wind_speed,
                OceanSettings::MIN_WIND,
                OceanSettings::MAX_WIND,
            ),
        );
        v(
            "ocean_wind_direction",
            Number(&mut ocean.wind_direction, 0.0, 360.0),
        );
        v("ocean_swell", Number(&mut ocean.swell, 0.0, 1.0));
        v(
            "ocean_choppiness",
            Number(&mut ocean.choppiness, 0.0, OceanSettings::MAX_CHOPPINESS),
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

/// The atmosphere as the binary `.rgterrain` files kept it: the first `FIELDS` numbers
/// of `Atmosphere::visit`, in its order, one word of four bytes each (`f32`, or `u32`
/// for a count and a flag). What was added since keeps its default.
pub mod binary {
    use super::Atmosphere;
    use crate::trees::params::Field;
    use glam::Vec3;
    use std::f32::consts::TAU;

    /// The numbers of the atmosphere. A test keeps it true.
    pub const FIELDS: usize = 39;
    /// The length of the section in the file.
    pub const BYTES: usize = 4 * FIELDS;
    /// Its length in the files that kept a time of day, in minutes, where the
    /// elevation and the azimuth of the Sun are now.
    pub const TIMED_BYTES: usize = BYTES - 4;

    #[cfg(test)]
    pub fn encode(atmosphere: &Atmosphere) -> Vec<u8> {
        let mut copy = *atmosphere;
        let mut bytes = Vec::with_capacity(BYTES);
        copy.visit(&mut |_, field| match field {
            Field::Number(value, ..) => bytes.extend(value.to_le_bytes()),
            Field::Count(value, ..) => bytes.extend(value.to_le_bytes()),
        });
        bytes.truncate(BYTES);
        bytes
    }

    /// Reads the section of a file that kept a time of day. The Sun stays where
    /// that time put it.
    pub fn decode_timed(bytes: &[u8]) -> Result<Atmosphere, String> {
        let Some((minutes, rest)) = bytes.split_first_chunk::<4>() else {
            return Err("the atmosphere of the file has the wrong length".into());
        };
        let [elevation, azimuth] = sun_at(f32::from_le_bytes(*minutes));
        let mut words = Vec::with_capacity(BYTES);
        words.extend(elevation.to_le_bytes());
        words.extend(azimuth.to_le_bytes());
        words.extend(rest);
        decode(&words)
    }

    /// The elevation and the azimuth in degrees that the Sun had at a time of day:
    /// 75 degrees high at noon, and on the horizon at 6:00 and 18:00.
    fn sun_at(day_minutes: f32) -> [f32; 2] {
        let (vertical, horizontal) = 75.0_f32.to_radians().sin_cos();
        let toward = Vec3::new(-0.67, 0.0, 0.50).normalize();
        let noon = toward * horizontal + Vec3::Y * vertical;
        let evening = Vec3::Y.cross(toward);
        let (sin, cos) = ((day_minutes / 1440.0 - 0.5) * TAU).sin_cos();
        let sun = noon * cos + evening * sin;
        [
            sun.y.clamp(-1.0, 1.0).asin().to_degrees(),
            sun.z.atan2(sun.x).to_degrees().rem_euclid(360.0),
        ]
    }

    pub fn decode(bytes: &[u8]) -> Result<Atmosphere, String> {
        if bytes.len() != BYTES {
            return Err("the atmosphere of the file has the wrong length".into());
        }
        let mut words = bytes.as_chunks::<4>().0.iter().copied();
        let mut atmosphere = Atmosphere::default();
        let mut finite = true;
        atmosphere.visit(&mut |_, field| {
            let Some(word) = words.next() else {
                return;
            };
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

    /// The section has a fixed length in the file, which leaves out the ground wind and
    /// the sea.
    #[test]
    fn the_fields_match_the_file() {
        let mut count = 0;
        Atmosphere::default().visit(&mut |_, _| count += 1);
        assert_eq!(count, binary::FIELDS + 7);
    }

    /// An atmosphere comes back from its words, and a number that is out of range
    /// is brought back into it.
    #[test]
    fn an_atmosphere_comes_back_from_its_words() {
        let mut atmosphere = Atmosphere::default();
        atmosphere.look.sun_elevation = -12.5;
        atmosphere.look.sun_azimuth = 300.0;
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

    /// A file that kept a time of day has its Sun where that time put it, and the
    /// rest of its sky.
    #[test]
    fn a_time_of_day_reads_as_the_place_of_the_sun() {
        let mut atmosphere = Atmosphere::default();
        atmosphere.look.haze = 2.0;
        atmosphere.god_rays.samples = 10;
        let words = binary::encode(&atmosphere);
        // 09:45, where maps started, is the default place of the Sun; 18:00 is
        // sunset.
        for (minutes, elevation, azimuth) in [(585.0f32, 53.4, 212.1), (1080.0, 0.0, 53.27)] {
            let mut timed = minutes.to_le_bytes().to_vec();
            timed.extend(&words[8..]);
            assert_eq!(timed.len(), binary::TIMED_BYTES);
            let mut back = binary::decode_timed(&timed).unwrap();
            assert!((back.look.sun_elevation - elevation).abs() < 0.05);
            assert!((back.look.sun_azimuth - azimuth).abs() < 0.05);
            back.look.sun_elevation = atmosphere.look.sun_elevation;
            back.look.sun_azimuth = atmosphere.look.sun_azimuth;
            assert!(back == atmosphere);
        }
    }
}
