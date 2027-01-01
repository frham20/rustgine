//! What an entity can have beside its transform. Each kind of component is
//! stored in a column of its own, indexed by the slot of the entity: an entity
//! that lacks it leaves a hole, and the entities that have it are found by
//! walking the column.

use super::id::{EffectId, ModelId};
use crate::vfx::{FieldKind, Tuning};
use std::fmt::Debug;

/// Vertical field of view of a camera, in degrees.
pub const MIN_FOV_DEG: f32 = 10.0;
pub const MAX_FOV_DEG: f32 = 120.0;
/// Distance of the near plane of a camera, in metres. There is no far plane.
pub const MIN_NEAR_M: f32 = 0.05;
pub const MAX_NEAR_M: f32 = 10.0;
pub const MAX_INTENSITY: f32 = 1_000.0;
pub const MIN_RANGE_M: f32 = 0.5;
pub const MAX_RANGE_M: f32 = 500.0;
pub const MIN_SPOT_ANGLE_DEG: f32 = 5.0;
pub const MAX_SPOT_ANGLE_DEG: f32 = 170.0;
/// The longest name of a logic or of one of its parameters, in bytes of UTF-8.
pub const MAX_LOGIC_NAME_BYTES: usize = 64;
/// The most parameters that an entity keeps for its logic.
pub const MAX_PARAMS: usize = 32;

/// A point of view. It looks along the -Z axis of its entity.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Camera {
    pub fov_deg: f32,
    pub near_m: f32,
    /// Play starts with the eyes here. Only one camera of a world has it.
    pub play_from_here: bool,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            fov_deg: 60.0,
            // The near plane of the editor's camera.
            near_m: 0.12,
            play_from_here: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LightKind {
    /// Shines all around. The Sun is not one: it belongs to the atmosphere.
    #[default]
    Point,
    /// Shines in a cone along the -Z axis of its entity.
    Spot,
}

/// A source of light. The lighting pass uses it as it is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Light {
    pub kind: LightKind,
    /// Linear red, green and blue, 0 to 1.
    pub color: [f32; 3],
    /// 0 to 1 000: the irradiance at one metre, in the unit of the Sun's (5 at noon).
    pub intensity: f32,
    /// Beyond it the light has no effect, in metres.
    pub range_m: f32,
    /// The whole opening of a spot, in degrees.
    pub spot_angle_deg: f32,
}

impl Default for Light {
    fn default() -> Self {
        Self {
            kind: LightKind::Point,
            color: [1.0, 0.85, 0.6],
            intensity: 10.0,
            range_m: 15.0,
            spot_angle_deg: 45.0,
        }
    }
}

/// A model of the library that is shown at the entity, with its transform.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Model {
    /// `None` until one is chosen. The scene keeps the identity of a model that the
    /// library does not have.
    pub model: Option<ModelId>,
    pub cast_shadows: bool,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            model: None,
            cast_shadows: true,
        }
    }
}

/// A particle effect of the library that plays at the entity, which it is moved, turned
/// and scaled with.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Effect {
    /// `None` until one is chosen. The scene keeps the identity of an effect that the
    /// library does not have.
    pub effect: Option<EffectId>,
    /// It plays as soon as Play does. The editor shows it either way.
    pub play_on_start: bool,
    /// Another number draws the particles of the same effect otherwise.
    pub seed: u32,
    /// What this entity makes of the settings that the effect exposes.
    pub tuning: Tuning,
}

impl Default for Effect {
    fn default() -> Self {
        Self {
            effect: None,
            play_on_start: true,
            seed: 0,
            tuning: Tuning::default(),
        }
    }
}

/// Moves the particles of the effects around the entity: a fan, a whirl, a draught.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ForceField {
    pub kind: FieldKind,
    /// Its effect fades from the entity to nothing at this distance.
    pub radius_m: f32,
    /// See `vfx::Field`. A wind blows along -Z of the entity, a vortex turns about +Y.
    pub strength: f32,
}

impl Default for ForceField {
    fn default() -> Self {
        Self {
            kind: FieldKind::Wind,
            radius_m: 6.0,
            strength: 6.0,
        }
    }
}

/// The value of a parameter of a logic.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Value {
    Flag(bool),
    Number(f32),
    Vector([f32; 3]),
    /// A particle effect of the library, or none.
    Effect(Option<EffectId>),
}

impl Value {
    fn is_finite(self) -> bool {
        match self {
            Self::Flag(_) | Self::Effect(_) => true,
            Self::Number(number) => number.is_finite(),
            Self::Vector(vector) => vector.iter().all(|value| value.is_finite()),
        }
    }
}

/// Code of the game that runs the entity while Play does (`crate::logic`).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Logic {
    /// The name that the logic is registered under, empty until one is chosen. The
    /// scene keeps a name that the program does not know.
    pub name: String,
    /// The parameters that are not at the defaults of the code, by name.
    pub params: Vec<(String, Value)>,
}

impl Logic {
    pub fn get(&self, name: &str) -> Option<Value> {
        self.params
            .iter()
            .find(|(param, _)| param == name)
            .map(|&(_, value)| value)
    }

    /// Keeps a value for the parameter `name`, or with `None` leaves it to the code.
    pub fn set(&mut self, name: &str, value: Option<Value>) {
        let at = self.params.iter().position(|(param, _)| param == name);
        match (at, value) {
            (Some(at), Some(value)) => self.params[at].1 = value,
            (Some(at), None) => drop(self.params.remove(at)),
            (None, Some(value)) => self.params.push((name.to_owned(), value)),
            (None, None) => {}
        }
    }
}

