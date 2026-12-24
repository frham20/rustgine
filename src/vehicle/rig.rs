//! Puts a model in the place of the vehicle, and moves its bones as the simulation moves
//! the wheels. The bones are found by their names and by where they are:
//!
//! - four wheels, `wheel` or `tire`, of which the two in front say so (`wheel_FL`,
//!   `FrontLeftWheel`); a `steering wheel` is something else;
//! - above a wheel, what steers with it (`steer`, `knuckle`, `upright`), and the `axle`
//!   that two wheels share;
//! - the two ends of a `shock`, `spring`, `damper` or `strut`, named alike but for `upper`
//!   and `lower` (or `top` and `bottom`), which stay aimed at each other.
//!
//! The others follow the bone that they hang from. Such a model stands on its wheels and
//! may face any way: the wheels tell where its front is.

use super::{spec, Vehicle};
use crate::{ecs::id::ModelId, models::model::Bone, scene::ModelInstance};
use glam::{Mat4, Quat, Vec3};

/// How much the steering wheel turns for a turn of the wheels.
const STEERING_RATIO: f32 = 14.0;

/// What the simulation does to a bone, besides carrying it with its parent.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Role {
    Carried,
    /// It holds these two wheels, the left one first.
    Axle([usize; 2]),
    /// It goes with a wheel. No bone above it has done what is still to do.
    Wheel {
        wheel: usize,
        lifts: bool,
        steers: bool,
        spins: bool,
    },
    SteeringWheel,
    /// It points at another bone.
    Aimed(usize),
}

struct Joint {
    parent: Option<usize>,
    role: Role,
    /// Where it is at rest, in the space of the vehicle.
    at: Vec3,
    /// The direction of the bone, for a steering wheel: toward the driver.
    axis: Vec3,
}

/// What is known of the wheels, in the order of `Vehicle::wheels`.
#[derive(Clone, Copy, Default)]
struct Turn {
    travel: f32,
    steer: f32,
    angle: f32,
}

pub struct Rig {
    /// From the model at rest to the vehicle on level ground.
    to_vehicle: Mat4,
    joints: Vec<Joint>,
    /// The bones of the wheels, in the order of `Vehicle::wheels`.
    wheels: Option<[usize; 4]>,
    /// The way that the front of the model faces, in its own space.
    front: Vec3,
}

/// The words of a name in lowercase: `Wheel_FL`, `wheelFL` and `FLWheel` have the same.
fn words(name: &str) -> Vec<String> {
    let letters: Vec<char> = name.chars().collect();
    let mut words = vec![String::new()];
    for (i, &letter) in letters.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| letters[i]);
        let after = letters.get(i + 1);
        let starts = letter.is_uppercase()
            && (before.is_some_and(char::is_lowercase)
                || before.is_some_and(char::is_uppercase)
                    && after.is_some_and(|letter| letter.is_lowercase()));
        if starts || !letter.is_alphanumeric() {
            words.push(String::new());
        }
        if letter.is_alphanumeric() {
            if let Some(word) = words.last_mut() {
                word.extend(letter.to_lowercase());
            }
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

/// The bones above this one, the nearest first.
fn above(bones: &[Bone], index: usize) -> impl Iterator<Item = usize> + '_ {
    let parent = |index: usize| bones[index].parent.map(|parent| parent as usize);
    std::iter::successors(parent(index), move |&index| parent(index))
}

/// The bones of the wheels, the two in front first, if there are four.
fn find_wheels(bones: &[Bone], names: &[Vec<String>]) -> Option<[usize; 4]> {
    let has = |index: usize, any: &[&str]| names[index].iter().any(|w| any.contains(&w.as_str()));
    let rolls = |index: usize| {
        has(index, &["wheel", "tire", "tyre"]) && !has(index, &["steering", "steer", "spare"])
    };
    let (front, rear): (Vec<usize>, Vec<usize>) = (0..bones.len())
        .filter(|&index| rolls(index) && !above(bones, index).any(rolls))
        .partition(|&index| has(index, &["front", "f", "fl", "fr", "lf", "rf"]));
    match (&front[..], &rear[..]) {
        (&[a, b], &[c, d]) => Some([a, b, c, d]),
        _ => None,
    }
}

