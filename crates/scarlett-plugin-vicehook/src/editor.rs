//! The Editor page: camera markers on a timeline, in the manner of GTA V's
//! Rockstar Editor. It films the live game; it cannot replay what happened.

use vicehook::sys;

use crate::persist::{self, Marker};
use scarlett_camera::path::Blend;
use crate::replay::{self, Control};

/// One setting on the page.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    Section,
    Add,
    Marker,
    Timeline,
    Play,
    Undo,
    Update,
    Delete,
    LegTime,
    Blend,
    Speed,
    LookAt,
    Shake,
    Filter,
    Blur,
    Shot,
    CreateShot,
    Duration,
    Delay,
    Ease,
    Fade,
    Title,
    Video,
    Slot,
    SaveProject,
    LoadProject,
    Clear,
    Export,
    Replay(replay::Control),
}

/// The page is split into short sections, switched with its first row.
pub const SECTIONS: [(&str, &[Item]); 5] = {
    use replay::Control;
    use Item::*;
    [
        ("Timeline", &[Section, Add, Marker, Timeline, Play, Undo]),
        ("Marker", &[Section, Marker, Update, Delete, LegTime, Blend, Speed, LookAt, Shake, Filter, Blur]),
        ("Shot & Style", &[Section, Shot, CreateShot, Duration, Delay, Ease, Fade, Title, Video]),
        ("Project", &[Section, Slot, SaveProject, LoadProject, Clear, Export]),
        (
            "Replay",
            &[
                Section,
                Replay(Control::Record),
                Replay(Control::Moment),
                Replay(Control::Play),
                Replay(Control::WithShot),
                Replay(Control::Exit),
                Replay(Control::Discard),
            ],
        ),
    ]
};

pub fn items(section: usize) -> &'static [Item] {
    SECTIONS[section.min(SECTIONS.len() - 1)].1
}

impl Item {
    /// What the row does, shown under the list.
    pub fn help(self) -> &'static str {
        match self {
            Item::Section => "← → switches between the editor's sections",
            Item::Replay(Control::Record) => "Records what is around you (key: Num *)",
            Item::Replay(Control::Moment) => "Winds the recorded moment back and forth",
            Item::Replay(Control::Play) => "Plays the recording while you fly",
            Item::Replay(Control::WithShot) => "P plays your shot and the recording together",
            Item::Replay(Control::Exit) => "Hands the world back to the game",
            Item::Replay(Control::Discard) => "Throws the recording away",
            Item::Add => "Saves this view as a marker (key: M)",
            Item::Marker => "Jumps between markers (keys: [ and ])",
            Item::Timeline => "Scrubs through your shot",
            Item::Play => "Plays the shot; press P again to stop",
            Item::Undo => "Takes back the last change to the markers",
            Item::Update => "Moves this marker to the current view",
            Item::Delete => "Removes this marker",
            Item::LegTime => "Seconds to the next marker (Bksp: Auto)",
            Item::Blend => "How the camera travels to the next marker",
            Item::Speed => "Slow motion until the next marker",
            Item::LookAt => "Keeps the camera aimed at your character",
            Item::Shake => "Handheld camera movement",
            Item::Filter => "A colour wash from this marker on",
            Item::Blur => "Blurs top and bottom from this marker on",
            Item::Shot => "Picks a ready-made camera move",
            Item::CreateShot => "Builds it from this view (empty timeline)",
            Item::Duration => "Length of the shot for markers on Auto",
            Item::Delay => "Wait before the camera sets off",
            Item::Ease => "Eases the start and end of movement",
            Item::Fade => "Fades from and to black",
            Item::Title => "Text shown as the shot begins",
            Item::Video => "Records an MP4 while the shot plays",
            Item::Slot => "Which of the saved projects to use",
            Item::SaveProject => "Keeps these markers in the chosen slot",
            Item::LoadProject => "Replaces the markers with the saved ones",
            Item::Clear => "Removes every marker",
            Item::Export => "Writes the camera movement to a CSV file",
        }
    }

    /// Short lists repeat slowly when held.
    pub fn is_list(self) -> bool {
        matches!(
            self,
            Item::Section
                | Item::Marker
                | Item::Blend
                | Item::Speed
                | Item::Shake
                | Item::Filter
                | Item::Shot
                | Item::Slot
                | Item::Video
        )
    }
}

/// One arrow press on Time to Next, in seconds.
pub const LEG_STEP: f32 = 0.5;
/// One arrow press on the timeline, in seconds.
pub const SCRUB_STEP: f32 = 0.2;

pub fn blend_name(blend: Blend) -> &'static str {
    match blend {
        Blend::Smooth => "Smooth",
        Blend::Linear => "Linear",
        Blend::Cut => "Cut",
        Blend::Fade => "Fade to Black",
    }
}

fn step(current: usize, direction: i32, count: usize) -> usize {
    current.saturating_add_signed(direction as isize).min(count - 1)
}

