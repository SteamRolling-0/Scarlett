//! Ready-made camera moves, and where world positions appear on screen.

use crate::persist::Spot;
use crate::playback;
use scarlett_core::{EulerAngles, Vec3};

pub const NAMES: [&str; 4] = ["Orbit Character", "Push In", "Rise Up", "Pan Across"];
const ORBIT_STEPS: u32 = 8;

fn forward(orientation: EulerAngles) -> Vec3 {
    let (yaw, pitch) = (orientation.yaw, orientation.pitch);
    Vec3 { x: -yaw.sin() * pitch.cos(), y: yaw.cos() * pitch.cos(), z: pitch.sin() }
}

/// The views for shot `shot`, starting from `view` with the character at
/// `character`.
pub fn build(shot: usize, view: Spot, character: Vec3) -> Vec<Spot> {
    let mut end = view;
    match shot {
        0 => {
            let (dx, dy) = (view.position.x - character.x, view.position.y - character.y);
            let radius = dx.hypot(dy).clamp(3.0, 40.0);
            let start = dy.atan2(dx);
            return (0..=ORBIT_STEPS)
                .map(|step| {
                    let angle = start + std::f32::consts::TAU * step as f32 / ORBIT_STEPS as f32;
                    let mut spot = view;
                    spot.position.x = character.x + radius * angle.cos();
                    spot.position.y = character.y + radius * angle.sin();
                    spot.orientation.roll = 0.0;
                    playback::aim(&mut spot, character, 1.0);
                    spot
                })
                .collect();
        }
        1 => {
            let ahead = forward(view.orientation);
            end.position.x += ahead.x * 8.0;
            end.position.y += ahead.y * 8.0;
            end.position.z += ahead.z * 8.0;
        }
        2 => {
            end.position.z += 12.0;
            end.orientation.pitch -= 0.5;
        }
        _ => end.orientation.yaw -= 60f32.to_radians(),
    }
    vec![view, end]
}

/// Where `point` appears from `view`, as fractions of the screen, or `None`
/// when it is behind the camera or off the screen.
pub fn project(view: Spot, point: Vec3, aspect: f32) -> Option<(f32, f32)> {
    let ahead = forward(view.orientation);
    let yaw = view.orientation.yaw;
    let level = Vec3 { x: yaw.cos(), y: yaw.sin(), z: 0.0 };
    let above = Vec3 {
        x: level.y * ahead.z - level.z * ahead.y,
        y: level.z * ahead.x - level.x * ahead.z,
        z: level.x * ahead.y - level.y * ahead.x,
    };
    let (sin, cos) = view.orientation.roll.sin_cos();
    let d = Vec3 {
        x: point.x - view.position.x,
        y: point.y - view.position.y,
        z: point.z - view.position.z,
    };
    let dot = |v: Vec3| d.x * v.x + d.y * v.y + d.z * v.z;
    let depth = dot(ahead);
    if depth < 0.3 {
        return None;
    }
    let (across, up) = (dot(level), dot(above));
    let (across, up) = (across * cos - up * sin, up * cos + across * sin);
    let half = (view.fov_degrees.to_radians() / 2.0).tan() * depth;
    let (x, y) = (0.5 + across / (half * aspect) / 2.0, 0.5 - up / half / 2.0);
    ((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)).then_some((x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> Spot {
        Spot {
            position: Vec3 { x: 0.0, y: -10.0, z: 2.0 },
            orientation: EulerAngles { yaw: 0.0, pitch: 0.0, roll: 0.0 },
            fov_degrees: 60.0,
        }
    }

    #[test]
    fn projects_what_is_ahead_and_hides_what_is_behind() {
        let (x, y) = project(view(), Vec3 { x: 0.0, y: 0.0, z: 2.0 }, 1.5).expect("ahead");
        assert!((x - 0.5).abs() < 1e-5 && (y - 0.5).abs() < 1e-5);
        let (x, y) = project(view(), Vec3 { x: 2.0, y: 0.0, z: 3.0 }, 1.5).expect("up and right");
        assert!(x > 0.5 && y < 0.5);
        assert!(project(view(), Vec3 { x: 0.0, y: -20.0, z: 2.0 }, 1.5).is_none());
    }

    #[test]
    fn orbit_circles_the_character() {
        let centre = Vec3 { x: 0.0, y: 0.0, z: 0.0 };
        let orbit = build(0, view(), centre);
        assert_eq!(orbit.len(), 9);
        assert!(orbit.iter().all(|spot| (spot.position.x.hypot(spot.position.y) - 10.0).abs() < 1e-3));
        assert!((orbit[0].position.y - orbit[8].position.y).abs() < 1e-3);
        assert!(build(1, view(), centre)[1].position.y > -10.0);
    }
}