impl Rig {
    /// The way that the front of the model faces, in its own space.
    pub fn front(&self) -> Vec3 {
        self.front
    }

    /// For a model with these bones, whose box starts at `min` and ends at `max`. `scale`
    /// is that of its entity. A model without the bones of four wheels moves in one piece:
    /// it is taken to face -Z.
    pub fn new(bones: &[Bone], [min, max]: [Vec3; 2], scale: Vec3) -> Self {
        let names: Vec<Vec<String>> = bones.iter().map(|bone| words(&bone.name)).collect();
        let place = |index: usize| bones[index].rest.w_axis.truncate();
        let mut wheels = find_wheels(bones, &names);
        let mut middle = 0.5 * (min + max);
        let mut turn = Quat::IDENTITY;
        if let Some([a, b, c, d]) = wheels {
            let [front, rear] = [place(a) + place(b), place(c) + place(d)].map(|sum| 0.5 * sum);
            let forward = (front - rear) * scale;
            middle = 0.5 * (front + rear);
            turn = Quat::from_rotation_y(-(-forward.x).atan2(-forward.z));
        }
        // It stands where the wheels of the simulation do, whatever the size of its own.
        let between = 0.5 * (spec::hub_rest(true, 0.0) + spec::hub_rest(false, 0.0));
        let to_vehicle = Mat4::from_translation(between.with_y(-spec::CENTER_HEIGHT_M))
            * Mat4::from_quat(turn)
            * Mat4::from_scale(scale)
            * Mat4::from_translation(-middle.with_y(min.y));
        let at = |index: usize| to_vehicle.transform_point3(place(index));
        for pair in wheels.iter_mut().flat_map(|wheels| wheels.chunks_mut(2)) {
            // The left one first.
            pair.sort_by(|&a, &b| at(a).x.total_cmp(&at(b).x));
        }
        let mut joints: Vec<Joint> = Vec::with_capacity(bones.len());
        for (index, bone) in bones.iter().enumerate() {
            let axis = to_vehicle.transform_vector3(bone.rest.y_axis.truncate());
            joints.push(Joint {
                parent: bone.parent.map(|parent| parent as usize),
                role: wheels.map_or(Role::Carried, |wheels| {
                    role(bones, &names, &wheels, &joints, index)
                }),
                at: at(index),
                axis: (axis * if axis.z < 0.0 { -1.0 } else { 1.0 }).normalize_or(Vec3::Z),
            });
        }
        Self {
            to_vehicle,
            joints,
            wheels,
            front: turn.inverse() * Vec3::NEG_Z,
        }
    }

    /// Whether the wheels of the model turn: it moves in one piece otherwise.
    pub fn has_wheels(&self) -> bool {
        self.wheels.is_some()
    }

    /// Where the model is in the world.
    pub fn place(&self, vehicle: &Vehicle) -> Mat4 {
        vehicle.matrix() * self.to_vehicle
    }

    /// The model `model`, where the vehicle is and as its wheels are.
    pub fn instance(&self, model: ModelId, cast_shadows: bool, vehicle: &Vehicle) -> ModelInstance {
        let turns = [0, 1, 2, 3].map(|i| {
            let wheel = &vehicle.wheels[i];
            Turn {
                travel: wheel.travel,
                steer: wheel.steer,
                angle: wheel.angle,
            }
        });
        let pose = self.wheels.map(|wheels| {
            let moved = self.moved(&wheels, &turns, vehicle.steer);
            let back = self.to_vehicle.inverse();
            let bones = moved.iter().map(|moved| back * *moved * self.to_vehicle);
            std::iter::once(Mat4::IDENTITY).chain(bones).collect()
        });
        ModelInstance {
            model,
            world: self.place(vehicle),
            cast_shadows,
            pose,
        }
    }

