//! Particle effects: what an effect of the library is, how far its particles can go and
//! when they are born. The GPU moves and draws them (`crate::particles`), and nothing
//! reads them back. CPU only, no Direct3D.

pub mod file;
pub mod templates;

use crate::ecs::id::TextureId;
use glam::Vec3;

pub const MAX_EMITTERS: usize = 8;
/// The most particles of one emitter that live at once.
pub const MAX_PARTICLES: u32 = 100_000;
/// The longest name of an emitter, in bytes of UTF-8.
pub const MAX_NAME_BYTES: usize = 64;
/// The most keys of a curve over the life of a particle.
pub const MAX_KEYS: usize = 8;
/// The values of a curve that the GPU gets, evenly spaced over the life.
pub const CURVE_SAMPLES: usize = 16;
/// The most that an effect is run ahead of its start.
pub const MAX_WARMUP_S: f32 = 30.0;

/// Where particles are born, around the place of their emitter.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ShapeKind {
    #[default]
    Point,
    /// Inside a ball, and each particle leaves it from its centre outward.
    Sphere,
    Box,
    /// On a flat disc.
    Disc,
    /// On a flat disc, and each particle leaves it the farther from the middle, the
    /// more it leans out, up to the spread.
    Cone,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shape {
    pub kind: ShapeKind,
    /// Of a sphere, a disc or a cone, in metres.
    pub radius: f32,
    /// Of a box, in metres.
    pub size: [f32; 3],
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Turbulence {
    /// An acceleration in m/s².
    pub strength: f32,
    /// The size of the swirls, in metres.
    pub scale_m: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Blend {
    /// Adds its light to what is behind: fire, sparks.
    #[default]
    Additive,
    /// Covers what is behind: smoke, dust.
    Alpha,
}

/// The picture of a particle, made by the shader.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Sprite {
    /// A round glow that fades to its edge.
    #[default]
    Soft,
    /// A soft round shape broken up by noise.
    Puff,
    /// A round dot with a hard edge.
    Disc,
}

/// The most force fields that move particles in one frame.
pub const MAX_FIELDS: usize = 16;

/// How a force field moves the particles within its reach.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FieldKind {
    /// Blows them along its axis.
    #[default]
    Wind,
    /// Turns them around its axis.
    Vortex,
    /// Pulls them to its middle, or with a strength below 0 pushes them away.
    Pull,
}

impl FieldKind {
    pub const ALL: [Self; 3] = [Self::Wind, Self::Vortex, Self::Pull];

    pub fn name(self) -> &'static str {
        match self {
            Self::Wind => "Wind",
            Self::Vortex => "Vortex",
            Self::Pull => "Pull",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Self::Wind => "Blows the particles the way the entity faces: against its blue axis.",
            Self::Vortex => "Turns the particles around the green axis of the entity.",
            Self::Pull => "Pulls the particles to the entity. Below 0 it pushes them away.",
        }
    }
}

/// A force field of the world, as the particles take it. The effect of one fades from
/// its middle to nothing at its radius.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub kind: FieldKind,
    pub at: Vec3,
    /// Of length 1.
    pub axis: Vec3,
    pub radius_m: f32,
    /// The speed of the wind or of the vortex, in m/s, or the acceleration of the pull,
    /// in m/s².
    pub strength: f32,
}

/// Where the particles of an emitter are born, and what they stay with.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Space {
    /// Born at the entity, and they stay where they are in the world, as smoke does.
    #[default]
    World,
    /// Born at the entity, and they move along with it, as those of an aura do.
    Entity,
    /// Born around the camera, wherever the entity is, and they stay in the world:
    /// rain, snow.
    Camera,
}

/// Which way the square of a particle is turned.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Facing {
    /// To the camera.
    #[default]
    Camera,
    /// Flat on the ground: a ring of dust, a ripple.
    Flat,
    /// A strip from each particle to the one born before it: a trail in one piece.
    Ribbon,
    /// Not a picture but a small rock, which hides what is behind it: debris.
    Solid,
}

