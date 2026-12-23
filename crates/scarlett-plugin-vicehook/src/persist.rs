//! Settings and camera spots, kept in `%APPDATA%\Scarlett\settings.txt` so they
//! survive a game restart. One `name=value` per line.

use scarlett_core::{EulerAngles, Vec3};
use std::path::PathBuf;

pub const SPOTS: usize = 5;

/// A saved camera view. Angles are in radians.
#[derive(Clone, Copy)]
pub struct Spot {
    pub position: Vec3,
    pub orientation: EulerAngles,
    pub fov_degrees: f32,
}

#[derive(Clone, Copy)]
pub struct Saved {
    pub look_sensitivity: f32,
    pub move_speed: f32,
    pub boost_multiplier: f32,
    pub spots: [Option<Spot>; SPOTS],
}

pub fn encode(saved: &Saved) -> String {
    let mut text = format!(
        "look_sensitivity={}\nmove_speed={}\nboost_multiplier={}\n",
        saved.look_sensitivity, saved.move_speed, saved.boost_multiplier
    );
    for (index, spot) in saved.spots.iter().enumerate() {
        let Some(spot) = spot else {
            continue;
        };
        let (p, o) = (spot.position, spot.orientation);
        text += &format!(
            "spot{}={} {} {} {} {} {} {}\n",
            index + 1, p.x, p.y, p.z, o.yaw, o.pitch, o.roll, spot.fov_degrees
        );
    }
    text
}

/// Reads what it can. Missing or damaged lines keep their value from `defaults`,
/// and numbers outside `limits` (sensitivity, speed, boost) are pulled inside.
pub fn decode(text: &str, defaults: Saved, limits: [(f32, f32); 3]) -> Saved {
    let mut saved = defaults;
    for line in text.lines() {
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let numbers: Vec<f32> = value
            .split_whitespace()
            .map_while(|part| part.parse::<f32>().ok().filter(|number| number.is_finite()))
            .collect();
        match (name.trim(), numbers.as_slice()) {
            ("look_sensitivity", [number]) => saved.look_sensitivity = number.clamp(limits[0].0, limits[0].1),
            ("move_speed", [number]) => saved.move_speed = number.clamp(limits[1].0, limits[1].1),
            ("boost_multiplier", [number]) => saved.boost_multiplier = number.clamp(limits[2].0, limits[2].1),
            (name, &[x, y, z, yaw, pitch, roll, fov_degrees]) => {
                let slot = name
                    .strip_prefix("spot")
                    .and_then(|number| number.parse::<usize>().ok())
                    .and_then(|number| number.checked_sub(1))
                    .and_then(|index| saved.spots.get_mut(index));
                if let Some(slot) = slot {
                    *slot = Some(Spot {
                        position: Vec3 { x, y, z },
                        orientation: EulerAngles { yaw, pitch, roll },
                        fov_degrees,
                    });
                }
            }
            _ => {}
        }
    }
    saved
}

fn path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("Scarlett").join("settings.txt"))
}

pub fn load(defaults: Saved, limits: [(f32, f32); 3]) -> Saved {
    path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map_or(defaults, |text| decode(&text, defaults, limits))
}

pub fn store(saved: &Saved) -> std::io::Result<()> {
    let path = path().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "APPDATA is not set"))?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // Written beside the file first, so a crash cannot leave half a file.
    let partial = path.with_extension("tmp");
    std::fs::write(&partial, encode(saved))?;
    std::fs::rename(partial, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: [(f32, f32); 3] = [(0.05, 20.0), (0.1, 1000.0), (0.1, 50.0)];
    const DEFAULTS: Saved = Saved { look_sensitivity: 1.0, move_speed: 14.0, boost_multiplier: 3.0, spots: [None; SPOTS] };

    #[test]
    fn settings_and_spots_round_trip() {
        let mut saved = DEFAULTS;
        saved.move_speed = 42.0;
        saved.spots[4] = Some(Spot {
            position: Vec3 { x: -1234.5, y: 67.25, z: 8.0 },
            orientation: EulerAngles { yaw: 1.5, pitch: -0.5, roll: 0.25 },
            fov_degrees: 70.0,
        });
        let read = decode(&encode(&saved), DEFAULTS, LIMITS);
        assert_eq!(read.move_speed, 42.0);
        assert!(read.spots[0].is_none());
        let spot = read.spots[4].expect("spot 5 was saved");
        assert_eq!((spot.position.x, spot.orientation.pitch, spot.fov_degrees), (-1234.5, -0.5, 70.0));
    }

    #[test]
    fn damaged_files_keep_the_defaults() {
        let text = "move_speed=fast\nlook_sensitivity=999\nspot9=1 2 3 4 5 6 7\nspot0=1 2 3 4 5 6 7\nspot1=1 2\nnonsense";
        let read = decode(text, DEFAULTS, LIMITS);
        assert_eq!(read.move_speed, 14.0);
        assert_eq!(read.look_sensitivity, 20.0);
        assert!(read.spots.iter().all(Option::is_none));
    }
}
