//! Smooth camera paths through a list of saved views.
//!
//! Every value follows a cubic Hermite curve over time, so speed and direction
//! change gradually when passing a point. Each leg can be given its own length
//! in seconds and its own blend; legs without a length share the rest of the
//! time by how much they move and turn, which keeps the pace roughly even.

use scarlett_core::{EulerAngles, Vec3};
use std::f32::consts::{PI, TAU};

/// One point on a path. Angles are in radians.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    pub position: Vec3,
    pub orientation: EulerAngles,
    pub fov_degrees: f32,
}

/// How the camera gets from one point to the next.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Blend {
    /// Curving through the points.
    #[default]
    Smooth,
    /// Straight, at a steady pace.
    Linear,
    /// Holding the point, then jumping to the next.
    Cut,
    /// A cut that the player of the path hides behind a dip to black.
    Fade,
}

impl Blend {
    /// Whether the camera jumps rather than travels.
    pub fn jumps(self) -> bool {
        matches!(self, Blend::Cut | Blend::Fade)
    }
}

/// The stretch from one point to the next.
#[derive(Debug, Clone, Copy, Default)]
pub struct Leg {
    /// How long it takes, or 0 for a share of the automatic time.
    pub seconds: f32,
    pub blend: Blend,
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
    /// When each point is reached, in seconds.
    times: Vec<f32>,
    blends: Vec<Blend>,
    ease_ends: bool,
}

/// Where a path is at some moment.
#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub view: Key,
    /// The point the current leg started from.
    pub leg: usize,
    /// How far through that leg, from 0 to 1.
    pub along: f32,
}

impl Path {
    /// Needs at least two points. `legs[i]` leads from point `i`; missing legs
    /// are smooth and automatic. `seconds` is how long the whole path would take
    /// if every leg were automatic. `ease_ends` makes smooth legs start and
    /// stop gently at the ends of the path and either side of a cut.
    pub fn new(keys: &[Key], legs: &[Leg], seconds: f32, ease_ends: bool) -> Option<Self> {
        if keys.len() < 2 {
            return None;
        }
        let mut values: Vec<[f32; CHANNELS]> = Vec::with_capacity(keys.len());
        let mut weights = Vec::with_capacity(keys.len() - 1);
        for key in keys {
            let (p, o) = (key.position, key.orientation);
            let mut value = [p.x, p.y, p.z, o.yaw, o.pitch, o.roll, key.fov_degrees];
            if let Some(last) = values.last() {
                // Turn the short way round from the previous point.
                value[3] = last[3] + (value[3] - last[3] + PI).rem_euclid(TAU) - PI;
                let step = |i: usize| value[i] - last[i];
                let travel = (step(0).powi(2) + step(1).powi(2) + step(2).powi(2)).sqrt();
                let turn = (step(3).powi(2) + step(4).powi(2) + step(5).powi(2)).sqrt();
                weights.push(
                    (travel + turn * METRES_PER_RADIAN + step(6).abs() * METRES_PER_FOV_DEGREE).max(MINIMUM_LEG),
                );
            }
            values.push(value);
        }
        let total: f32 = weights.iter().sum();
        let leg = |index: usize| legs.get(index).copied().unwrap_or_default();
        let mut times = vec![0.0];
        for (index, weight) in weights.iter().enumerate() {
            let own = leg(index).seconds;
            let length = if own > 0.0 { own } else { seconds * weight / total };
            times.push(times[index] + length.max(0.01));
        }
        let blends = (0..weights.len()).map(|index| leg(index).blend).collect();
        Some(Self { values, times, blends, ease_ends })
    }

    /// How long the whole path takes.
    pub fn seconds(&self) -> f32 {
        self.times[self.times.len() - 1]
    }

    /// When point `index` is reached.
    pub fn time_of(&self, index: usize) -> f32 {
        self.times[index.min(self.times.len() - 1)]
    }

    /// The rate of change at a point, taken from the neighbours it is joined to.
    fn tangent(&self, index: usize, channel: usize) -> f32 {
        let joined = |leg: usize| self.blends.get(leg).is_some_and(|&blend| !blend.jumps());
        let back = index > 0 && joined(index - 1);
        let on = joined(index);
        if self.ease_ends && !(back && on) {
            return 0.0;
        }
        let before = if back { index - 1 } else { index };
        let after = if on { index + 1 } else { index };
        if before == after {
            return 0.0;
        }
        (self.values[after][channel] - self.values[before][channel]) / (self.times[after] - self.times[before])
    }

