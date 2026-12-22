//! Renderer-independent freecam movement math. Host-specific pose application
//! belongs in a verified runtime adapter, not in this crate.

use scarlett_core::{CameraPose, Vec3};

/// Local-space movement input. Each component is expected in the range [-1, 1].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MoveInput {
    pub forward: f32,
    pub right: f32,
    pub up: f32,
}

/// Move a pose relative to its yaw and pitch, using RAGE world axes (+Y north, +Z up).
pub fn translate_local(pose: &mut CameraPose, input: MoveInput, speed: f32, delta_seconds: f32) {
    let yaw = pose.orientation.yaw;
    let pitch = pose.orientation.pitch;

    let forward = Vec3 {
        x: -yaw.sin() * pitch.cos(),
        y: yaw.cos() * pitch.cos(),
        z: pitch.sin(),
    };
    let right = Vec3 {
        x: yaw.cos(),
        y: yaw.sin(),
        z: 0.0,
    };

    let mut dx = forward.x * input.forward + right.x * input.right;
    let mut dy = forward.y * input.forward + right.y * input.right;
    let mut dz = forward.z * input.forward + input.up;

    // Prevent diagonal movement from being faster than movement on one axis.
    let magnitude = (dx * dx + dy * dy + dz * dz).sqrt();
    if magnitude > 1.0 {
        dx /= magnitude;
        dy /= magnitude;
        dz /= magnitude;
    }

    let distance = speed.max(0.0) * delta_seconds.max(0.0);
    pose.position.x += dx * distance;
    pose.position.y += dy * distance;
    pose.position.z += dz * distance;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forward_at_zero_yaw_moves_north() {
        let mut pose = CameraPose::default();
        translate_local(
            &mut pose,
            MoveInput { forward: 1.0, ..Default::default() },
            4.0,
            0.5,
        );
        assert!(pose.position.x.abs() < 1e-5);
        assert!((pose.position.y - 2.0).abs() < 1e-5);
    }

    #[test]
    fn right_at_zero_yaw_moves_east() {
        let mut pose = CameraPose::default();
        translate_local(
            &mut pose,
            MoveInput { right: 1.0, ..Default::default() },
            4.0,
            0.5,
        );
        assert!((pose.position.x - 2.0).abs() < 1e-5);
        assert!(pose.position.y.abs() < 1e-5);
    }

    #[test]
    fn diagonal_movement_is_normalized() {
        let mut pose = CameraPose::default();
        translate_local(
            &mut pose,
            MoveInput { forward: 1.0, right: 1.0, up: 0.0 },
            4.0,
            0.5,
        );
        let distance = (pose.position.x.powi(2) + pose.position.y.powi(2)).sqrt();
        assert!((distance - 2.0).abs() < 1e-5);
    }
}
