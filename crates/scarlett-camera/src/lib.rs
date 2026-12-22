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

/// Move a pose relative to its yaw and pitch, using world Z as up.
pub fn translate_local(pose: &mut CameraPose, input: MoveInput, speed: f32, delta_seconds: f32) {
    let yaw = pose.orientation.yaw;
    let pitch = pose.orientation.pitch;
    let forward = Vec3 {
        x: yaw.cos() * pitch.cos(),
        y: yaw.sin() * pitch.cos(),
        z: pitch.sin(),
    };
    let right = Vec3 { x: -yaw.sin(), y: yaw.cos(), z: 0.0 };
    let up = Vec3 { x: 0.0, y: 0.0, z: 1.0 };
    let distance = speed.max(0.0) * delta_seconds.max(0.0);
    pose.position.x += (forward.x * input.forward + right.x * input.right + up.x * input.up) * distance;
    pose.position.y += (forward.y * input.forward + right.y * input.right + up.y * input.up) * distance;
    pose.position.z += (forward.z * input.forward + right.z * input.right + up.z * input.up) * distance;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forward_input_moves_camera_forward() {
        let mut pose = CameraPose::default();
        translate_local(&mut pose, MoveInput { forward: 1.0, ..Default::default() }, 4.0, 0.5);
        assert!((pose.position.x - 2.0).abs() < 1e-5);
        assert!(pose.position.y.abs() < 1e-5);
    }
}