/// What a particle does when it meets the ground or the sea.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Collision {
    /// It goes through.
    #[default]
    None,
    /// It is thrown back, with a part of its speed.
    Bounce,
    /// It keeps the part of its speed that goes along the ground.
    Slide,
    Die,
}

/// A grid of pictures in the texture of a particle, shown one after the other.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Flipbook {
    pub columns: u32,
    pub rows: u32,
    /// How many times the pictures are gone through over the life of a particle.
    pub cycles: f32,
}

impl Default for Flipbook {
    fn default() -> Self {
        Self {
            columns: 1,
            rows: 1,
            cycles: 1.0,
        }
    }
}

/// The light that an effect casts on the scene, as a Point light of an entity does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct EffectLight {
    /// Linear red, green and blue, 0 to 1.
    pub color: [f32; 3],
    /// As that of a `Light` component.
    pub intensity: f32,
    pub range_m: f32,
    /// From the entity, turned and scaled with it.
    pub offset: [f32; 3],
    /// How much the intensity wavers, 0 to 1.
    pub flicker: f32,
    /// The light dies out over this time from the start of the effect, as that of a
    /// blast; 0 for one that stays.
    pub fade_s: f32,
}

impl Default for EffectLight {
    fn default() -> Self {
        Self {
            color: [1.0, 0.55, 0.2],
            intensity: 10.0,
            range_m: 10.0,
            offset: [0.0, 0.5, 0.0],
            flicker: 0.0,
            fade_s: 0.0,
        }
    }
}

impl EffectLight {
    pub fn clamped(mut self) -> Self {
        self.color = self.color.map(|value| value.clamp(0.0, 1.0));
        self.intensity = self.intensity.clamp(0.0, 1_000.0);
        self.range_m = self.range_m.clamp(0.5, 500.0);
        self.offset = self.offset.map(|value| value.clamp(-100.0, 100.0));
        self.flicker = self.flicker.clamp(0.0, 1.0);
        self.fade_s = self.fade_s.clamp(0.0, 60.0);
        self
    }
}

