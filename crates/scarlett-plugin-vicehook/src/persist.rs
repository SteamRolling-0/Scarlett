//! Settings, camera spots and the camera path, kept in `%APPDATA%\Scarlett\settings.txt` so they
//! survive a game restart. One `name=value` per line.

pub use scarlett_camera::path::Key as Spot;
use scarlett_camera::path::{Blend, Leg};
use scarlett_core::{EulerAngles, Vec3};
use std::path::PathBuf;

pub const SPOTS: usize = 5;

pub const PATH_POINTS: usize = 20;
/// Seconds a path takes, and the wait before it starts.
pub const DURATION_LIMITS: (f32, f32) = (2.0, 300.0);
pub const DELAY_LIMITS: (f32, f32) = (0.0, 10.0);

/// Game speeds a marker can have.
pub const SPEEDS: [f32; 6] = [1.0, 0.75, 0.5, 0.25, 0.1, 0.05];
/// Longest time a single marker can be given to reach the next.
pub const LONGEST_LEG: f32 = 120.0;

/// What a path point does, on top of where it is.
#[derive(Clone, Copy, Default)]
pub struct Marker {
    /// Time and blend towards the next point.
    pub leg: Leg,
    /// Position in `SPEEDS`.
    pub speed: usize,
    /// Keep the camera aimed at the player's character.
    pub look_at: bool,
}

#[derive(Clone, Copy)]
pub struct Saved {
    pub look_sensitivity: f32,
    pub move_speed: f32,
    pub boost_multiplier: f32,
    pub spots: [Option<Spot>; SPOTS],
    /// Filled from the front; the first empty slot ends the path.
    pub path: [Option<Spot>; PATH_POINTS],
    /// Settings for the point in the same place in `path`.
    pub markers: [Marker; PATH_POINTS],
    /// Fade in from black at the start and out at the end.
    pub fade: bool,
    pub path_duration: f32,
    pub path_delay: f32,
    pub path_smooth: bool,
    /// The video saved while the path plays: 0 for none, otherwise one more than
    /// its place in `recorder::FORMATS`.
    pub video: usize,
}

fn line(name: &str, number: usize, spot: &Spot) -> String {
    let (p, o) = (spot.position, spot.orientation);
    format!("{name}{number}={} {} {} {} {} {} {}\n", p.x, p.y, p.z, o.yaw, o.pitch, o.roll, spot.fov_degrees)
}

pub fn encode(saved: &Saved) -> String {
    let mut text = format!(
        "look_sensitivity={}\nmove_speed={}\nboost_multiplier={}\n",
        saved.look_sensitivity, saved.move_speed, saved.boost_multiplier
    );
    text += &format!(
        "path_duration={}\npath_delay={}\npath_smooth={}\nvideo={}\n",
        saved.path_duration,
        saved.path_delay,
        i32::from(saved.path_smooth),
        saved.video
    );
    for (name, list) in [("spot", &saved.spots[..]), ("point", &saved.path[..])] {
        for (index, spot) in list.iter().enumerate() {
            if let Some(spot) = spot {
                text += &line(name, index + 1, spot);
            }
        }
    }
    for (index, marker) in saved.markers.iter().enumerate() {
        if saved.path[index].is_some() {
            let blend = match marker.leg.blend {
                Blend::Smooth => 0,
                Blend::Linear => 1,
                Blend::Cut => 2,
            };
            text += &format!(
                "marker{}={} {blend} {} {}\n",
                index + 1,
                marker.leg.seconds,
                marker.speed,
                i32::from(marker.look_at)
            );
        }
    }
    text += &format!("fade={}\n", i32::from(saved.fade));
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
            ("path_duration", [number]) => saved.path_duration = number.clamp(DURATION_LIMITS.0, DURATION_LIMITS.1),
            ("path_delay", [number]) => saved.path_delay = number.clamp(DELAY_LIMITS.0, DELAY_LIMITS.1),
            ("path_smooth", [number]) => saved.path_smooth = *number != 0.0,
            ("fade", [number]) => saved.fade = *number != 0.0,
            (name, &[seconds, blend, speed, look_at]) => {
                let marker = name
                    .strip_prefix("marker")
                    .and_then(|number| number.parse::<usize>().ok())
                    .and_then(|number| number.checked_sub(1))
                    .and_then(|index| saved.markers.get_mut(index));
                if let Some(marker) = marker {
                    let blend = match blend as i32 {
                        1 => Blend::Linear,
                        2 => Blend::Cut,
                        _ => Blend::Smooth,
                    };
                    *marker = Marker {
                        leg: Leg { seconds: seconds.clamp(0.0, LONGEST_LEG), blend },
                        speed: (speed.max(0.0) as usize).min(SPEEDS.len() - 1),
                        look_at: look_at != 0.0,
                    };
                }
            }
            ("video", [number]) => saved.video = (number.max(0.0) as usize).min(crate::recorder::FORMATS.len()),
            (name, &[x, y, z, yaw, pitch, roll, fov_degrees]) => {
                let (list, number) = match (name.strip_prefix("spot"), name.strip_prefix("point")) {
                    (Some(number), _) => (&mut saved.spots[..], number),
                    (_, Some(number)) => (&mut saved.path[..], number),
                    _ => continue,
                };
                let slot = number
                    .parse::<usize>()
                    .ok()
                    .and_then(|number| number.checked_sub(1))
                    .and_then(|index| list.get_mut(index));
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

/// Where Scarlett keeps its files.
pub fn folder() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("Scarlett"))
}

fn path() -> Option<PathBuf> {
    Some(folder()?.join("settings.txt"))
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
    const DEFAULTS: Saved = Saved {
        look_sensitivity: 1.0,
        move_speed: 14.0,
        boost_multiplier: 3.0,
        spots: [None; SPOTS],
        path: [None; PATH_POINTS],
        markers: [Marker { leg: Leg { seconds: 0.0, blend: Blend::Smooth }, speed: 0, look_at: false }; PATH_POINTS],
        fade: false,
        path_duration: 10.0,
        path_delay: 3.0,
        path_smooth: true,
        video: 0,
    };

    #[test]
    fn settings_and_spots_round_trip() {
        let mut saved = DEFAULTS;
        saved.move_speed = 42.0;
        saved.spots[4] = Some(Spot {
            position: Vec3 { x: -1234.5, y: 67.25, z: 8.0 },
            orientation: EulerAngles { yaw: 1.5, pitch: -0.5, roll: 0.25 },
            fov_degrees: 70.0,
        });
        saved.path[0] = saved.spots[4];
        saved.path_duration = 25.0;
        saved.path_smooth = false;
        saved.fade = true;
        saved.markers[0] = Marker { leg: Leg { seconds: 4.5, blend: Blend::Cut }, speed: 3, look_at: true };
        let read = decode(&encode(&saved), DEFAULTS, LIMITS);
        assert_eq!(read.move_speed, 42.0);
        assert!(read.path[0] == saved.path[0] && read.path[1].is_none());
        assert_eq!((read.path_duration, read.path_smooth), (25.0, false));
        assert!(read.spots[0].is_none());
        let marker = read.markers[0];
        assert_eq!((marker.leg.seconds, marker.leg.blend, marker.speed, marker.look_at), (4.5, Blend::Cut, 3, true));
        assert!(read.fade);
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