    /// What takes each bone from rest to where it is, in the space of the vehicle.
    fn moved(&self, wheels: &[usize; 4], turns: &[Turn; 4], steer: f32) -> Vec<Mat4> {
        // The ends of the shocks do not depend on where they point.
        let moved = self.pass(wheels, turns, steer, None);
        let ends: Vec<Vec3> = (moved.iter().zip(&self.joints))
            .map(|(moved, joint)| moved.transform_point3(joint.at))
            .collect();
        self.pass(wheels, turns, steer, Some(&ends))
    }

    /// The same, with the bones that are aimed left as their parents hold them unless
    /// `ends`, the places of the bones, are given.
    fn pass(
        &self,
        wheels: &[usize; 4],
        turns: &[Turn; 4],
        steer: f32,
        ends: Option<&[Vec3]>,
    ) -> Vec<Mat4> {
        let mut moved: Vec<Mat4> = Vec::with_capacity(self.joints.len());
        for (index, joint) in self.joints.iter().enumerate() {
            let carried = joint.parent.map_or(Mat4::IDENTITY, |parent| moved[parent]);
            let about = |at: Vec3, up: f32, turn: Quat| {
                carried
                    * Mat4::from_rotation_translation(turn, at + Vec3::Y * up)
                    * Mat4::from_translation(-at)
            };
            moved.push(match joint.role {
                Role::Carried => carried,
                Role::Axle(pair) => {
                    let [left, right] = pair.map(|wheel| self.joints[wheels[wheel]].at);
                    let [down, up] = pair.map(|wheel| turns[wheel].travel);
                    let tilt = (up - down).atan2(right.x - left.x);
                    about(
                        0.5 * (left + right),
                        0.5 * (down + up),
                        Quat::from_rotation_z(tilt),
                    )
                }
                Role::Wheel {
                    wheel,
                    lifts,
                    steers,
                    spins,
                } => {
                    let turn = turns[wheel];
                    let some = |does: bool, value: f32| if does { value } else { 0.0 };
                    let turned = Quat::from_rotation_y(some(steers, turn.steer))
                        * Quat::from_rotation_x(some(spins, -turn.angle));
                    about(joint.at, some(lifts, turn.travel), turned)
                }
                Role::SteeringWheel => {
                    let turned = Quat::from_axis_angle(joint.axis, STEERING_RATIO * steer);
                    about(joint.at, 0.0, turned)
                }
                Role::Aimed(other) => match ends {
                    Some(ends) => {
                        let rest = self.joints[other].at - joint.at;
                        let now = carried
                            .inverse()
                            .transform_vector3(ends[other] - ends[index]);
                        let turned = match (rest.try_normalize(), now.try_normalize()) {
                            (Some(rest), Some(now)) => Quat::from_rotation_arc(rest, now),
                            _ => Quat::IDENTITY,
                        };
                        about(joint.at, 0.0, turned)
                    }
                    None => carried,
                },
            });
        }
        moved
    }
}