/// One kind of particle of an effect. Lengths are in metres and times in seconds, in the
/// axes of the world: +Y is up.
#[derive(Clone, PartialEq, Debug)]
pub struct Emitter {
    pub name: String,
    /// The name of the emitter of the effect at whose particles' deaths these are born,
    /// `burst` at each; empty for births of their own, from the rate and the burst.
    pub born_from: String,
    /// Only where a particle of that emitter dies against the ground or the sea.
    pub on_hit: bool,
    /// The most that live at once. Past it, the oldest make room for the newest. Not for
    /// one that is born from another, see `Effect::capacity_of`.
    pub max_particles: u32,
    /// Particles born per second.
    pub rate: f32,
    /// Particles born at once when the emitter starts, and at the start of each loop.
    pub burst: u32,
    /// Particles born for each metre that the entity moves: a trail.
    pub per_metre: f32,
    /// How long it emits; 0 for no end.
    pub duration_s: f32,
    /// Starts over when its duration has passed.
    pub loops: bool,
    /// From the entity to the middle of the shape, turned and scaled with it.
    pub offset: [f32; 3],
    pub shape: Shape,
    /// How far from the +Y axis of the entity particles leave, in degrees. A sphere
    /// sends them outward instead.
    pub spread_deg: f32,
    /// Each of these three is drawn between its two values for each particle.
    pub lifetime_s: [f32; 2],
    /// Below 0, a particle leaves the other way: down, or into the shape.
    pub speed: [f32; 2],
    /// The part of the speed of the entity that a particle is born with, 0 to 1.
    pub inherit: f32,
    pub space: Space,
    /// How fast particles are turned around the upright axis of the emitter, in degrees
    /// per second.
    pub vortex_deg: f32,
    /// The width of a particle at its birth.
    pub size_m: [f32; 2],
    /// How fast a particle turns on the screen, in degrees per second. One that turns
    /// also starts at an angle of its own.
    pub spin_deg: [f32; 2],
    /// Accelerations in m/s², down and up.
    pub gravity: f32,
    pub buoyancy: f32,
    /// The part of its speed that a particle loses, per second.
    pub drag: f32,
    pub turbulence: Turbulence,
    /// How much of the ground wind of the map carries a particle, 0 to 1.
    pub wind: f32,
    pub collision: Collision,
    /// The part of its speed that a bouncing particle keeps.
    pub bounce: f32,
    /// It also collides with what the view shows: models, vehicles, trees.
    pub on_objects: bool,
    /// Its particles shade the world from the Sun, near the camera. Not for a ribbon.
    pub casts_shadow: bool,
    /// A texture of the library in place of `sprite`, with its alpha.
    pub texture: Option<TextureId>,
    pub flipbook: Flipbook,
    /// `[time, factor]` keys, the time from 0 at birth to 1 at death.
    pub size_over_life: Vec<[f32; 2]>,
    /// A factor on the spin.
    pub spin_over_life: Vec<[f32; 2]>,
    pub opacity_over_life: Vec<[f32; 2]>,
    /// `[time, red, green, blue]` keys, in linear colour.
    pub color_over_life: Vec<[f32; 4]>,
    /// A factor on the colour: above 1, a particle is brighter than white.
    pub intensity: f32,
    /// How long a streak a fast particle leaves: its speed times this. 0 for none.
    pub stretch_s: f32,
    pub blend: Blend,
    pub facing: Facing,
    /// Lit by the Sun and the sky instead of shining by itself.
    pub lit: bool,
    pub sprite: Sprite,
    /// Beyond this distance from the camera, the emitter is neither moved nor drawn.
    pub distance_m: f32,
}

impl Default for Emitter {
    fn default() -> Self {
        Self {
            name: "Emitter".to_owned(),
            born_from: String::new(),
            on_hit: false,
            max_particles: 256,
            rate: 20.0,
            burst: 0,
            per_metre: 0.0,
            duration_s: 0.0,
            loops: true,
            offset: [0.0; 3],
            shape: Shape {
                kind: ShapeKind::Point,
                radius: 0.5,
                size: [1.0; 3],
            },
            spread_deg: 20.0,
            lifetime_s: [1.0, 2.0],
            speed: [0.5, 1.5],
            inherit: 0.0,
            space: Space::World,
            vortex_deg: 0.0,
            size_m: [0.1, 0.2],
            spin_deg: [0.0, 0.0],
            gravity: 0.0,
            buoyancy: 0.0,
            drag: 0.0,
            turbulence: Turbulence {
                strength: 0.0,
                scale_m: 1.0,
            },
            wind: 0.0,
            collision: Collision::None,
            bounce: 0.4,
            on_objects: false,
            casts_shadow: false,
            texture: None,
            flipbook: Flipbook::default(),
            size_over_life: vec![[0.0, 1.0], [1.0, 1.0]],
            spin_over_life: vec![[0.0, 1.0], [1.0, 1.0]],
            opacity_over_life: vec![[0.0, 1.0], [1.0, 0.0]],
            color_over_life: vec![[0.0, 1.0, 1.0, 1.0]],
            intensity: 1.0,
            stretch_s: 0.0,
            blend: Blend::Additive,
            facing: Facing::Camera,
            lit: false,
            sprite: Sprite::Soft,
            distance_m: 200.0,
        }
    }
}

fn range([a, b]: [f32; 2], min: f32, max: f32) -> [f32; 2] {
    let (a, b) = (a.clamp(min, max), b.clamp(min, max));
    [a.min(b), a.max(b)]
}

