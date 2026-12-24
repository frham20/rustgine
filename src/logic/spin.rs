//! A logic that turns its entity on itself: the simplest one, to start another from.

use super::{Context, GameLogic, Visitor};
use glam::Quat;

pub struct Spin {
    /// Degrees per second of yaw, pitch and roll, with the signs of the Properties.
    turn: [f32; 3],
}

impl Default for Spin {
    fn default() -> Self {
        Self {
            turn: [45.0, 0.0, 0.0],
        }
    }
}

impl GameLogic for Spin {
    fn params(&mut self, visitor: &mut dyn Visitor) {
        visitor.vector(
            "Turn speed",
            "Degrees per second of yaw, about the up axis of the parent, then of pitch and \
             roll, about the axes of the entity.",
            [-720.0, 720.0],
            ["Yaw %.0f", "Pitch %.0f", "Roll %.0f"],
            &mut self.turn,
        );
    }

    fn update(&mut self, context: &mut Context) {
        let Some(id) = context.entity else {
            return;
        };
        let Some(mut transform) = context.world.transform(id) else {
            return;
        };
        let [yaw, pitch, roll] = self.turn.map(|speed| speed.to_radians() * context.seconds);
        transform.rotation = Quat::from_rotation_y(-yaw)
            * transform.rotation
            * Quat::from_rotation_x(pitch)
            * Quat::from_rotation_z(-roll);
        context.world.set_transform(id, transform);
    }
}
