//! Renderer-independent freecam movement math. Host-specific pose application
//! belongs in a verified runtime adapter, not in this crate.

pub mod path;

use scarlett_core::{CameraPose, Vec3};

/// Local-space movement input. Each component is expected in the range [-1, 1].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MoveInput {
    pub forward: f32,
    pub right: f32,
    pub up: f32,
}

/// Move a pose relative to its yaw and pitch, using RAGE world axes (+Y north, +Z up).
/// Forward/back follows the camera's viewing angle; strafing stays level and
/// `input.up` remains a world-vertical movement control.
pub fn translate_local(pose: &mut CameraPose, input: MoveInput, speed: f32, delta_seconds: f32) {
    let yaw = pose.orientation.yaw;
    let pitch = pose.orientation.pitch;
    let pitch_cos = pitch.cos();

    let forward = Vec3 {
        x: -yaw.sin() * pitch_cos,
        y: yaw.cos() * pitch_cos,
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

/// Move `current` toward `target` with exponential smoothing that behaves the same
/// at any frame rate. `time_constant` is the seconds needed to close about 63% of
/// the gap; zero disables smoothing.
pub fn smooth_toward(current: f32, target: f32, time_constant: f32, delta_seconds: f32) -> f32 {
    if time_constant <= 0.0 {
        return target;
    }
    current + (target - current) * (1.0 - (-delta_seconds.max(0.0) / time_constant).exp())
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
    fn smoothing_is_independent_of_frame_rate() {
        let one_step = smooth_toward(0.0, 1.0, 0.1, 0.1);
        let two_steps = smooth_toward(smooth_toward(0.0, 1.0, 0.1, 0.05), 1.0, 0.1, 0.05);
        assert!((one_step - two_steps).abs() < 1e-5);
        assert!(one_step > 0.6 && one_step < 0.65);
    }

    #[test]
    fn forward_follows_downward_camera_pitch() {
        let mut pose = CameraPose::default();
        pose.orientation.pitch = -std::f32::consts::FRAC_PI_4;
        translate_local(&mut pose, MoveInput { forward: 1.0, ..Default::default() }, 4.0, 0.5);
        assert!(pose.position.y > 0.0);
        assert!(pose.position.z < 0.0);
    }

    #[test]
    fn forward_follows_upward_camera_pitch() {
        let mut pose = CameraPose::default();
        pose.orientation.pitch = std::f32::consts::FRAC_PI_4;
        translate_local(&mut pose, MoveInput { forward: 1.0, ..Default::default() }, 4.0, 0.5);
        assert!(pose.position.y > 0.0);
        assert!(pose.position.z > 0.0);
    }

    #[test]
    fn strafing_stays_level_when_camera_is_pitched() {
        let mut pose = CameraPose::default();
        pose.orientation.pitch = -std::f32::consts::FRAC_PI_4;
        translate_local(&mut pose, MoveInput { right: 1.0, ..Default::default() }, 4.0, 0.5);
        assert!(pose.position.x > 0.0);
        assert_eq!(pose.position.z, 0.0);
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