    /// The view `seconds` after the start.
    pub fn sample(&self, seconds: f32) -> Sample {
        let seconds = seconds.clamp(0.0, self.seconds());
        let leg = self
            .times
            .partition_point(|&time| time <= seconds)
            .clamp(1, self.times.len() - 1)
            - 1;
        let span = self.times[leg + 1] - self.times[leg];
        let t = (seconds - self.times[leg]) / span;
        let (t2, t3) = (t * t, t * t * t);
        let v: [f32; CHANNELS] = std::array::from_fn(|c| {
            let (from, to) = (self.values[leg][c], self.values[leg + 1][c]);
            match self.blends[leg] {
                Blend::Cut | Blend::Fade => {
                    if t < 1.0 {
                        from
                    } else {
                        to
                    }
                }
                Blend::Linear => from + (to - from) * t,
                Blend::Smooth => {
                    (2.0 * t3 - 3.0 * t2 + 1.0) * from
                        + (t3 - 2.0 * t2 + t) * span * self.tangent(leg, c)
                        + (-2.0 * t3 + 3.0 * t2) * to
                        + (t3 - t2) * span * self.tangent(leg + 1, c)
                }
            }
        });
        let view = Key {
            position: Vec3 { x: v[0], y: v[1], z: v[2] },
            orientation: EulerAngles { yaw: v[3], pitch: v[4], roll: v[5] },
            fov_degrees: v[6],
        };
        Sample { view, leg, along: t }
    }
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

    fn x(path: &Path, seconds: f32) -> f32 {
        path.sample(seconds).view.position.x
    }

    #[test]
    fn passes_through_every_point_in_order() {
        let keys = [key(0.0, 0.0), key(10.0, 0.0), key(40.0, 0.0)];
        let path = Path::new(&keys, &[], 8.0, true).expect("three points");
        assert_eq!(path.seconds(), 8.0);
        assert!(x(&path, 0.0).abs() < 1e-4);
        assert!((x(&path, 2.0) - 10.0).abs() < 1e-4);
        assert!((x(&path, 8.0) - 40.0).abs() < 1e-4);
        let mut last = -1.0;
        for step in 0..=80 {
            let now = x(&path, step as f32 / 10.0);
            assert!(now >= last);
            last = now;
        }
    }

    #[test]
    fn legs_take_their_own_time_and_blend() {
        let keys = [key(0.0, 0.0), key(10.0, 0.0), key(30.0, 0.0), key(40.0, 0.0)];
        let leg = |seconds, blend| Leg { seconds, blend };
        let legs = [leg(2.0, Blend::Linear), leg(4.0, Blend::Cut), leg(1.0, Blend::Smooth)];
        let path = Path::new(&keys, &legs, 100.0, true).expect("four points");
        assert_eq!((path.seconds(), path.time_of(2)), (7.0, 6.0));
        assert!((x(&path, 1.0) - 5.0).abs() < 1e-4);
        assert!((x(&path, 5.9) - 10.0).abs() < 1e-4);
        assert!((x(&path, 6.0) - 30.0).abs() < 1e-4);
        assert!((x(&path, 6.5) - 35.0).abs() < 1e-4);
        assert_eq!(path.sample(3.0).leg, 1);
    }

    #[test]
    fn turns_the_short_way_round() {
        let path = Path::new(&[key(0.0, 3.0), key(0.0, -3.0)], &[], 2.0, true).expect("two points");
        assert!((path.sample(1.0).view.orientation.yaw - PI).abs() < 1e-4);
    }

    #[test]
    fn needs_two_points_and_copes_with_identical_ones() {
        assert!(Path::new(&[key(1.0, 0.0)], &[], 5.0, true).is_none());
        let path = Path::new(&[key(1.0, 0.0), key(1.0, 0.0)], &[], 5.0, false).expect("two points");
        assert!((x(&path, 2.5) - 1.0).abs() < 1e-5);
    }
}
