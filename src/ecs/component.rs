//! What an entity can have beside its transform. Each kind of component is
//! stored in a column of its own, indexed by the slot of the entity: an entity
//! that lacks it leaves a hole, and the entities that have it are found by
//! walking the column.

use super::id::ModelId;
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
pub trait Component: Copy + PartialEq + Debug {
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