/// Changes one of a marker's settings. Returns false for other rows.
pub fn adjust_marker(marker: &mut Marker, item: Item, direction: i32) -> bool {
    match item {
        Item::LegTime => {
            // Zero is "Auto".
            let seconds = marker.leg.seconds + direction as f32 * LEG_STEP;
            marker.leg.seconds = seconds.clamp(0.0, persist::LONGEST_LEG);
        }
        Item::Blend => {
            const ORDER: [Blend; 4] = [Blend::Smooth, Blend::Linear, Blend::Cut, Blend::Fade];
            let at = ORDER.iter().position(|&each| each == marker.leg.blend).unwrap_or(0);
            marker.leg.blend = ORDER[step(at, direction, ORDER.len())];
        }
        // Right slows down.
        Item::Speed => marker.speed = step(marker.speed, direction, persist::SPEEDS.len()),
        Item::LookAt => marker.look_at = direction > 0,
        Item::Shake => marker.shake = step(marker.shake, direction, persist::SHAKES.len()),
        Item::Filter => marker.wash = step(marker.wash, direction, crate::visuals::wash_count() + 1),
        Item::Blur => marker.blur = (marker.blur + direction).clamp(0, 10),
        _ => return false,
    }
    true
}

fn fill(x: f32, y: f32, width: f32, height: f32, rgba: u32) {
    unsafe { sys::drawGradient(x, y, width, height, rgba, rgba, 0, 0.0, 0.0) };
}

/// Covers the picture for a fade. `amount` runs from 0 (clear) to 1 (black).
pub fn draw_fade(amount: f32) {
    let alpha = (amount.clamp(0.0, 1.0) * 255.0) as u32;
    if alpha > 0 {
        fill(0.0, 0.0, 1.0, 1.0, alpha);
    }
}

fn text(content: &str, x: f32, y: f32, size: f32, rgba: u32) {
    let Ok(content) = std::ffi::CString::new(content) else {
        return;
    };
    let font = unsafe { sys::createFont(c"Segoe UI".as_ptr(), 600, 0) };
    // The last-but-one argument is the alignment: 1 is centred.
    unsafe { sys::drawTextFont(content.as_ptr(), x, y, size, rgba, 1, font) };
}

/// The shot's title, low in the middle of the picture.
pub fn draw_title(title: &str, opacity: f32) {
    let alpha = (opacity.clamp(0.0, 1.0) * 255.0) as u32;
    if alpha == 0 || title.is_empty() {
        return;
    }
    text(title, 0.502, 0.762, 0.06, alpha * 3 / 4);
    text(title, 0.5, 0.76, 0.06, 0xFFFF_FF00 | alpha);
}

/// Shows that a replay is being recorded.
pub fn draw_recording(seconds: f32) {
    fill(0.45, 0.035, 0.1, 0.04, 0x0F13_1BD0);
    text(&format!("● REC {seconds:.0} s"), 0.5, 0.043, 0.022, 0xFF5A_48FF);
}

/// Numbered markers and the route between them, drawn where they are in the
/// world. `markers` and `route` are screen positions; `None` is out of sight.
pub fn draw_in_world(markers: &[Option<(f32, f32)>], route: &[Option<(f32, f32)>], selected: usize, aspect: f32) {
    for &(x, y) in route.iter().flatten() {
        fill(x - 0.0015 / aspect, y - 0.0015, 0.003 / aspect, 0.003, 0xFFFF_FF90);
    }
    for (index, place) in markers.iter().enumerate() {
        let Some((x, y)) = *place else {
            continue;
        };
        let (size, colour) = if index == selected { (0.030, 0xFF2B_1CF0) } else { (0.024, 0x0F13_1BE0) };
        unsafe {
            sys::drawGradient(x - size / 2.0 / aspect, y - size / 2.0, size / aspect, size, colour, colour, 0, size / 2.0, 0.0);
        }
        text(&(index + 1).to_string(), x, y - 0.009, 0.017, 0xFFFF_FFFF);
    }
}

/// The timeline along the bottom of the screen: a tick for each marker, the
/// chosen one in red, and the playhead.
pub fn draw_timeline(times: &[f32], selected: usize, playhead: f32) {
    let Some(&total) = times.last().filter(|&&total| total > 0.0) else {
        return;
    };
    let (left, width, y) = (0.30, 0.65, 0.92);
    fill(left - 0.01, y - 0.025, width + 0.02, 0.05, 0x0F13_1BD0);
    fill(left, y - 0.002, width, 0.004, 0xFFFF_FF50);
    for (index, time) in times.iter().enumerate() {
        let x = left + width * (time / total);
        let (colour, half) = if index == selected { (0xFF2B_1CFF, 0.018) } else { (0xFFFF_FFC0, 0.012) };
        fill(x - 0.0015, y - half, 0.003, half * 2.0, colour);
    }
    let x = left + width * (playhead / total).clamp(0.0, 1.0);
    fill(x - 0.001, y - 0.022, 0.002, 0.044, 0xFFB0_40FF);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_settings_stop_at_their_ends() {
        let mut marker = Marker::default();
        assert!(adjust_marker(&mut marker, Item::LegTime, -1));
        assert_eq!(marker.leg.seconds, 0.0);
        adjust_marker(&mut marker, Item::LegTime, 1);
        adjust_marker(&mut marker, Item::Speed, -1);
        assert_eq!((marker.leg.seconds, marker.speed), (LEG_STEP, 0));
        for _ in 0..9 {
            adjust_marker(&mut marker, Item::Blend, 1);
        }
        assert_eq!(marker.leg.blend, Blend::Fade);
        assert!(!adjust_marker(&mut marker, Item::Play, 1));
    }

    #[test]
    fn every_section_starts_with_the_switch() {
        assert!((0..SECTIONS.len()).all(|section| items(section)[0] == Item::Section));
    }
}
