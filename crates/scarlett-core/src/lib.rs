//! Runtime-independent domain types shared across SCARLETT components.

use serde::{Deserialize, Serialize};

/// Stable identifier for a feature exposed by a runtime adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    DetachedCamera,
    CameraFieldOfView,
    CameraRoll,
    TimeControl,
    WeatherControl,
    HideHud,
    ScreenshotCapture,
}

/// A camera position in game-world coordinates (units defined by the adapter).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// Camera orientation represented as yaw, pitch and roll in radians.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EulerAngles {
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CameraPose {
    pub position: Vec3,
    pub orientation: EulerAngles,
    pub vertical_fov_radians: f32,
}

impl Default for CameraPose {
    fn default() -> Self {
        Self {
            position: Vec3 { x: 0.0, y: 0.0, z: 0.0 },
            orientation: EulerAngles { yaw: 0.0, pitch: 0.0, roll: 0.0 },
            vertical_fov_radians: std::f32::consts::FRAC_PI_3,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_pose_has_reasonable_fov() {
        let pose = CameraPose::default();
        assert!(pose.vertical_fov_radians > 0.0);
        assert!(pose.vertical_fov_radians < std::f32::consts::PI);
    }
}
