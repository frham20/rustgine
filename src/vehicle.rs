//! The Jeep that Play drives: a rigid body on four wheels, each with a suspension of its
//! own. Nothing pushes the body along: the engine and the brakes turn the wheels, and
//! only the grip of the tires on the ground moves the vehicle, or holds it.
//!
//! Metres, kilograms, seconds, newtons and radians. In the space of the body the origin
//! is the center of mass, -Z is forward, +X is right and +Y is up. No Direct3D.

pub mod chase;
mod drivetrain;
pub mod looks;
pub mod rig;
mod spec;
mod stability;
mod tire;

use crate::collision::{self, Boulder, Contact, Cuboid, Obstacles, Part};
use drivetrain::Drivetrain;
use glam::{Mat4, Quat, Vec2, Vec3};
use stability::{Help, Motion};
use tire::Tire;

/// The physics step, in seconds: short enough for the stiff springs of the tires.
const STEP: f32 = 1.0 / 480.0;
/// The most time that a slow frame makes the physics catch up with.
const MAX_CATCH_UP: f32 = 0.1;
const GRAVITY: Vec3 = Vec3::new(0.0, -9.81, 0.0);
/// The distance across which the slope of the ground is measured under the hull.
const SLOPE_M: f32 = 0.2;
/// A vehicle that stays this close to one place and this way, in metres and radians, for
/// this many steps while no key drives it goes to sleep. The springs and the tires never
/// quite stop, and what it moves then is under the first of these.
const REST_M: f32 = 0.002;
const REST_RAD: f32 = 0.002;
const REST_STEPS: u32 = 480;
/// What a hub and a wheel may still do then, in metres and radians a second.
const REST_RISE: f32 = 0.01;
const REST_SPIN: f32 = 0.1;
/// A sleeping vehicle wakes when the ground under a wheel is no longer where it was.
const WAKE_GROUND_M: f32 = 0.001;

/// The keys that drive, as they are held.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Controls {
    pub accelerate: bool,
    /// Brakes; pressed again once stopped, backs up.
    pub brake: bool,
    /// -1 to the left, 1 to the right.
    pub steer: f32,
    pub handbrake: bool,
}

/// What may be changed of the Jeep for one vehicle: the factors are 1 for the real one.
#[derive(Clone, Copy, PartialEq)]
pub struct Tuning {
    /// Of the torque of the engine.
    pub engine: f32,
    /// Of what the tires hold.
    pub grip: f32,
    /// Of the torque of the brakes.
    pub brakes: f32,
    /// Of the rate of the springs.
    pub springs: f32,
    /// The farthest that the front wheels turn, in radians.
    pub max_steer: f32,
    /// The engine pushes no more past this speed, in m/s.
    pub top_speed: f32,
    pub stability_control: bool,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            engine: 1.0,
            grip: 1.0,
            brakes: 1.0,
            springs: 1.0,
            max_steer: spec::MAX_STEER,
            top_speed: spec::TOP_SPEED,
            stability_control: true,
        }
    }
}

/// A tire this far over the ground still throws it up.
const CONTACT_M: f32 = 0.12;

/// Where the body is.
#[derive(Clone, Copy)]
struct Pose {
    position: Vec3,
    rotation: Quat,
}

struct Wheel {
    /// Where the hub is in the body when the vehicle stands still on level ground.
    rest: Vec3,
    front: bool,
    /// How far the suspension holds the hub above `rest`.
    travel: f32,
    /// The velocity of the hub in the world, along the up axis of the body.
    rise: f32,
    /// The turn of the wheel about the up axis: positive is to the left.
    steer: f32,
    /// The speed of the rotation, positive when it rolls forward, and its angle.
    spin: f32,
    angle: f32,
    tire: Tire,
}

/// What a sleeping vehicle was left with: a change of any of it wakes it.
#[derive(PartialEq)]
struct Sleep {
    handbrake: bool,
    tuning: Tuning,
    water: f32,
}

