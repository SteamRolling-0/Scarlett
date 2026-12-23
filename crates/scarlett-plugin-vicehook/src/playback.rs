//! Plays the saved camera path, and writes it out for other programs.

use crate::persist::{self, Saved, Spot};
use scarlett_camera::path::{ease_in_out, Path};
use std::path::PathBuf;

const EXPORT_FRAMES_PER_SECOND: f32 = 30.0;

pub fn point_count(saved: &Saved) -> usize {
    saved.path.iter().take_while(|point| point.is_some()).count()
}

fn build(saved: &Saved) -> Option<Path> {
    let points: Vec<Spot> = saved.path.iter().map_while(|point| *point).collect();
    Path::new(&points)
}

/// The view `elapsed` seconds after Play, and whether the path has finished.
/// The camera waits on the first point for the start delay.
pub fn view_at(saved: &Saved, elapsed: f32) -> Option<(Spot, bool)> {
    let path = build(saved)?;
    let progress = ((elapsed - saved.path_delay) / saved.path_duration).clamp(0.0, 1.0);
    let eased = if saved.path_smooth { ease_in_out(progress) } else { progress };
    Some((path.sample(eased), progress >= 1.0))
}

/// One line per frame. Positions are game coordinates (Z up), angles are degrees.
fn csv(saved: &Saved) -> Option<String> {
    let mut text = String::from("frame,seconds,x,y,z,pitch,roll,yaw,fov\n");
    let frames = (saved.path_duration * EXPORT_FRAMES_PER_SECOND).round() as u32;
    for frame in 0..=frames {
        let seconds = frame as f32 / EXPORT_FRAMES_PER_SECOND;
        let (view, _) = view_at(saved, saved.path_delay + seconds)?;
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
            path_duration: 10.0,
            path_delay: 3.0,
            path_smooth: false,
            path_record: false,
        }
    }

    #[test]
    fn waits_then_plays_then_finishes() {
        let saved = saved();
        let at = |elapsed| view_at(&saved, elapsed).expect("two points");
        assert_eq!((at(2.0).0.position.x, at(2.0).1), (0.0, false));
        assert!((at(8.0).0.position.x - 50.0).abs() < 1e-3);
        assert!(at(13.0).1);
    }

    #[test]
    fn export_has_a_row_for_every_frame() {
        let text = csv(&saved()).expect("two points");
        assert_eq!(text.lines().count(), 1 + 301);
        assert!(text.lines().last().is_some_and(|line| line.starts_with("300,10.0000,100.0000,")));
    }
}