/// Keys in the order of their times, which are within the life.
fn keys<const N: usize>(mut keys: Vec<[f32; N]>, most: f32) -> Vec<[f32; N]> {
    keys.truncate(MAX_KEYS);
    for key in &mut keys {
        for (at, value) in key.iter_mut().enumerate() {
            *value = value.clamp(0.0, if at == 0 { 1.0 } else { most });
        }
    }
    keys.sort_by(|a, b| a[0].total_cmp(&b[0]));
    keys
}

/// The value at `time` of the curve of these keys, which holds its ends and is 1 with no
/// key. `channel` is the place of the value in a key.
pub fn curve<const N: usize>(keys: &[[f32; N]], channel: usize, time: f32) -> f32 {
    let after = keys.iter().position(|key| key[0] >= time);
    match after {
        Some(0) => keys[0][channel],
        Some(after) => {
            let (a, b) = (keys[after - 1], keys[after]);
            let part = (time - a[0]) / (b[0] - a[0]).max(f32::EPSILON);
            a[channel] + (b[channel] - a[channel]) * part
        }
        None => keys.last().map_or(1.0, |key| key[channel]),
    }
}

/// The time of the sample `at` of a curve.
pub fn sample_time(at: usize) -> f32 {
    at as f32 / (CURVE_SAMPLES - 1) as f32
}

impl Emitter {
    /// The same emitter with its numbers in range.
    pub fn clamped(mut self) -> Self {
        let mut end = self.name.len().min(MAX_NAME_BYTES);
        while !self.name.is_char_boundary(end) {
            end -= 1;
        }
        self.name.truncate(end);
        let mut end = self.born_from.len().min(MAX_NAME_BYTES);
        while !self.born_from.is_char_boundary(end) {
            end -= 1;
        }
        self.born_from.truncate(end);
        self.max_particles = self.max_particles.clamp(1, MAX_PARTICLES);
        self.rate = self.rate.clamp(0.0, 100_000.0);
        self.burst = self.burst.min(MAX_PARTICLES);
        self.per_metre = self.per_metre.clamp(0.0, 1_000.0);
        self.inherit = self.inherit.clamp(0.0, 1.0);
        self.vortex_deg = self.vortex_deg.clamp(-1_440.0, 1_440.0);
        self.duration_s = self.duration_s.clamp(0.0, 3_600.0);
        self.offset = self.offset.map(|value| value.clamp(-100.0, 100.0));
        self.shape.radius = self.shape.radius.clamp(0.0, 100.0);
        self.shape.size = self.shape.size.map(|value| value.clamp(0.0, 200.0));
        self.spread_deg = self.spread_deg.clamp(0.0, 180.0);
        self.lifetime_s = range(self.lifetime_s, 0.05, 60.0);
        self.speed = range(self.speed, -200.0, 200.0);
        self.size_m = range(self.size_m, 0.002, 100.0);
        self.spin_deg = range(self.spin_deg, -1_440.0, 1_440.0);
        self.gravity = self.gravity.clamp(0.0, 100.0);
        self.buoyancy = self.buoyancy.clamp(0.0, 100.0);
        self.drag = self.drag.clamp(0.0, 20.0);
        self.turbulence.strength = self.turbulence.strength.clamp(0.0, 100.0);
        self.turbulence.scale_m = self.turbulence.scale_m.clamp(0.05, 1_000.0);
        self.wind = self.wind.clamp(0.0, 1.0);
        self.bounce = self.bounce.clamp(0.0, 1.0);
        self.flipbook.columns = self.flipbook.columns.clamp(1, 64);
        self.flipbook.rows = self.flipbook.rows.clamp(1, 64);
        self.flipbook.cycles = self.flipbook.cycles.clamp(0.0, 1_000.0);
        self.size_over_life = keys(self.size_over_life, 20.0);
        self.spin_over_life = keys(self.spin_over_life, 10.0);
        self.opacity_over_life = keys(self.opacity_over_life, 1.0);
        self.color_over_life = keys(self.color_over_life, 1.0);
        self.intensity = self.intensity.clamp(0.0, 1_000.0);
        self.stretch_s = self.stretch_s.clamp(0.0, 1.0);
        self.distance_m = self.distance_m.clamp(1.0, 10_000.0);
        self
    }