pub struct Vehicle {
    pub tuning: Tuning,
    /// What around it is solid besides the ground: the trees that are near, whose trunks
    /// are all that stops it, and the rocks.
    pub obstacles: Obstacles,
    /// The boxes of the body that run into them: `spec::SOLIDS`, or those set by hand
    /// on its model.
    pub solids: Vec<Cuboid>,
    pose: Pose,
    /// The pose a step ago, to draw between the two.
    previous: Pose,
    velocity: Vec3,
    /// In the world.
    angular_velocity: Vec3,
    /// Front left, front right, rear left, rear right.
    wheels: [Wheel; 4],
    drivetrain: Drivetrain,
    /// The angle of the steering, positive to the left.
    steer: f32,
    /// Physics time that has not been stepped yet.
    time: f32,
    /// Where it was when it last moved, and for how many steps it has stayed there.
    rest: Pose,
    rested: u32,
    /// Set while it stands still: no step is made, so that nothing of it changes.
    sleep: Option<Sleep>,
    /// The ground under the four hubs when it went to sleep.
    ground_at_sleep: [f32; 4],
}

impl Vehicle {
    /// Holds the vehicle `drop` metres above the ground at `at`, along its slope, headed
    /// as a camera of this yaw. It falls from there.
    pub fn new(at: Vec2, yaw: f32, drop: f32, ground: &impl Fn(Vec2) -> f32) -> Self {
        let heading = Vec2::new(yaw.sin(), -yaw.cos());
        let side = Vec2::new(-heading.y, heading.x);
        let hub = spec::hub_rest(true, 1.0);
        let along = |direction: Vec2, reach: f32| {
            let rise = ground(at + direction * reach) - ground(at - direction * reach);
            Vec3::new(direction.x, 0.5 * rise / reach, direction.y)
        };
        let back = -along(heading, -hub.z).normalize();
        let up = back.cross(along(side, hub.x)).normalize();
        let right = up.cross(back);
        let rotation = Quat::from_mat3(&glam::Mat3::from_cols(right, up, back)).normalize();
        let mut position = Vec3::new(at.x, 0.0, at.y);
        let wheels =
            [(true, -1.0), (true, 1.0), (false, -1.0), (false, 1.0)].map(|(front, x)| Wheel {
                rest: spec::hub_rest(front, x),
                front,
                travel: -spec::DROOP_M,
                rise: 0.0,
                steer: 0.0,
                spin: 0.0,
                angle: 0.0,
                tire: Tire::default(),
            });
        // The wheel that is the nearest to the ground is at the wanted height.
        position.y = wheels
            .iter()
            .map(|wheel| {
                let hub = position + rotation * (wheel.rest + Vec3::Y * wheel.travel);
                ground(Vec2::new(hub.x, hub.z)) + spec::TIRE_RADIUS_M + drop - hub.y
            })
            .fold(f32::MIN, f32::max);
        let pose = Pose { position, rotation };
        Self {
            tuning: Tuning::default(),
            obstacles: Obstacles::default(),
            solids: spec::SOLIDS.to_vec(),
            pose,
            previous: pose,
            velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            wheels,
            drivetrain: Drivetrain::default(),
            steer: 0.0,
            time: 0.0,
            rest: pose,
            rested: 0,
            sleep: None,
            ground_at_sleep: [0.0; 4],
        }
    }

    /// Lets `seconds` go by. `ground` is the height of the ground at a place, and `water`
    /// the level of the water.
    pub fn update(
        &mut self,
        seconds: f32,
        controls: Controls,
        ground: &impl Fn(Vec2) -> f32,
        water: f32,
    ) {
        // The rocks that it climbs are ground to all that follows.
        let rocks = self.obstacles.rocks.clone();
        let climbed = self.climbed();
        let ground = &|at: Vec2| collision::ground_with(&rocks, at, ground(at), climbed);
        let idle = !controls.accelerate && !controls.brake && controls.steer == 0.0;
        let as_left = Sleep {
            handbrake: controls.handbrake,
            tuning: self.tuning,
            water,
        };
        if let Some(sleep) = &self.sleep {
            let under = self.ground_under(ground);
            let moved = (under.iter().zip(self.ground_at_sleep))
                .any(|(now, then)| (now - then).abs() > WAKE_GROUND_M);
            if idle && !moved && *sleep == as_left {
                return;
            }
            self.sleep = None;
            self.rested = 0;
        }
        self.time += seconds.clamp(0.0, MAX_CATCH_UP);
        while self.time >= STEP {
            self.time -= STEP;
            self.previous = self.pose;
            self.step(controls, ground, water);
            if idle && self.stands() {
                self.rested += 1;
            } else {
                self.rested = 0;
                self.rest = self.pose;
            }
        }
        if self.rested >= REST_STEPS {
            self.fall_asleep(ground);
            self.sleep = Some(as_left);
        }
    }