/// What a bone is, given those before it.
fn role(
    bones: &[Bone],
    names: &[Vec<String>],
    wheels: &[usize; 4],
    before: &[Joint],
    index: usize,
) -> Role {
    let has = |any: &[&str]| names[index].iter().any(|word| any.contains(&word.as_str()));
    if has(&["wheel"]) && has(&["steering", "steer"]) {
        return Role::SteeringWheel;
    }
    // The wheels that hang from it, or that it is.
    let held: Vec<usize> = (0..4)
        .filter(|&wheel| {
            wheels[wheel] == index || above(bones, wheels[wheel]).any(|bone| bone == index)
        })
        .collect();
    match held[..] {
        [left, right] if left / 2 == right / 2 && has(&["axle"]) => {
            return Role::Axle([left, right]);
        }
        [wheel] if wheels[wheel] == index || has(&["steer", "knuckle", "upright"]) => {
            let done =
                |what: fn(&Role) -> bool| above(bones, index).any(|bone| what(&before[bone].role));
            return Role::Wheel {
                wheel,
                lifts: !done(|role| matches!(role, Role::Axle(_) | Role::Wheel { .. })),
                steers: !done(|role| matches!(role, Role::Wheel { .. })),
                spins: wheels[wheel] == index,
            };
        }
        _ => {}
    }
    if has(&["shock", "spring", "damper", "strut"]) {
        let other = |word: &String| match word.as_str() {
            "upper" => "lower".into(),
            "lower" => "upper".into(),
            "top" => "bottom".into(),
            "bottom" => "top".into(),
            _ => word.clone(),
        };
        let wanted: Vec<String> = names[index].iter().map(other).collect();
        if let Some(other) = names.iter().position(|name| *name == wanted) {
            if other != index {
                return Role::Aimed(other);
            }
        }
    }
    Role::Carried
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Jeep that faces +Z, with the two axles of the real one: its wheels go where those
    /// of the simulation do, and its shocks point at each other.
    #[test]
    fn the_bones_follow_the_wheels() {
        let mut bones: Vec<Bone> = Vec::new();
        let mut add = |name: &str, parent: Option<u32>, x: f32, y: f32, z: f32| {
            bones.push(Bone {
                name: name.into(),
                parent,
                rest: Mat4::from_translation(Vec3::new(x, y, z)),
            });
            Some(bones.len() as u32 - 1)
        };
        let chassis = add("chassis", None, 0.0, 0.6, 0.0);
        let front = add("axle_F", chassis, 0.0, 0.44, 1.5);
        let steer = add("steer_FL", front, 0.7, 0.44, 1.5);
        add("wheel_FL", steer, 0.85, 0.44, 1.5);
        add("wheel_FR", front, -0.85, 0.44, 1.5);
        let rear = add("axle_R", chassis, 0.0, 0.44, -1.5);
        add("wheel_RL", rear, 0.85, 0.44, -1.5);
        add("wheel_RR", rear, -0.85, 0.44, -1.5);
        let lower = add("shock_RL_lower", rear, 0.5, 0.4, -1.6);
        let upper = add("shock_RL_upper", chassis, 0.4, 0.9, -1.6);
        add("steering_wheel", chassis, 0.4, 1.2, 0.2);
        let bounds = [Vec3::new(-1.0, 0.0, -2.3), Vec3::new(1.0, 1.9, 2.3)];
        let rig = Rig::new(&bones, bounds, Vec3::ONE);
        assert_eq!(rig.wheels, Some([3, 4, 6, 7]));
        assert_eq!(rig.joints[10].role, Role::SteeringWheel);

        let travels = [0.05, -0.02, -0.08, 0.1];
        let turns = travels.map(|travel| Turn {
            travel,
            steer: 0.4,
            angle: 1.0,
        });
        let moved = rig.moved(&[3, 4, 6, 7], &turns, 0.4);
        let place = |bone: usize| moved[bone].transform_point3(rig.joints[bone].at);
        for (wheel, bone) in [3, 4, 6, 7].into_iter().enumerate() {
            let hub = spec::hub_rest(wheel < 2, if wheel % 2 == 0 { -1.0 } else { 1.0 });
            let at = place(bone);
            assert!(at.x * hub.x > 0.0 && at.z * hub.z > 0.0);
            assert!((at.y - rig.joints[bone].at.y - travels[wheel]).abs() < 1.0e-3);
            // It steers, with a bone for it or without.
            let axle = moved[bone].transform_vector3(Vec3::X);
            assert!((axle.z.atan2(axle.x) + 0.4).abs() < 0.01);
        }
        let (lower, upper) = (lower.unwrap() as usize, upper.unwrap() as usize);
        let rest = rig.joints[upper].at - rig.joints[lower].at;
        for bone in [lower, upper] {
            let along = moved[bone].transform_vector3(rest).normalize();
            assert!(along.abs_diff_eq((place(upper) - place(lower)).normalize(), 1.0e-4));
        }
    }
}