    /// No particle is ever farther than this from the place of the entity, before its
    /// scale, in metres, in a ground wind of `wind_ms`.
    pub fn reach_m(&self, wind_ms: f32) -> f32 {
        let shape = match self.shape.kind {
            ShapeKind::Point => 0.0,
            ShapeKind::Sphere | ShapeKind::Disc | ShapeKind::Cone => self.shape.radius,
            ShapeKind::Box => self.shape.size.iter().map(|s| s * s).sum::<f32>().sqrt() * 0.5,
        };
        let offset = self.offset.iter().map(|s| s * s).sum::<f32>().sqrt();
        let life = self.lifetime_s[1];
        // The turbulence pushes up to its strength along each of the three axes.
        let pull = (self.buoyancy - self.gravity).abs() + self.turbulence.strength * 1.75;
        let fastest = self.speed[0].abs().max(self.speed[1].abs());
        let mut thrown = fastest * life;
        let mut pulled = 0.5 * pull * life * life;
        // Drag stops a throw after `speed / drag`, and caps the speed that a pull gives.
        if self.drag > 0.0 {
            thrown = thrown.min(fastest / self.drag);
            pulled = pulled.min(pull / self.drag * life);
        }
        let largest = (self.size_over_life.iter()).fold(0.0_f32, |most, key| most.max(key[1]));
        let streak = self.stretch_s * (fastest + pull * life);
        let carried = self.wind * wind_ms * life;
        shape + offset + thrown + pulled + carried + self.size_m[1] * largest.max(1.0) + streak
    }
}

/// An effect of the library.
#[derive(Clone, PartialEq, Debug)]
pub struct Effect {
    /// 1 to `MAX_EMITTERS`.
    pub emitters: Vec<Emitter>,
    /// How far it is run ahead when it starts, so that a fire does not begin empty.
    pub warmup_s: f32,
    pub light: Option<EffectLight>,
    /// What each entity that plays it can set for itself.
    pub exposed: Exposed,
}

impl Effect {
    /// Whether the particles of any of its emitters shade the world.
    pub fn casts_shadow(&self) -> bool {
        self.emitters.iter().any(|emitter| emitter.casts_shadow)
    }

    /// The place of the emitter at whose particles' deaths those of the one at `at` are
    /// born. None for an emitter with births of its own, and for one that names no
    /// other such one.
    pub fn parent_of(&self, at: usize) -> Option<usize> {
        let name = &self.emitters.get(at)?.born_from;
        if name.is_empty() {
            return None;
        }
        (self.emitters.iter().enumerate())
            .find(|(place, other)| {
                *place != at && other.born_from.is_empty() && other.name == *name
            })
            .map(|(place, _)| place)
    }

    /// The most particles of the emitter at `at` that live at once: for one born from
    /// another, those that each of the other's can leave.
    pub fn capacity_of(&self, at: usize) -> u32 {
        let emitter = &self.emitters[at];
        match self.parent_of(at) {
            Some(parent) => (self.emitters[parent].max_particles)
                .saturating_mul(emitter.burst)
                .clamp(1, MAX_PARTICLES),
            None => emitter.max_particles,
        }
    }
}

/// The settings of an effect that its `Effect` components can change.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Exposed {
    pub intensity: bool,
    pub color: bool,
    pub size: bool,
    pub rate: bool,
}

/// What one entity makes of the exposed settings of its effect. Each is a factor, which
/// is 1 where the effect does not expose it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tuning {
    /// On the brightness of the particles and of the light.
    pub intensity: f32,
    /// A linear colour that multiplies those of the particles and of the light.
    pub color: [f32; 3],
    pub size: f32,
    /// On the particles born per second and per metre, and on the bursts.
    pub rate: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            intensity: 1.0,
            color: [1.0; 3],
            size: 1.0,
            rate: 1.0,
        }
    }
}