    /// Whether it is still where it was when it last moved, with nothing left moving.
    fn stands(&self) -> bool {
        self.pose.position.distance(self.rest.position) < REST_M
            && self.pose.rotation.angle_between(self.rest.rotation) < REST_RAD
            && self.steer == 0.0
            && self.drivetrain.released()
            && (self.wheels.iter())
                .all(|wheel| wheel.rise.abs() < REST_RISE && wheel.spin.abs() < REST_SPIN)
    }

    /// Stops all that moves, so that what is drawn of it stays the same to the last bit.
    fn fall_asleep(&mut self, ground: &impl Fn(Vec2) -> f32) {
        self.velocity = Vec3::ZERO;
        self.angular_velocity = Vec3::ZERO;
        for wheel in &mut self.wheels {
            wheel.rise = 0.0;
            wheel.spin = 0.0;
        }
        self.previous = self.pose;
        self.time = 0.0;
        self.ground_at_sleep = self.ground_under(ground);
    }

    fn ground_under(&self, ground: &impl Fn(Vec2) -> f32) -> [f32; 4] {
        let Pose { position, rotation } = self.pose;
        std::array::from_fn(|i| {
            let hub = position + rotation * self.wheels[i].rest;
            ground(Vec2::new(hub.x, hub.z))
        })
    }

    /// The pose between the last two physics steps.
    fn shown(&self) -> Pose {
        let blend = (self.time / STEP).clamp(0.0, 1.0);
        Pose {
            position: self.previous.position.lerp(self.pose.position, blend),
            rotation: self.previous.rotation.slerp(self.pose.rotation, blend),
        }
    }

    /// Where the rear tires touch the ground: none for one that is off it.
    pub fn rear_contacts(&self, ground: &impl Fn(Vec2) -> f32) -> [Option<Vec3>; 2] {
        let matrix = self.matrix();
        [&self.wheels[2], &self.wheels[3]].map(|wheel| {
            let hub = matrix.transform_point3(wheel.rest + Vec3::Y * wheel.travel);
            let height = ground(Vec2::new(hub.x, hub.z));
            let off = hub.y - spec::TIRE_RADIUS_M - height;
            (off < CONTACT_M).then_some(hub.with_y(height))
        })
    }

    /// From the space of the body to the world.
    fn matrix(&self) -> Mat4 {
        let pose = self.shown();
        Mat4::from_rotation_translation(pose.rotation, pose.position)
    }

    pub fn position(&self) -> Vec3 {
        self.shown().position
    }

    /// The yaw of a camera that looks where the vehicle is headed, unless it points
    /// straight up or down.
    pub fn yaw(&self) -> Option<f32> {
        let forward = self.shown().rotation * Vec3::NEG_Z;
        let flat = Vec2::new(forward.x, forward.z);
        (flat.length() > 0.2).then(|| flat.x.atan2(-flat.y))
    }

    /// In metres per second along its own axis, negative in reverse.
    pub fn speed(&self) -> f32 {
        self.velocity.dot(self.pose.rotation * Vec3::NEG_Z)
    }

    fn turn_steering(&mut self, wanted: f32) {
        // A key is all or nothing: at speed it turns the wheels no farther than what the
        // tires can use.
        let speed = self.speed();
        let most = spec::STEER_ACCEL * self.tuning.grip;
        let useful = (spec::WHEELBASE_M * most / (speed * speed).max(0.1)).atan();
        let limit = (useful + spec::STEER_SLIP).min(self.tuning.max_steer);
        let target = -wanted.clamp(-1.0, 1.0) * limit;
        let back = target.abs() < self.steer.abs() || target * self.steer < 0.0;
        let seconds = if back {
            spec::UNSTEER_SECONDS
        } else {
            spec::STEER_SECONDS
        };
        let step = limit / seconds * STEP;
        self.steer += (target - self.steer).clamp(-step, step);
        // The inner wheel turns more, so that both roll around the same center.
        let curve = self.steer.tan() / spec::WHEELBASE_M;
        for wheel in self.wheels.iter_mut().filter(|wheel| wheel.front) {
            let slope = spec::WHEELBASE_M * curve / (1.0 + curve * wheel.rest.x);
            wheel.steer = slope.atan();
        }
    }

