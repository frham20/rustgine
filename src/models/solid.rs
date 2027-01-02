//! What of a model is solid, for what runs into a copy of it: what is found in its mesh,
//! or else what its `.model.toml` says in its place.

use super::{
    model::{Level, Vertex},
    rock::{self, Rock},
    tree::{self, Crown, Tree, Trunk},
};
use glam::{Vec2, Vec3};
use std::sync::Arc;

/// The most shapes of one model.
pub const MOST_SHAPES: usize = 16;
/// The least and the most of the radius of a capsule, of the side of a box, and of the
/// margin of a relief, in metres.
pub const RADIUS_M: [f32; 2] = [0.02, 20.0];
pub const SIDE_M: [f32; 2] = [0.02, 100.0];
pub const MARGIN_M: [f32; 2] = [-5.0, 5.0];

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Mode {
    /// What is found in the mesh.
    #[default]
    Auto,
    None,
    /// The shapes of the list.
    Manual,
}

/// A shape set by hand, in the space of the model.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    /// An upright post.
    Capsule {
        /// Along X and Z.
        at: Vec2,
        bottom: f32,
        top: f32,
        radius: f32,
    },
    /// A box, turned about the vertical. It is solid from its top down to the ground.
    Box {
        center: Vec3,
        size: Vec3,
        turn_deg: f32,
    },
    /// The top of the mesh, as that of a rock, `margin` wider and taller, or tighter if
    /// it is negative.
    Relief { margin: f32 },
}

impl Shape {
    /// With its sizes brought within what a shape can have.
    pub fn within_limits(self) -> Self {
        let within = |value: f32, [least, most]: [f32; 2]| value.clamp(least, most);
        match self {
            Self::Capsule {
                at,
                bottom,
                top,
                radius,
            } => Self::Capsule {
                at,
                bottom,
                top: top.max(bottom),
                radius: within(radius, RADIUS_M),
            },
            Self::Box {
                center,
                size,
                turn_deg,
            } => Self::Box {
                center,
                size: size.map(|side| within(side, SIDE_M)),
                turn_deg,
            },
            Self::Relief { margin } => Self::Relief {
                margin: within(margin, MARGIN_M),
            },
        }
    }
}

/// What the `.model.toml` of a model says of what is solid in it.
#[derive(Clone, PartialEq, Debug)]
pub struct Collision {
    pub mode: Mode,
    /// Whether the foliage found in the mesh stays solid for the aircraft in manual mode.
    pub foliage: bool,
    /// Kept in the other modes, to come back to them.
    pub shapes: Vec<Shape>,
}

impl Default for Collision {
    fn default() -> Self {
        Self {
            mode: Mode::Auto,
            foliage: true,
            shapes: Vec::new(),
        }
    }
}

/// What is found in the mesh of a model.
#[derive(Default)]
pub struct Found {
    pub tree: Tree,
    /// The top of the mesh.
    pub relief: Option<Arc<Rock>>,
    /// Whether the mesh is closed, as that of a rock is.
    pub closed: bool,
}

/// What is solid of a model.
#[derive(Clone, Default)]
pub struct Solids {
    pub trunks: Vec<Trunk>,
    pub crown: Option<Crown>,
    pub rocks: Vec<Arc<Rock>>,
    /// Set by hand: a bush of the undergrowth keeps all of it, not only its rocks.
    pub chosen: bool,
}

/// What is found in the model whose finest level is `level` and that reaches `top` metres
/// above its origin.
pub fn find(level: &Level, top: f32) -> Found {
    let relief = rock::relief(level).map(Arc::new);
    Found {
        tree: tree::find(level, top),
        closed: relief.is_some() && rock::closed(level),
        relief,
    }
}

impl Found {
    /// The relief that makes the model a rock: that of a closed mesh without a trunk.
    fn rock(&self) -> Option<&Arc<Rock>> {
        (self.relief.as_ref()).filter(|_| self.closed && self.tree.trunks.is_empty())
    }

