//! Plays the saved camera path, and writes it out for other programs.

use crate::persist::{self, Marker, Saved, Spot};
use scarlett_camera::path::{Blend, Leg, Path};
use scarlett_core::Vec3;
use std::path::PathBuf;

const EXPORT_FRAMES_PER_SECOND: f32 = 30.0;
/// Length of the fade at each end.
const FADE_SECONDS: f32 = 1.0;
/// Each side of a "Fade to Black" cut.
const DIP_SECONDS: f32 = 0.6;
/// How long the title stays.
const TITLE_SECONDS: f32 = 3.5;
/// Height above the character's position to aim at.
const AIM_HEIGHT: f32 = 0.6;

pub fn point_count(saved: &Saved) -> usize {
    saved.path.iter().take_while(|point| point.is_some()).count()
}

fn build(saved: &Saved) -> Option<Path> {
    let points: Vec<Spot> = saved.path.iter().map_while(|point| *point).collect();
    let legs: Vec<Leg> = saved.markers.iter().map(|marker| marker.leg).collect();
    Path::new(&points, &legs, saved.path_duration, saved.path_smooth)
}

/// How long the path itself takes, without the start delay.
pub fn seconds(saved: &Saved) -> f32 {
    build(saved).map_or(0.0, |path| path.seconds())
}

/// When each point is reached, for drawing the timeline.
pub fn point_times(saved: &Saved) -> Vec<f32> {
    build(saved).map_or_else(Vec::new, |path| (0..point_count(saved)).map(|index| path.time_of(index)).collect())
}

/// For drawing the path: `steps + 1` positions spread over its time, and when
/// each point is reached. Built together, so the path is worked out once.
pub fn overview(saved: &Saved, steps: u32) -> (Vec<Vec3>, Vec<f32>) {
    let Some(path) = build(saved) else {
        return (Vec::new(), Vec::new());
    };
    let total = path.seconds();
    let route = (0..=steps).map(|step| path.sample(total * step as f32 / steps as f32).view.position).collect();
    let times = (0..point_count(saved)).map(|index| path.time_of(index)).collect();
    (route, times)
}

/// One moment of the path.
pub struct Moment {
    pub view: Spot,
    /// Game speed here.
    pub speed: f32,
    /// How much the camera should turn to the character, from 0 to 1.
    pub look_at: f32,
    /// How black the picture is, from 0 to 1.
    pub fade: f32,
    /// The marker's colour wash and edge blur.
    pub wash: usize,
    pub blur: i32,
    /// How visible the title is.
    pub title: f32,
    pub finished: bool,
}