    fn step(&mut self, controls: Controls, ground: &impl Fn(Vec2) -> f32, water: f32) {
        self.turn_steering(controls.steer);
        let speed = self.speed();
        let spins = [0, 1, 2, 3].map(|i| self.wheels[i].spin);
        let Pose { position, rotation } = self.pose;
        let [right, up, forward] = [Vec3::X, Vec3::Y, Vec3::NEG_Z].map(|axis| rotation * axis);
        let travels = [0, 1, 2, 3].map(|i| self.wheels[i].travel);
        // The driver who pulls the handbrake wants to slide.
        let help = if controls.handbrake || !self.tuning.stability_control {
            Help::NONE
        } else {
            let sunk = travels[0] + travels[2] - travels[1] - travels[3];
            stability::help(&Motion {
                speed,
                steer: self.steer,
                turning: self.angular_velocity.dot(up),
                lean: sunk / (4.0 * spec::hub_rest(true, 1.0).x),
                leaning: -self.angular_velocity.dot(forward),
                grip: self.tuning.grip,
            })
        };
        let tuning = self.tuning;
        let power = self
            .drivetrain
            .step(controls, &help, &tuning, speed, spins, STEP);
        let mut force = Vec3::ZERO;
        let mut torque = Vec3::ZERO;
        for (i, wheel) in self.wheels.iter_mut().enumerate() {
            let arm = rotation * (wheel.rest + Vec3::Y * wheel.travel);
            let hub = position + arm;
            let carried = self.velocity + self.angular_velocity.cross(arm);
            let closing = wheel.rise - carried.dot(up);

            // The sway bars resist the difference between the two wheels of an axle.
            let sway = spec::sway_bar(wheel.front) * (travels[i] - travels[i ^ 1]);
            let spring =
                spec::suspension(wheel.front, wheel.travel, closing, tuning.springs) + sway;
            force += up * spring;
            torque += arm.cross(up * spring);

            let (sin, cos) = wheel.steer.sin_cos();
            let heading = forward * cos - right * sin;
            let axle = right * cos + forward * sin;
            let moving = carried + up * closing;
            let push = wheel.tire.step(
                hub,
                heading,
                axle,
                moving,
                wheel.spin,
                tuning.grip,
                ground,
                STEP,
            );

            // The suspension takes what is along its axis, and the body the rest, at the
            // place where the tire touches the ground.
            let lift = push.force.dot(up);
            let shove = push.force - up * lift;
            let touch = push.at - hub;
            force += shove;
            torque += (arm + touch).cross(shove);
            wheel.rise += ((lift - spring) / spec::WHEEL_MASS_KG + GRAVITY.dot(up)) * STEP;

            // The ground turns the wheel back; the shafts and the brakes, which are held
            // by the body, turn the body the other way.
            let resisted = touch.cross(push.force).dot(axle);
            let inertia = power.inertia;
            let driven = power.drive[i];
            let free = wheel.spin + (driven - resisted) / inertia * STEP;
            let rolling = push.load * spec::ROLLING_RESISTANCE * spec::TIRE_RADIUS_M;
            let slowed = |torque: f32| {
                let most = torque / inertia * STEP;
                free.clamp(-most, most)
            };
            let stopping = power.brake[i];
            wheel.spin = free - slowed(stopping + rolling);
            let braked = -slowed(stopping) * inertia / STEP;
            torque += axle * (driven + braked - touch.cross(shove).dot(axle));
            wheel.angle = (wheel.angle + wheel.spin * STEP).rem_euclid(std::f32::consts::TAU);
        }
        self.hull(ground, &mut force, &mut torque);
        self.drag(water, &mut force, &mut torque);

        // The wheels are carried along by the body, but go up and down by themselves.
        let lift = force.dot(up);
        let acceleration =
            GRAVITY + up * (lift / spec::SPRUNG_KG) + (force - up * lift) / spec::MASS_KG;
        self.velocity += acceleration * STEP;
        let turning = rotation.inverse() * self.angular_velocity;
        let twist = rotation.inverse() * torque - turning.cross(spec::INERTIA * turning);
        self.angular_velocity += rotation * (twist / spec::INERTIA) * STEP;
        self.pose.position += self.velocity * STEP;
        let turned = Quat::from_scaled_axis(self.angular_velocity * STEP);
        self.pose.rotation = (turned * rotation).normalize();
        for wheel in &mut self.wheels {
            let arm = rotation * (wheel.rest + Vec3::Y * wheel.travel);
            let carried = self.velocity + self.angular_velocity.cross(arm);
            wheel.travel += (wheel.rise - carried.dot(up)) * STEP;
        }
        self.run_into_obstacles();
    }