    pub fn solids(&self, collision: &Collision) -> Solids {
        match collision.mode {
            Mode::None => Solids::default(),
            Mode::Auto => Solids {
                trunks: self.tree.trunks.clone(),
                crown: self.tree.crown,
                rocks: self.rock().cloned().into_iter().collect(),
                chosen: false,
            },
            Mode::Manual => {
                let mut solids = Solids {
                    crown: self.tree.crown.filter(|_| collision.foliage),
                    chosen: true,
                    ..Solids::default()
                };
                for &shape in collision.shapes.iter().take(MOST_SHAPES) {
                    match shape.within_limits() {
                        Shape::Capsule {
                            at,
                            bottom,
                            top,
                            radius,
                        } => solids.trunks.push(Trunk {
                            foot: at,
                            lean: Vec2::ZERO,
                            radius,
                            base: bottom,
                            height: top,
                        }),
                        Shape::Box {
                            center,
                            size,
                            turn_deg,
                        } => {
                            let mesh = box_mesh(center, size, turn_deg.to_radians());
                            let corners = std::array::from_fn(|i| mesh.vertices[i].position.into());
                            let cuboid = rock::relief(&mesh).map(|mut rock| {
                                rock.corners = Some(corners);
                                rock
                            });
                            solids.rocks.extend(cuboid.map(Arc::new));
                        }
                        Shape::Relief { margin } => {
                            let grown = |relief: &Arc<Rock>| match margin {
                                0.0 => relief.clone(),
                                _ => Arc::new(relief.grown(margin)),
                            };
                            solids.rocks.extend(self.relief.as_ref().map(grown));
                        }
                    }
                }
                solids
            }
        }
    }

    /// The shapes that say what is found, for a list set by hand to start from.
    pub fn shapes(&self) -> Vec<Shape> {
        let posts = self.tree.trunks.iter().map(|trunk| Shape::Capsule {
            at: trunk.foot,
            bottom: trunk.base,
            top: trunk.height,
            radius: trunk.radius,
        });
        let rock = self.rock().map(|_| Shape::Relief { margin: 0.0 });
        posts.chain(rock).take(MOST_SHAPES).collect()
    }
}

/// The mesh of a box turned by `turn` radians about the vertical through its center.
fn box_mesh(center: Vec3, size: Vec3, turn: f32) -> Level {
    let (sin, cos) = turn.sin_cos();
    let vertices = (0..8)
        .map(|bits| {
            let side = |axis: usize| if bits >> axis & 1 == 0 { -0.5 } else { 0.5 };
            let corner = size * Vec3::new(side(0), side(1), side(2));
            let turned = Vec3::new(
                cos * corner.x + sin * corner.z,
                corner.y,
                cos * corner.z - sin * corner.x,
            );
            Vertex {
                position: (center + turned).to_array(),
                normal: [0.0; 3],
                uv: [0.0; 2],
            }
        })
        .collect();
    let sides = [
        [0, 4, 6, 2],
        [1, 3, 7, 5],
        [0, 1, 5, 4],
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [2, 6, 7, 3],
    ];
    Level {
        vertices,
        indices: sides
            .iter()
            .flat_map(|&[a, b, c, d]| [a, b, c, a, c, d])
            .collect(),
        ..Level::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box set by hand is solid where it is, and nothing is with the mode at none.
    #[test]
    fn a_box_set_by_hand_is_solid() {
        let found = Found::default();
        let mut collision = Collision {
            mode: Mode::Manual,
            foliage: true,
            shapes: vec![Shape::Box {
                center: Vec3::new(3.0, 1.0, 0.0),
                size: Vec3::new(2.0, 2.0, 6.0),
                turn_deg: 90.0,
            }],
        };
        let solids = found.solids(&collision);
        let [rock] = &solids.rocks[..] else {
            panic!("one box");
        };
        // Turned, it is long along X.
        assert_eq!(rock.top(Vec2::new(5.0, 0.0)), Some(2.0));
        assert_eq!(rock.top(Vec2::new(3.0, 1.5)), None);
        collision.mode = Mode::None;
        assert!(found.solids(&collision).rocks.is_empty());
    }
}