/// The path `elapsed` seconds after Play. The camera waits on the first point
/// for the start delay.
pub fn view_at(saved: &Saved, elapsed: f32) -> Option<Moment> {
    let path = build(saved)?;
    let total = path.seconds();
    let into = (elapsed - saved.path_delay).clamp(0.0, total);
    let sample = path.sample(into);
    let marker = saved.markers[sample.leg];
    let next = saved.markers[sample.leg + 1];
    let weight = |marker: Marker| f32::from(u8::from(marker.look_at));
    // Eases from one marker's choice to the next, except across a cut.
    let eased = sample.along * sample.along * (3.0 - 2.0 * sample.along);
    let towards = if marker.leg.blend.jumps() { 0.0 } else { eased };
    // Darkest at each "Fade to Black" jump.
    let dip = (0..point_count(saved).saturating_sub(1))
        .filter(|&leg| saved.markers[leg].leg.blend == Blend::Fade)
        .map(|leg| 1.0 - (into - path.time_of(leg + 1)).abs() / DIP_SECONDS)
        .fold(0.0, f32::max);
    let shown = elapsed - saved.path_delay;
    let ends = if saved.fade && shown < 0.0 {
        // Out to black just before setting off, rather than for the whole delay.
        (1.0 + shown / DIP_SECONDS).clamp(0.0, 1.0)
    } else if saved.fade {
        let fade_time = FADE_SECONDS.min(total / 2.0);
        (1.0 - into.min(total - into) / fade_time).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut view = sample.view;
    shake(&mut view.orientation, into, persist::SHAKES[marker.shake.min(persist::SHAKES.len() - 1)].1);
    let title = if (0.0..TITLE_SECONDS).contains(&shown) {
        (shown / 0.5).min((TITLE_SECONDS - shown) / 0.8).min(1.0)
    } else {
        0.0
    };
    Some(Moment {
        view,
        wash: marker.wash,
        blur: marker.blur,
        title,
        speed: persist::SPEEDS[marker.speed.min(persist::SPEEDS.len() - 1)],
        look_at: weight(marker) + (weight(next) - weight(marker)) * towards,
        fade: ends.max(dip),
        finished: elapsed - saved.path_delay >= total,
    })
}

/// Small, uneven, repeatable movements of up to about `degrees`.
fn shake(orientation: &mut scarlett_core::EulerAngles, seconds: f32, degrees: f32) {
    if degrees <= 0.0 {
        return;
    }
    let wave = |a: f32, b: f32| 0.65 * (seconds * a).sin() + 0.35 * (seconds * b + 1.7).sin();
    let size = degrees.to_radians();
    orientation.yaw += size * wave(5.3, 11.9);
    orientation.pitch += size * wave(6.7, 13.1);
    orientation.roll += size * 0.5 * wave(3.9, 9.7);
}

/// Turns `view` towards `target` by `amount`, from 0 to 1.
pub fn aim(view: &mut Spot, target: Vec3, amount: f32) {
    let (dx, dy) = (target.x - view.position.x, target.y - view.position.y);
    let dz = target.z + AIM_HEIGHT - view.position.z;
    if amount <= 0.0 || dx.hypot(dy) < 0.01 {
        return;
    }
    let yaw = (-dx).atan2(dy);
    let pitch = dz.atan2(dx.hypot(dy));
    let turn = (yaw - view.orientation.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
        - std::f32::consts::PI;
    view.orientation.yaw += turn * amount;
    view.orientation.pitch += (pitch - view.orientation.pitch) * amount;
}

/// Puts a point before position `at`, moving later ones along. False when full.
pub fn insert(saved: &mut Saved, at: usize, view: Spot) -> bool {
    let count = point_count(saved);
    if count >= persist::PATH_POINTS {
        return false;
    }
    let at = at.min(count);
    saved.path[at..].rotate_right(1);
    saved.markers[at..].rotate_right(1);
    saved.path[at] = Some(view);
    saved.markers[at] = Marker::default();
    true
}

pub fn remove(saved: &mut Saved, at: usize) {
    if at >= point_count(saved) {
        return;
    }
    saved.path[at..].rotate_left(1);
    saved.markers[at..].rotate_left(1);
    saved.path[persist::PATH_POINTS - 1] = None;
    saved.markers[persist::PATH_POINTS - 1] = Marker::default();
}

/// One line per frame. Positions are game coordinates (Z up), angles are degrees.
fn csv(saved: &Saved) -> Option<String> {
    let mut text = String::from("frame,seconds,x,y,z,pitch,roll,yaw,fov\n");
    let frames = (seconds(saved) * EXPORT_FRAMES_PER_SECOND).round() as u32;
    for frame in 0..=frames {
        let seconds = frame as f32 / EXPORT_FRAMES_PER_SECOND;
        let view = view_at(saved, saved.path_delay + seconds)?.view;
        let (p, o) = (view.position, view.orientation);
        text += &format!(
            "{frame},{seconds:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.3}\n",
            p.x,
            p.y,
            p.z,
            o.pitch.to_degrees(),
            o.roll.to_degrees(),
            o.yaw.to_degrees(),
            view.fov_degrees
        );
    }
    Some(text)
}

/// Writes `camera_path.csv` next to the settings file and returns where it went.
pub fn export(saved: &Saved) -> Result<PathBuf, String> {
    let text = csv(saved).ok_or("Add at least two points first")?;
    let folder = persist::folder().ok_or("APPDATA is not set")?;
    let file = folder.join("camera_path.csv");
    std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(&file, text))
        .map_err(|error| format!("Could not export: {error}"))?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scarlett_core::{EulerAngles, Vec3};

    fn saved() -> Saved {
        let point = |x| {
            Some(Spot {
                position: Vec3 { x, y: 0.0, z: 0.0 },
                orientation: EulerAngles { yaw: 0.0, pitch: 0.0, roll: 0.0 },
                fov_degrees: 50.0,
            })
        };
        let mut path = [None; persist::PATH_POINTS];
        path[0] = point(0.0);
        path[1] = point(100.0);
        Saved {
            look_sensitivity: 1.0,
            move_speed: 14.0,
            boost_multiplier: 3.0,
            spots: [None; persist::SPOTS],
            path,
            markers: [Marker::default(); persist::PATH_POINTS],
            fade: false,
            title: [0; persist::TITLE_LENGTH],
            path_duration: 10.0,
            path_delay: 3.0,
            path_smooth: false,
            video: 0,
        }
    }

    #[test]
    fn waits_then_plays_then_finishes() {
        let saved = saved();
        let at = |elapsed| view_at(&saved, elapsed).expect("two points");
        assert_eq!((at(2.0).view.position.x, at(2.0).finished), (0.0, false));
        assert!((at(8.0).view.position.x - 50.0).abs() < 1e-3);
        assert!(at(13.0).finished);
    }

    #[test]
    fn fade_to_black_dips_at_the_jump() {
        let mut value = saved();
        value.path[2] = value.path[0];
        value.markers[0].leg = Leg { seconds: 4.0, blend: Blend::Fade };
        let fade = |into: f32| view_at(&value, 3.0 + into).expect("three points").fade;
        assert_eq!((fade(1.0), fade(4.0)), (0.0, 1.0));
        assert!(fade(4.3) > 0.4 && fade(4.3) < 0.6);
    }

    #[test]
    fn markers_stay_with_their_points() {
        let mut saved = saved();
        saved.markers[1].speed = 2;
        let first = saved.path[0].expect("two points");
        assert!(insert(&mut saved, 1, first));
        assert_eq!((point_count(&saved), saved.markers[1].speed, saved.markers[2].speed), (3, 0, 2));
        remove(&mut saved, 0);
        assert_eq!((point_count(&saved), saved.markers[1].speed), (2, 2));
    }

    #[test]
    fn aims_at_a_target_and_fades_at_both_ends() {
        let mut value = saved();
        let mut view = value.path[0].expect("two points");
        aim(&mut view, Vec3 { x: 10.0, y: 0.0, z: -AIM_HEIGHT }, 1.0);
        assert!((view.orientation.yaw + std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        value.fade = true;
        let fade = |elapsed| view_at(&value, elapsed).expect("two points").fade;
        assert_eq!((fade(3.0), fade(8.0), fade(13.0)), (1.0, 0.0, 1.0));
        assert_eq!(fade(1.0), 0.0);
    }

    #[test]
    fn export_has_a_row_for_every_frame() {
        let text = csv(&saved()).expect("two points");
        assert_eq!(text.lines().count(), 1 + 301);
        assert!(text.lines().last().is_some_and(|line| line.starts_with("300,10.0000,100.0000,")));
    }
}