    /// Whether it would stand at `at`, headed as `yaw`, with no rock under it. `ground`
    /// is the height of the ground at a place.
    pub fn stands_clear(
        rocks: &[Boulder],
        at: Vec2,
        yaw: f32,
        ground: &impl Fn(Vec2) -> f32,
    ) -> bool {
        // A rock that shows less than this does not throw it.
        const SHOWING_M: f32 = 0.2;
        let (sin, cos) = yaw.sin_cos();
        let (ahead, right) = (Vec2::new(sin, -cos), Vec2::new(cos, sin));
        (-5..=5).all(|along| {
            (-2..=2).all(|aside| {
                let place = at + ahead * (0.5 * along as f32) + right * (0.5 * aside as f32);
                (rocks.iter())
                    .filter_map(|rock| rock.top(place))
                    .all(|top| top - ground(place) <= SHOWING_M)
            })
        })
    }

    /// The height of the rocks that it climbs: those no higher are ground.
    fn climbed(&self) -> f32 {
        self.pose.position.y - spec::CLIMBED_UNDER_M
    }

    /// The trunks and the rocks that the body has run into stop it.
    fn run_into_obstacles(&mut self) {
        let obstacles = std::mem::take(&mut self.obstacles);
        let solids = std::mem::take(&mut self.solids);
        for part in &solids {
            for trunk in &obstacles.trunks {
                let pose = self.pose;
                if let Some(contact) = collision::meet(pose.position, pose.rotation, part, trunk) {
                    self.bounce_off(contact);
                }
            }
            for rock in &obstacles.rocks {
                let pose = self.pose;
                let climbed = self.climbed();
                if let Some(contact) = rock.meet(pose.position, pose.rotation, part, climbed) {
                    self.bounce_off(contact);
                }
            }
        }
        self.obstacles = obstacles;
        self.solids = solids;
    }

    /// What the body has run into does not give way, so that what carries the body toward
    /// it is taken from its motion at once, whatever its speed, and the body is put back
    /// outside.
    fn bounce_off(&mut self, contact: Contact) {
        let rotation = self.pose.rotation;
        // The turn that a moment of momentum gives.
        let turn = |moment: Vec3| rotation * (rotation.inverse() * moment / spec::INERTIA);
        let arm = contact.at - self.pose.position;
        let normal = contact.normal;
        let moving = self.velocity + self.angular_velocity.cross(arm);
        let closing = -moving.dot(normal);
        if closing > 0.0 {
            // The speed that a unit of impulse along `way` gives the contact.
            let give = |way: Vec3| 1.0 / spec::MASS_KG + way.dot(turn(arm.cross(way)).cross(arm));
            let push = (1.0 + spec::CRASH_BOUNCE) * closing / give(normal);
            // Only along the ground: nothing holds the body up on a side.
            let mut sliding = moving + normal * closing;
            sliding.y = 0.0;
            let rub = sliding.try_normalize().map_or(Vec3::ZERO, |way| {
                way * (sliding.length() / give(way)).min(spec::BARK_GRIP * push)
            });
            let impulse = normal * push - rub;
            self.velocity += impulse / spec::MASS_KG;
            self.angular_velocity += turn(arm.cross(impulse));
        }
        self.pose.position += normal * contact.depth;
    }

    /// Gives its body the parts set by hand on its model, as boxes, or back its own.
    pub fn set_parts(&mut self, own: Option<Vec<Part>>) {
        self.solids = own.map_or_else(
            || spec::SOLIDS.to_vec(),
            |parts| parts.iter().map(Part::bounds).collect(),
        );
    }

