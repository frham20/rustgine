//! A game: the logics of the scene while Play runs them.

use super::{find, jeep::Jeep, Context, GameLogic, Player};
use crate::{
    camera::Camera,
    ecs::{component::Logic, id::EntityId, world::World},
    interface::{Input, VK_F3},
    renderer::{Forest, Models},
    scene::ModelInstance,
    terrain::map::TerrainMap,
};
use glam::{Vec2, Vec3};

/// An entity of this name, in any case, gives its model to the Jeep that Play brings.
const PLAYER: &str = "player";

/// What the logics show in a frame.
#[derive(Default)]
pub struct Shown {
    pub models: Vec<ModelInstance>,
    /// The entities whose model a logic shows itself, among `models`.
    pub hidden: Vec<EntityId>,
    /// The edges of what is solid, while it is shown.
    pub lines: Vec<[Vec3; 2]>,
}

/// What a frame brings to the game.
pub struct Tick<'a> {
    pub world: &'a mut World,
    pub map: &'a TerrainMap,
    pub models: &'a mut Models,
    pub forest: Forest<'a>,
    pub seconds: f32,
    pub input: &'a Input,
    pub look: Vec2,
    pub camera: &'a mut Camera,
}

struct Running {
    entity: Option<EntityId>,
    logic: Box<dyn GameLogic>,
}

pub struct Session {
    /// The scene as it was, which the end of the game puts back.
    before: World,
    running: Vec<Running>,
    /// The one of `running` that has the keys and the camera.
    player: usize,
    started: bool,
    /// Whether the edges of what is solid are shown: F3 says.
    show_solids: bool,
    pub shown: Shown,
}

impl Session {
    /// Makes the logics of the entities of `world`, in the order of the scene. If none
    /// of them wants the keys, a Jeep is added, which takes the model of the entity
    /// called `player` unless that one runs a logic of its own.
    pub fn new(world: &World) -> Self {
        let mut running: Vec<Running> = world
            .ids()
            .into_iter()
            .filter_map(|id| {
                let component = world.get::<Logic>(id)?;
                let logic = find(&component.name)?.create(&component);
                Some(Running {
                    entity: Some(id),
                    logic,
                })
            })
            .collect();
        let player = running.iter().position(|running| running.logic.plays());
        let player = player.unwrap_or_else(|| {
            let entity = world.find(PLAYER).filter(|&id| {
                !world.is_folder(id) && !running.iter().any(|running| running.entity == Some(id))
            });
            running.push(Running {
                entity,
                logic: Box::new(Jeep::default()),
            });
            running.len() - 1
        });
        Self {
            before: world.clone(),
            running,
            player,
            started: false,
            show_solids: false,
            shown: Shown::default(),
        }
    }

    /// One frame of the game.
    pub fn update(&mut self, mut tick: Tick) {
        self.shown.models.clear();
        self.shown.hidden.clear();
        self.shown.lines.clear();
        self.show_solids ^= tick.input.is_key_pressed(VK_F3);
        if !std::mem::replace(&mut self.started, true) {
            self.each(&mut tick, |logic, context| logic.start(context));
        }
        self.each(&mut tick, |logic, context| logic.update(context));
    }

    fn each(&mut self, tick: &mut Tick, call: impl Fn(&mut dyn GameLogic, &mut Context)) {
        for (index, running) in self.running.iter_mut().enumerate() {
            let player = (index == self.player).then_some(Player {
                input: tick.input,
                look: tick.look,
                camera: &mut *tick.camera,
            });
            let mut context = Context {
                entity: running.entity,
                world: &mut *tick.world,
                map: tick.map,
                models: &mut *tick.models,
                forest: tick.forest,
                show_solids: self.show_solids,
                seconds: tick.seconds,
                player,
                shown: &mut self.shown,
            };
            call(running.logic.as_mut(), &mut context);
        }
    }

    /// Whether a logic may move the entity `id`: it, or one above it, runs one.
    pub fn moves(&self, world: &World, id: EntityId) -> bool {
        std::iter::successors(Some(id), |&id| world.parent(id)).any(|id| {
            self.running
                .iter()
                .any(|running| running.entity == Some(id))
        })
    }

    /// Ends the game: the scene is as it was before.
    pub fn stop(self, world: &mut World) {
        *world = self.before;
    }
}
