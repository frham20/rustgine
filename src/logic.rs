//! The game logic: code that runs an entity while Play does. An entity is given a
//! logic by its `Logic` component, which names one of `LOGICS` and keeps the parameters
//! that were changed for that entity. To add a logic, write it in a file of its own in
//! `logic/` and list it in `LOGICS`, where the editor finds it.

mod biplane;
mod huey;
mod jeep;
mod obstacles;
mod session;
mod spin;
mod terrain_effects;

pub use session::{Blast, Played, Session, Shown, Tick};

use crate::{
    camera::Camera,
    ecs::{
        component::{Logic, Value},
        id::{EffectId, EntityId},
        world::World,
    },
    interface::Input,
    renderer::{Forest, Models},
    terrain::{map::TerrainMap, water::Water},
};
use glam::Vec2;

/// Is told the parameters of a logic, one after the other, and may change them. A range
/// holds the least and the greatest value; a format is that of `printf`, for one number,
/// and three numbers have one each.
pub trait Visitor {
    fn flag(&mut self, name: &'static str, help: &'static str, value: &mut bool);
    fn number(
        &mut self,
        name: &'static str,
        help: &'static str,
        range: [f32; 2],
        format: &'static str,
        value: &mut f32,
    );
    fn vector(
        &mut self,
        name: &'static str,
        help: &'static str,
        range: [f32; 2],
        formats: [&'static str; 3],
        value: &mut [f32; 3],
    );
    /// A particle effect of the library, which the logic shows or sets off.
    fn effect(&mut self, name: &'static str, help: &'static str, value: &mut Option<EffectId>);
}

/// What a logic does. One is made for each entity that has it when Play starts, with
/// the defaults of the code and then the parameters of the entity, and it is let go when
/// the game ends. What it changed in the scene is then put back.
pub trait GameLogic {
    /// Names each parameter that the editor shows and that an entity can change. The
    /// names are those that the map files keep.
    fn params(&mut self, visitor: &mut dyn Visitor);

    /// Whether this one wants the keys, the mouse and the camera. The first of the scene
    /// that does gets them.
    fn plays(&self) -> bool {
        false
    }

    /// Before the first `update`.
    fn start(&mut self, _context: &mut Context) {}

    /// Once a frame.
    fn update(&mut self, context: &mut Context);
}

/// What a logic can see and change.
pub struct Context<'a> {
    /// The entity that the logic runs. `None` for what Play brings without one.
    pub entity: Option<EntityId>,
    /// The scene, which is put back when the game ends.
    pub world: &'a mut World,
    pub map: &'a TerrainMap,
    /// The water of the lakes and rivers of the map, if it has any.
    pub water: Option<&'a Water>,
    /// The models that the renderer has.
    pub models: &'a mut Models,
    /// The copies that the forest has sown.
    pub forest: Forest<'a>,
    /// Whether the edges of what is solid are to be added to `shown`.
    pub show_solids: bool,
    /// The time since the last frame.
    pub seconds: f32,
    /// For the one logic that has the keys and the camera.
    pub player: Option<Player<'a>>,
    /// What the view shows in this frame, beside the scene.
    pub shown: &'a mut Shown,
}

/// The keys, the mouse and the view, for the logic that has them.
pub struct Player<'a> {
    pub input: &'a Input,
    /// How far the mouse moved, in pixels.
    pub look: Vec2,
    pub camera: &'a mut Camera,
}

/// A logic that an entity can be given.
pub struct Registration {
    pub name: &'static str,
    pub help: &'static str,
    new: fn() -> Box<dyn GameLogic>,
}

fn boxed<T: GameLogic + Default + 'static>() -> Box<dyn GameLogic> {
    Box::new(T::default())
}

/// Every logic of the game.
pub const LOGICS: &[Registration] = &[
    Registration {
        name: "Jeep",
        help: "A Jeep that drives on the ground. The model of the entity gives it its looks, \
               and the entity goes with it.",
        new: boxed::<jeep::Jeep>,
    },
    Registration {
        name: "Biplane",
        help: "A Super Stearman 450 that flies. The model of the entity gives it its looks, \
               and the entity goes with it.",
        new: boxed::<biplane::Biplane>,
    },
    Registration {
        name: "Huey",
        help: "A Bell UH-1H helicopter. The model of the entity gives it its looks, and the \
               entity goes with it.",
        new: boxed::<huey::Huey>,
    },
    Registration {
        name: "Spin",
        help: "Turns the entity on itself.",
        new: boxed::<spin::Spin>,
    },
];

/// The logic that is registered under this name.
pub fn find(name: &str) -> Option<&'static Registration> {
    LOGICS.iter().find(|logic| logic.name == name)
}

impl Registration {
    /// A logic with the parameters of `component`.
    pub fn create(&self, component: &Logic) -> Box<dyn GameLogic> {
        let mut logic = (self.new)();
        logic.params(&mut Load(component));
        logic
    }

    /// The parameters and their values in the code.
    pub fn defaults(&self) -> Vec<(&'static str, Value)> {
        let mut defaults = Defaults(Vec::new());
        (self.new)().params(&mut defaults);
        defaults.0
    }
}

/// Gives the parameters the values that an entity keeps, in their range.
struct Load<'a>(&'a Logic);

impl Visitor for Load<'_> {
    fn flag(&mut self, name: &'static str, _: &'static str, value: &mut bool) {
        if let Some(Value::Flag(kept)) = self.0.get(name) {
            *value = kept;
        }
    }

    fn number(
        &mut self,
        name: &'static str,
        _: &'static str,
        [min, max]: [f32; 2],
        _: &'static str,
        value: &mut f32,
    ) {
        if let Some(Value::Number(kept)) = self.0.get(name) {
            *value = kept.clamp(min, max);
        }
    }

    fn vector(
        &mut self,
        name: &'static str,
        _: &'static str,
        [min, max]: [f32; 2],
        _: [&'static str; 3],
        value: &mut [f32; 3],
    ) {
        if let Some(Value::Vector(kept)) = self.0.get(name) {
            *value = kept.map(|kept| kept.clamp(min, max));
        }
    }

    fn effect(&mut self, name: &'static str, _: &'static str, value: &mut Option<EffectId>) {
        if let Some(Value::Effect(kept)) = self.0.get(name) {
            *value = kept;
        }
    }
}

struct Defaults(Vec<(&'static str, Value)>);

impl Visitor for Defaults {
    fn flag(&mut self, name: &'static str, _: &'static str, value: &mut bool) {
        self.0.push((name, Value::Flag(*value)));
    }

    fn number(
        &mut self,
        name: &'static str,
        _: &'static str,
        _: [f32; 2],
        _: &'static str,
        value: &mut f32,
    ) {
        self.0.push((name, Value::Number(*value)));
    }

    fn vector(
        &mut self,
        name: &'static str,
        _: &'static str,
        _: [f32; 2],
        _: [&'static str; 3],
        value: &mut [f32; 3],
    ) {
        self.0.push((name, Value::Vector(*value)));
    }

    fn effect(&mut self, name: &'static str, _: &'static str, value: &mut Option<EffectId>) {
        self.0.push((name, Value::Effect(*value)));
    }
}