    /// Adds the edges of what of it and around it is solid to `lines`.
    pub fn outline(&self, lines: &mut Vec<[Vec3; 2]>) {
        let pose = self.shown();
        for part in &self.solids {
            collision::outline_box(pose.position, pose.rotation, part, lines);
        }
        self.obstacles.outline(pose.position, false, lines);
    }

    /// The parts of the body that hit the ground.
    fn hull(&self, ground: &impl Fn(Vec2) -> f32, force: &mut Vec3, torque: &mut Vec3) {
        for corner in spec::HULL {
            let arm = self.pose.rotation * corner;
            let at = self.pose.position + arm;
            let xz = Vec2::new(at.x, at.z);
            let below = ground(xz) - at.y;
            if below <= 0.0 {
                continue;
            }
            let slope = |axis: Vec2| {
                let half = axis * 0.5 * SLOPE_M;
                (ground(xz + half) - ground(xz - half)) / SLOPE_M
            };
            let normal = Vec3::new(-slope(Vec2::X), 1.0, -slope(Vec2::Y)).normalize();
            let moving = self.velocity + self.angular_velocity.cross(arm);
            let away = moving.dot(normal);
            let press = spec::HULL_STIFFNESS * below * normal.y - spec::HULL_DAMPING * away;
            let press = press.max(0.0);
            let sliding = moving - normal * away;
            let rub = (sliding * spec::HULL_DAMPING).clamp_length_max(spec::HULL_GRIP * press);
            let push = normal * press - rub;
            *force += push;
            *torque += arm.cross(push);
        }
    }