/// The values that a component keeps to, as a number that is not finite takes
/// the default and the others come back into their range.
fn within(value: f32, fallback: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

/// One column per kind of component.
#[derive(Clone, Default, PartialEq)]
pub struct Columns {
    pub cameras: Column<Camera>,
    pub lights: Column<Light>,
    pub models: Column<Model>,
    pub logics: Column<Logic>,
    pub effects: Column<Effect>,
    pub force_fields: Column<ForceField>,
}

/// The components of one kind, by slot.
#[derive(Clone, PartialEq)]
pub struct Column<T>(Vec<Option<T>>);

impl<T> Default for Column<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> Column<T> {
    pub fn get(&self, index: usize) -> Option<&T> {
        self.0.get(index)?.as_ref()
    }

    pub fn set(&mut self, index: usize, value: Option<T>) {
        if index >= self.0.len() {
            if value.is_none() {
                return;
            }
            self.0.resize_with(index + 1, || None);
        }
        self.0[index] = value;
    }

    /// The slots that have this component, in slot order.
    pub fn indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.0
            .iter()
            .enumerate()
            .filter_map(|(index, value)| value.as_ref().map(|_| index))
    }
}

/// A kind of component: where its column is, and what keeps its values valid.
pub trait Component: Clone + PartialEq + Debug {
    fn column(columns: &Columns) -> &Column<Self>;
    fn column_mut(columns: &mut Columns) -> &mut Column<Self>;
    /// The same component with its numbers in range.
    fn clamped(self) -> Self;
    /// Called once this component is stored at `index`, to keep what depends on
    /// the other components true.
    fn stored(_columns: &mut Columns, _index: usize) {}
}

impl Component for Camera {
    fn column(columns: &Columns) -> &Column<Self> {
        &columns.cameras
    }

    fn column_mut(columns: &mut Columns) -> &mut Column<Self> {
        &mut columns.cameras
    }

    fn clamped(self) -> Self {
        let default = Self::default();
        Self {
            fov_deg: within(self.fov_deg, default.fov_deg, MIN_FOV_DEG, MAX_FOV_DEG),
            near_m: within(self.near_m, default.near_m, MIN_NEAR_M, MAX_NEAR_M),
            play_from_here: self.play_from_here,
        }
    }

    /// Play starts from one camera at most: the one that has just been given the
    /// flag takes it from the others.
    fn stored(columns: &mut Columns, index: usize) {
        if columns
            .cameras
            .get(index)
            .is_some_and(|camera| camera.play_from_here)
        {
            let others: Vec<usize> = columns
                .cameras
                .indices()
                .filter(|&other| other != index)
                .collect();
            for other in others {
                if let Some(mut camera) = columns.cameras.get(other).copied() {
                    camera.play_from_here = false;
                    columns.cameras.set(other, Some(camera));
                }
            }
        }
    }
}

impl Component for Light {
    fn column(columns: &Columns) -> &Column<Self> {
        &columns.lights
    }

    fn column_mut(columns: &mut Columns) -> &mut Column<Self> {
        &mut columns.lights
    }

    fn clamped(self) -> Self {
        let default = Self::default();
        Self {
            kind: self.kind,
            color: [0, 1, 2].map(|i| within(self.color[i], default.color[i], 0.0, 1.0)),
            intensity: within(self.intensity, default.intensity, 0.0, MAX_INTENSITY),
            range_m: within(self.range_m, default.range_m, MIN_RANGE_M, MAX_RANGE_M),
            spot_angle_deg: within(
                self.spot_angle_deg,
                default.spot_angle_deg,
                MIN_SPOT_ANGLE_DEG,
                MAX_SPOT_ANGLE_DEG,
            ),
        }
    }
}

impl Component for Model {
    fn column(columns: &Columns) -> &Column<Self> {
        &columns.models
    }

    fn column_mut(columns: &mut Columns) -> &mut Column<Self> {
        &mut columns.models
    }

    fn clamped(self) -> Self {
        self
    }
}

impl Component for Effect {
    fn column(columns: &Columns) -> &Column<Self> {
        &columns.effects
    }

    fn column_mut(columns: &mut Columns) -> &mut Column<Self> {
        &mut columns.effects
    }

    fn clamped(mut self) -> Self {
        self.tuning = self.tuning.clamped();
        self
    }
}

impl Component for ForceField {
    fn column(columns: &Columns) -> &Column<Self> {
        &columns.force_fields
    }

    fn column_mut(columns: &mut Columns) -> &mut Column<Self> {
        &mut columns.force_fields
    }

    fn clamped(mut self) -> Self {
        self.radius_m = self.radius_m.clamp(0.1, 500.0);
        self.strength = self.strength.clamp(-200.0, 200.0);
        self
    }
}

impl Component for Logic {
    fn column(columns: &Columns) -> &Column<Self> {
        &columns.logics
    }

    fn column_mut(columns: &mut Columns) -> &mut Column<Self> {
        &mut columns.logics
    }

    fn clamped(mut self) -> Self {
        let short = |name: &str| name.len() <= MAX_LOGIC_NAME_BYTES;
        if !short(&self.name) {
            self.name.clear();
        }
        self.params
            .retain(|(name, value)| !name.is_empty() && short(name) && value.is_finite());
        self.params.truncate(MAX_PARAMS);
        self
    }
}
