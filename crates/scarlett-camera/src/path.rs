//! Smooth camera paths through a list of saved views.
//!
//! Every value follows a cubic Hermite curve over time, so speed and direction
//! change gradually when passing a point. Time is shared out by how much each
//! leg moves and turns, which keeps the pace roughly even.

use scarlett_core::{EulerAngles, Vec3};
use std::f32::consts::{PI, TAU};

/// One point on a path. Angles are in radians.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    pub position: Vec3,
    pub orientation: EulerAngles,
    pub fov_degrees: f32,
}

const CHANNELS: usize = 7;
/// How many metres of travel one radian of turning, or one degree of zoom, is worth.
const METRES_PER_RADIAN: f32 = 10.0;
const METRES_PER_FOV_DEGREE: f32 = 0.2;
/// So that two identical points still hold for a moment.
const MINIMUM_LEG: f32 = 1.0;

pub struct Path {
    /// x, y, z, yaw, pitch, roll, field of view. Yaw is unwound.
    values: Vec<[f32; CHANNELS]>,
    /// When each point is passed, from 0 to 1.
    times: Vec<f32>,
}

impl Path {
    /// Needs at least two points.
    pub fn new(keys: &[Key]) -> Option<Self> {
        if keys.len() < 2 {
            return None;
        }
        let mut values: Vec<[f32; CHANNELS]> = Vec::with_capacity(keys.len());
        let mut times = Vec::with_capacity(keys.len());
        let mut total = 0.0;
        for key in keys {
            let (p, o) = (key.position, key.orientation);
            let mut value = [p.x, p.y, p.z, o.yaw, o.pitch, o.roll, key.fov_degrees];
            if let Some(last) = values.last() {
                // Turn the short way round from the previous point.
                value[3] = last[3] + (value[3] - last[3] + PI).rem_euclid(TAU) - PI;
                let step = |i: usize| value[i] - last[i];
                let travel = (step(0).powi(2) + step(1).powi(2) + step(2).powi(2)).sqrt();
                let turn = (step(3).powi(2) + step(4).powi(2) + step(5).powi(2)).sqrt();
                total += (travel + turn * METRES_PER_RADIAN + step(6).abs() * METRES_PER_FOV_DEGREE)
                    .max(MINIMUM_LEG);
            }
            values.push(value);
            times.push(total);
        }
        for time in &mut times {
            *time /= total;
        }
        Some(Self { values, times })
    }

    /// The rate of change at a point, taken from its neighbours.
    fn tangent(&self, index: usize, channel: usize) -> f32 {
        let before = index.saturating_sub(1);
        let after = (index + 1).min(self.values.len() - 1);
        (self.values[after][channel] - self.values[before][channel]) / (self.times[after] - self.times[before])
    }

    /// The view at `progress`, from 0 (first point) to 1 (last point).
    pub fn sample(&self, progress: f32) -> Key {
        let progress = progress.clamp(0.0, 1.0);
        let leg = self
            .times
            .partition_point(|&time| time <= progress)
            .clamp(1, self.times.len() - 1)
            - 1;
        let span = self.times[leg + 1] - self.times[leg];
        let t = (progress - self.times[leg]) / span;
        let (t2, t3) = (t * t, t * t * t);
        let v: [f32; CHANNELS] = std::array::from_fn(|c| {
            (2.0 * t3 - 3.0 * t2 + 1.0) * self.values[leg][c]
                + (t3 - 2.0 * t2 + t) * span * self.tangent(leg, c)
                + (-2.0 * t3 + 3.0 * t2) * self.values[leg + 1][c]
                + (t3 - t2) * span * self.tangent(leg + 1, c)
        });
        Key {
            position: Vec3 { x: v[0], y: v[1], z: v[2] },
            orientation: EulerAngles { yaw: v[3], pitch: v[4], roll: v[5] },
            fov_degrees: v[6],
        }
    }
}

/// Starts and finishes gently: 0 stays 0 and 1 stays 1.
pub fn ease_in_out(progress: f32) -> f32 {
    let p = progress.clamp(0.0, 1.0);
    p * p * (3.0 - 2.0 * p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(x: f32, yaw: f32) -> Key {
        Key {
            position: Vec3 { x, y: 0.0, z: 0.0 },
            orientation: EulerAngles { yaw, pitch: 0.0, roll: 0.0 },
            fov_degrees: 50.0,
        }
    }

    #[test]
    fn passes_through_every_point_in_order() {
        let path = Path::new(&[key(0.0, 0.0), key(10.0, 0.0), key(40.0, 0.0)]).expect("three points");
        assert!((path.sample(0.0).position.x).abs() < 1e-4);
        assert!((path.sample(0.25).position.x - 10.0).abs() < 1e-4);
        assert!((path.sample(1.0).position.x - 40.0).abs() < 1e-4);
        let mut last = -1.0;
        for step in 0..=100 {
            let x = path.sample(step as f32 / 100.0).position.x;
            assert!(x >= last);
            last = x;
        }
    }

    #[test]
    fn turns_the_short_way_round() {
        let path = Path::new(&[key(0.0, 3.0), key(0.0, -3.0)]).expect("two points");
        let halfway = path.sample(0.5).orientation.yaw;
        assert!((halfway - PI).abs() < 1e-4);
    }

    #[test]
    fn needs_two_points_and_copes_with_identical_ones() {
        assert!(Path::new(&[key(1.0, 0.0)]).is_none());
        let path = Path::new(&[key(1.0, 0.0), key(1.0, 0.0)]).expect("two points");
        assert!((path.sample(0.5).position.x - 1.0).abs() < 1e-5);
        assert_eq!(ease_in_out(0.5), 0.5);
        assert_eq!(ease_in_out(2.0), 1.0);
    }
}