    /// The air, and the water that the vehicle wades in.
    fn drag(&self, water: f32, force: &mut Vec3, torque: &mut Vec3) {
        let speed = self.velocity.length();
        *force -= self.velocity * (spec::AIR_DRAG * speed);
        let bottom = self.pose.position.y - spec::CENTER_HEIGHT_M;
        let wet = ((water - bottom) / spec::HEIGHT_M).clamp(0.0, 1.0);
        *force -= self.velocity * (wet * (spec::WATER_DRAG + spec::WATER_DRAG_SQUARE * speed));
        *torque -= self.angular_velocity * (wet * spec::WATER_TURN_DRAG);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Camera;
    use crate::{collision::Capsule, models::rock};
    use std::sync::Arc;

    fn drive(vehicle: &mut Vehicle, seconds: f32, controls: Controls) {
        for _ in 0..(seconds * 60.0) as usize {
            vehicle.update(1.0 / 60.0, controls, &|_| 0.0, -10.0);
        }
    }

    /// The wheels do nothing in the air; on the ground they move the vehicle and stop it,
    /// and the suspension holds it at its height.
    #[test]
    fn only_the_grip_of_the_tires_moves_the_vehicle() {
        let go = Controls {
            accelerate: true,
            ..Default::default()
        };
        let stop = Controls {
            brake: true,
            ..Default::default()
        };
        let mut vehicle = Vehicle::new(Vec2::ZERO, 0.0, 10.0, &|_| 0.0);
        drive(&mut vehicle, 1.0, go);
        assert!(vehicle.wheels.iter().all(|wheel| wheel.spin > 1.0));
        assert!(vehicle.velocity.x.hypot(vehicle.velocity.z) < 0.01);

        let mut vehicle = Vehicle::new(Vec2::ZERO, 0.0, 0.5, &|_| 0.0);
        drive(&mut vehicle, 4.0, Controls::default());
        assert!((vehicle.position().y - spec::CENTER_HEIGHT_M).abs() < 0.01);
        assert!(vehicle.velocity.length() < 0.01);
        drive(&mut vehicle, 3.0, go);
        assert!(vehicle.speed() > 10.0 && vehicle.position().z < -10.0);
        drive(&mut vehicle, 4.0, stop);
        assert!(vehicle.velocity.length() < 0.05);
    }

    /// A Jeep that is left alone stops to the last bit, and so does the camera behind it:
    /// while they moved by a tenth of a millimetre, every shadow was drawn again at each
    /// frame. It still wakes for a key or for the ground, and still rolls down a slope.
    #[test]
    fn a_jeep_at_rest_stops_changing() {
        const HILL: f32 = 335.6;
        let flat = |_: Vec2| HILL;
        let at = Vec2::new(720.0, 1.0);
        let mut vehicle = Vehicle::new(at, 0.3, 0.7, &flat);
        let mut chase = chase::Chase::new(&vehicle, 0.3, chase::DISTANCE_M);
        let mut camera = Camera::start(8_000.0, HILL);
        let mut frame = |vehicle: &mut Vehicle, controls, ground: &dyn Fn(Vec2) -> f32| {
            vehicle.update(1.0 / 144.0, controls, &ground, 0.0);
            chase.update(1.0 / 144.0, Vec2::ZERO, vehicle);
            chase.place(&mut camera, vehicle, chase::DRIVER_EYE, 0.0, ground);
            (vehicle.matrix(), camera.eye)
        };
        for _ in 0..144 * 5 {
            frame(&mut vehicle, Controls::default(), &flat);
        }
        let still = frame(&mut vehicle, Controls::default(), &flat);
        for _ in 0..144 {
            assert_eq!(frame(&mut vehicle, Controls::default(), &flat), still);
        }
        // The ground is dug under it.
        let dug = |_: Vec2| HILL - 0.3;
        for _ in 0..144 {
            frame(&mut vehicle, Controls::default(), &dug);
        }
        assert!(vehicle.position().y < still.0.w_axis.y - 0.2);
        for _ in 0..144 * 5 {
            frame(&mut vehicle, Controls::default(), &dug);
        }
        assert!(vehicle.sleep.is_some());
        // A pedal wakes it.
        let go = Controls {
            accelerate: true,
            ..Default::default()
        };
        for _ in 0..144 {
            frame(&mut vehicle, go, &dug);
        }
        assert!(vehicle.speed() > 1.0);
        // Left on a slope of 1 in 20 without a brake, it rolls away.
        let slope = |xz: Vec2| 0.05 * xz.y;
        let mut vehicle = Vehicle::new(Vec2::ZERO, 0.0, 0.1, &slope);
        drive_on(&mut vehicle, 8.0, &slope);
        assert!(vehicle.sleep.is_none() && vehicle.position().z < -2.0);
    }

    /// A trunk stops the Jeep at any speed, and one that a corner catches turns it.
    #[test]
    fn a_trunk_stops_the_jeep() {
        let go = Controls {
            accelerate: true,
            ..Default::default()
        };
        let post = |x: f32, z: f32| Capsule {
            from: Vec3::new(x, 0.0, z),
            to: Vec3::new(x, 10.0, z),
            radius: 0.2,
        };
        for speed in [2.0, 20.0, 44.0] {
            let mut vehicle = Vehicle::new(Vec2::ZERO, 0.0, 0.0, &|_| 0.0);
            drive(&mut vehicle, 1.0, Controls::default());
            vehicle.velocity = Vec3::new(0.0, 0.0, -speed);
            for wheel in &mut vehicle.wheels {
                wheel.spin = speed / spec::TIRE_RADIUS_M;
            }
            vehicle.obstacles.trunks = vec![post(0.0, -20.0)];
            drive(&mut vehicle, 12.0, go);
            // The front bumper, 2.2 m ahead of the center of mass, rests on the bark.
            let z = vehicle.position().z;
            assert!((-17.8..-17.3).contains(&z), "{speed}: {z}");
            assert!((vehicle.pose.rotation * Vec3::Y).y > 0.9);
        }
        let mut vehicle = Vehicle::new(Vec2::ZERO, 0.0, 0.0, &|_| 0.0);
        drive(&mut vehicle, 1.0, Controls::default());
        vehicle.velocity = Vec3::new(0.0, 0.0, -10.0);
        vehicle.obstacles.trunks = vec![post(0.9, -10.0)];
        drive(&mut vehicle, 2.0, Controls::default());
        // Its right corner is held back, so that it swings to the right.
        let heading = vehicle.pose.rotation * Vec3::NEG_Z;
        assert!(
            heading.x > 0.1 && vehicle.velocity.length() < 10.0,
            "{heading}"
        );
    }

    /// The wheels climb a low rock, and a high one stops the body.
    #[test]
    fn the_jeep_climbs_a_low_rock_and_stops_at_a_high_one() {
        let go = Controls {
            accelerate: true,
            ..Default::default()
        };
        // A rock of this half height and of 1.5 m around, its middle on level ground.
        let rock = |height: f32| {
            let level = rock::tests::block(Vec3::new(1.5, height, 1.5), true);
            let rock = Arc::new(rock::find(&level).unwrap());
            collision::forest_boulder(rock, Vec3::new(0.0, 0.0, -10.0), 1.0)
        };
        for (height, passes) in [(0.3, true), (2.0, false)] {
            let mut vehicle = Vehicle::new(Vec2::ZERO, 0.0, 0.0, &|_| 0.0);
            drive(&mut vehicle, 1.0, Controls::default());
            vehicle.obstacles.rocks = vec![rock(height)];
            let (mut highest, mut farthest): (f32, f32) = (0.0, 0.0);
            for _ in 0..300 {
                vehicle.update(1.0 / 60.0, go, &|_| 0.0, -100.0);
                highest = highest.max(vehicle.position().y);
                farthest = farthest.min(vehicle.position().z);
            }
            assert_eq!(farthest < -13.0, passes, "{height}: {farthest}");
            // Up onto the low one, and never thrown up by either.
            assert!(highest < 1.6, "{height}: {highest}");
            assert_eq!(highest > 0.9, passes, "{height}: {highest}");
        }
    }

    /// A rock that only the wheels of one side meet, at speed, does not roll it over.
    #[test]
    fn a_rock_under_one_side_does_not_roll_it() {
        let level = rock::tests::block(Vec3::new(0.7, 0.6, 0.7), true);
        let rock = Arc::new(rock::find(&level).unwrap());
        let mut vehicle = Vehicle::new(Vec2::ZERO, 0.0, 0.0, &|_| 0.0);
        drive(&mut vehicle, 1.0, Controls::default());
        vehicle.velocity = Vec3::new(0.0, 0.0, -11.0);
        for wheel in &mut vehicle.wheels {
            wheel.spin = 11.0 / spec::TIRE_RADIUS_M;
        }
        vehicle.obstacles.rocks = vec![collision::forest_boulder(
            rock,
            Vec3::new(1.4, 0.0, -10.0),
            1.0,
        )];
        let mut upright: f32 = 1.0;
        for _ in 0..300 {
            vehicle.update(1.0 / 60.0, Controls::default(), &|_| 0.0, -100.0);
            upright = upright.min((vehicle.pose.rotation * Vec3::Y).y);
        }
        assert!(upright > 0.7, "{upright}");
    }

    fn drive_on(vehicle: &mut Vehicle, seconds: f32, ground: &impl Fn(Vec2) -> f32) {
        for _ in 0..(seconds * 60.0) as usize {
            vehicle.update(1.0 / 60.0, Controls::default(), ground, -100.0);
        }
    }

    /// With the pedal down, the steering held or thrown from side to side turns the vehicle
    /// about as hard as the real one can at any speed, without a spin and on its wheels.
    #[test]
    fn it_turns_like_the_real_one_and_stays_on_its_wheels() {
        for speed in [10.0, 20.0, 30.0, 40.0] {
            for period in [0.8, 1.5, 100.0] {
                let mut vehicle = Vehicle::new(Vec2::ZERO, 0.0, 0.0, &|_| 0.0);
                let mut controls = Controls {
                    accelerate: true,
                    ..Default::default()
                };
                while vehicle.speed() < speed {
                    drive(&mut vehicle, 0.1, controls);
                }
                for i in 0..60 {
                    let turns = (i as f32 * 0.1 / period) as i32;
                    controls.steer = if turns % 2 == 0 { 1.0 } else { -1.0 };
                    drive(&mut vehicle, 0.1, controls);
                    assert!((vehicle.pose.rotation * Vec3::Y).y > 0.98);
                    let way = vehicle.velocity.normalize();
                    let heading = vehicle.pose.rotation * Vec3::NEG_Z;
                    assert!(way.dot(heading) > 15f32.to_radians().cos());
                    if period > 6.0 && i == 30 {
                        let sideways = vehicle.velocity.length() * vehicle.angular_velocity.y;
                        assert!((5.5..8.5).contains(&sideways.abs()));
                    }
                }
            }
        }
    }
}
