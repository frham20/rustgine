//! A person on foot: walks on the terrain under earth's gravity, at the pace of
//! a human, with the eyes where the camera is.
//!
//! The editor's play mode drives it; the runtime could drive the same body
//! later. The physics runs at a fixed rate, whatever the frame rate is.

use crate::terrain::{
    floor::{Floor, EYE_HEIGHT_M},
    map::TerrainMap,
};
use glam::{Vec2, Vec3};

/// Earth's gravity, in m/s².
pub const GRAVITY: f32 = 9.81;
/// The usual pace of a walk and the pace of a run, in m/s.
pub const WALK_SPEED: f32 = 1.4;
pub const RUN_SPEED: f32 = 5.0;
/// How high a jump from the ground rises, in metres.
pub const JUMP_HEIGHT: f32 = 0.5;
/// The physics step, in seconds.
const STEP: f32 = 1.0 / 120.0;
/// The most time that a slow frame makes the physics catch up with.
const MAX_CATCH_UP: f32 = 0.1;
/// How fast the walk speeds up and slows down on the ground, in m/s². In the air
/// the body hardly steers.
const GROUND_ACCEL: f32 = 12.0;
const GROUND_BRAKE: f32 = 18.0;
const AIR_ACCEL: f32 = 1.5;
/// The steepest slope that can be climbed, as a rise over a run (about 50°).
const MAX_SLOPE: f32 = 1.19;
/// How far down a step the feet stay on the ground rather than fall, in metres.
const STEP_DOWN: f32 = 0.35;
/// A jump pressed this long before the feet land still counts.
const JUMP_BUFFER: f32 = 0.15;
/// In water that is this deep the walk starts to slow, and this deep it has
/// slowed to half; water deeper than `MAX_DEPTH` is a wall.
const WADE_FROM: f32 = 0.4;
const WADE_HALF: f32 = 1.2;
const MAX_DEPTH: f32 = 3.0;
/// The body does not walk farther than this beyond the edge of the map.
const OUTSIDE_LIMIT: f32 = 10_000.0;

/// What the player asks for in one frame.
#[derive(Clone, Copy, Default)]
pub struct Walk {
    /// Right and forward, each from -1 to 1.
    pub movement: Vec2,
    pub run: bool,
    /// The jump key went down in this frame.
    pub jump: bool,
}

pub struct Player {
    /// The soles of the feet.
    feet: Vec3,
    /// Where the feet were a step ago, to draw between the two.
    previous: Vec3,
    /// Horizontal velocity, and the vertical one apart.
    velocity: Vec2,
    fall: f32,
    grounded: bool,
    jump_buffer: f32,
    /// Physics time that has not been stepped yet.
    time: f32,
}

impl Player {
    /// Stands with the eyes at `eye`. A fall from there to the ground follows,
    /// from at most `max_drop` metres.
    pub fn new(eye: Vec3, floor: &Floor, max_drop: f32) -> Self {
        let xz = Vec2::new(eye.x, eye.z);
        let ground = floor.standing_level(xz);
        let feet = Vec3::new(
            eye.x,
            (eye.y - EYE_HEIGHT_M).clamp(ground, ground + max_drop),
            eye.z,
        );
        Self {
            feet,
            previous: feet,
            velocity: Vec2::ZERO,
            fall: 0.0,
            grounded: false,
            jump_buffer: 0.0,
            time: 0.0,
        }
    }

    /// The eyes, between the last two physics steps.
    pub fn eye(&self) -> Vec3 {
        let blend = (self.time / STEP).clamp(0.0, 1.0);
        self.previous.lerp(self.feet, blend) + Vec3::Y * EYE_HEIGHT_M
    }

    /// The eyes at the last physics step.
    pub fn latest_eye(&self) -> Vec3 {
        self.feet + Vec3::Y * EYE_HEIGHT_M
    }

    /// Lets `seconds` go by, facing `yaw` as the camera does.
    pub fn update(&mut self, seconds: f32, yaw: f32, walk: Walk, map: &TerrainMap, floor: &Floor) {
        if walk.jump {
            self.jump_buffer = JUMP_BUFFER;
        }
        self.time += seconds.clamp(0.0, MAX_CATCH_UP);
        while self.time >= STEP {
            self.time -= STEP;
            self.previous = self.feet;
            self.step(yaw, walk, map, floor);
        }
    }