impl Tuning {
    pub fn clamped(mut self) -> Self {
        self.intensity = self.intensity.clamp(0.0, 10.0);
        self.color = self.color.map(|value| value.clamp(0.0, 1.0));
        self.size = self.size.clamp(0.05, 10.0);
        self.rate = self.rate.clamp(0.0, 10.0);
        self
    }

    /// The same, but 1 for what `exposed` does not have.
    pub fn of(self, exposed: Exposed) -> Self {
        let one = Self::default();
        Self {
            intensity: if exposed.intensity {
                self.intensity
            } else {
                one.intensity
            },
            color: if exposed.color { self.color } else { one.color },
            size: if exposed.size { self.size } else { one.size },
            rate: if exposed.rate { self.rate } else { one.rate },
        }
    }
}

/// Where an emitter is in its time, which says how many particles are born next.
#[derive(Clone, Copy, Default, Debug)]
pub struct Clock {
    time_s: f64,
    /// The part of a particle that the rate has not yet made whole.
    owed: f32,
}

impl Clock {
    /// The seconds since the start, which the turbulence of the shader moves by. It
    /// starts over every hour, as the shader keeps it in 32 bits.
    pub fn time_s(&self) -> f32 {
        (self.time_s % 3_600.0) as f32
    }

    /// Moves the time on by `dt` seconds, in which the entity moves by `moved_m` metres,
    /// and returns how many particles are born in it, `factor` times as many as the
    /// emitter says.
    pub fn advance(&mut self, emitter: &Emitter, dt: f32, moved_m: f32, factor: f32) -> u32 {
        if dt <= 0.0 {
            return 0;
        }
        let from = self.time_s;
        let to = from + f64::from(dt);
        self.time_s = to;
        let duration = f64::from(emitter.duration_s);
        let first = u32::from(from == 0.0);
        let (emitting, bursts) = if duration <= 0.0 {
            (dt, first)
        } else if emitter.loops {
            // A loop starts at each multiple of the duration: those within the step.
            let started = |time: f64| (time / duration).ceil();
            (dt, (started(to) - started(from)) as u32)
        } else {
            ((duration.min(to) - from).max(0.0) as f32, first)
        };
        // The trail is left only while the emitter emits.
        let moved = moved_m * (emitting / dt);
        let trail = emitter.per_metre * moved;
        self.owed += (emitter.rate * emitting + trail) * factor;
        let born = self.owed.floor();
        self.owed -= born;
        let burst = (emitter.burst as f32 * factor).round() as u32;
        (born as u32)
            .saturating_add(bursts.saturating_mul(burst))
            .min(emitter.max_particles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn births_follow_the_rate_the_bursts_and_the_duration() {
        let emitter = Emitter {
            rate: 10.0,
            burst: 5,
            duration_s: 1.0,
            loops: false,
            ..Emitter::default()
        };
        let mut clock = Clock::default();
        let born: u32 = (0..120)
            .map(|_| clock.advance(&emitter, 1.0 / 60.0, 0.0, 1.0))
            .sum();
        assert!((14..=15).contains(&born), "{born}");
        let looping = Emitter {
            loops: true,
            rate: 0.0,
            ..emitter
        };
        let mut clock = Clock::default();
        let born: u32 = (0..25)
            .map(|_| clock.advance(&looping, 0.1, 0.0, 1.0))
            .sum();
        assert_eq!(born, 15);
    }

    #[test]
    fn a_curve_holds_its_ends() {
        let keys = [[0.25, 2.0], [0.75, 4.0]];
        assert_eq!(curve(&keys, 1, 0.0), 2.0);
        assert_eq!(curve(&keys, 1, 0.5), 3.0);
        assert_eq!(curve(&keys, 1, 1.0), 4.0);
    }
}