    fn step(&mut self, yaw: f32, walk: Walk, map: &TerrainMap, floor: &Floor) {
        let (sin, cos) = yaw.sin_cos();
        let movement = walk.movement.clamp_length_max(1.0);
        let wish = Vec2::new(cos, sin) * movement.x + Vec2::new(sin, -cos) * movement.y;
        let ground = floor.standing_level(Vec2::new(self.feet.x, self.feet.z));
        let depth = (map.water_level - ground).max(0.0);
        let wading = 1.0 - 0.5 * ((depth - WADE_FROM) / (WADE_HALF - WADE_FROM)).clamp(0.0, 1.0);
        let speed = if walk.run { RUN_SPEED } else { WALK_SPEED } * wading;
        let wanted = wish * speed;
        let accel = match (self.grounded, wanted == Vec2::ZERO) {
            (true, true) => GROUND_BRAKE,
            (true, false) => GROUND_ACCEL,
            (false, _) => AIR_ACCEL,
        };
        self.velocity += (wanted - self.velocity).clamp_length_max(accel * STEP);
        self.jump_buffer = (self.jump_buffer - STEP).max(0.0);
        if self.grounded && self.jump_buffer > 0.0 {
            self.fall = (2.0 * GRAVITY * JUMP_HEIGHT).sqrt();
            self.grounded = false;
            self.jump_buffer = 0.0;
        }
        self.walk(map, floor);
        self.fall_or_stand(floor);
    }

    /// Moves across the ground by the velocity of one step, sliding along what
    /// cannot be climbed or waded.
    fn walk(&mut self, map: &TerrainMap, floor: &Floor) {
        let step = self.velocity * STEP;
        if step == Vec2::ZERO {
            return;
        }
        for (try_step, axis) in [
            (step, Vec2::ONE),
            (Vec2::new(step.x, 0.0), Vec2::X),
            (Vec2::new(0.0, step.y), Vec2::Y),
        ] {
            if try_step == Vec2::ZERO {
                continue;
            }
            if self.can_go(try_step, map, floor) {
                self.feet.x += try_step.x;
                self.feet.z += try_step.y;
                if axis != Vec2::ONE {
                    // The blocked direction stops, which is a slide.
                    self.velocity *= axis;
                }
                return;
            }
        }
        // Blocked on both axes: the body stops.
        self.velocity = Vec2::ZERO;
    }

    fn can_go(&self, step: Vec2, map: &TerrainMap, floor: &Floor) -> bool {
        let here = Vec2::new(self.feet.x, self.feet.z);
        let there = here + step;
        let limit = map.side_m() * 0.5 + OUTSIDE_LIMIT;
        if there.abs().max_element() > limit {
            return false;
        }
        let ground = floor.standing_level(there);
        // The ground that comes up to the feet too steeply is a wall.
        if ground - self.feet.y > MAX_SLOPE * step.length() + 0.02 {
            return false;
        }
        // So is water over the head, unless the way leads out of it.
        let depth = |p: Vec2| map.water_level - floor.standing_level(p);
        let next = depth(there);
        next <= MAX_DEPTH || next <= depth(here)
    }

    /// Falls under gravity, and lands, or stays on the ground that goes down.
    fn fall_or_stand(&mut self, floor: &Floor) {
        let ground = floor.standing_level(Vec2::new(self.feet.x, self.feet.z));
        let step = (self.velocity * STEP).length();
        if self.grounded && self.fall <= 0.0 && self.feet.y - ground <= STEP_DOWN + MAX_SLOPE * step
        {
            self.feet.y = ground;
            self.fall = 0.0;
            return;
        }
        // Exact for a constant pull, so that the fall does not depend on the step.
        self.feet.y += self.fall * STEP - 0.5 * GRAVITY * STEP * STEP;
        self.fall -= GRAVITY * STEP;
        if self.feet.y <= ground {
            self.feet.y = ground;
            self.fall = 0.0;
            self.grounded = true;
        } else {
            self.grounded = false;
        }
    }
}
