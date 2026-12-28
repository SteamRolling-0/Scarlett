//! The Editor page: camera markers on a timeline, in the manner of GTA V's
//! Rockstar Editor. It films the live game; it cannot replay what happened.

use vicehook::sys;

use crate::persist::{self, Marker};
use scarlett_camera::path::Blend;

// Settings on the page, in order.
pub const ROW_MARKER: usize = 0;
pub const ROW_ADD: usize = 1;
pub const ROW_UPDATE: usize = 2;
pub const ROW_DELETE: usize = 3;
pub const ROW_LEG_TIME: usize = 4;
pub const ROW_BLEND: usize = 5;
pub const ROW_SPEED: usize = 6;
pub const ROW_LOOK_AT: usize = 7;
pub const ROW_TIMELINE: usize = 8;
pub const ROW_PLAY: usize = 9;
pub const ROW_DURATION: usize = 10;
pub const ROW_DELAY: usize = 11;
pub const ROW_EASE: usize = 12;
pub const ROW_FADE: usize = 13;
pub const ROW_VIDEO: usize = 14;
pub const ROW_CLEAR: usize = 15;
pub const ROW_EXPORT: usize = 16;
pub const ROWS: usize = ROW_EXPORT + 1;

/// One arrow press on Time to Next, in seconds.
pub const LEG_STEP: f32 = 0.5;
/// One arrow press on the timeline, in seconds.
pub const SCRUB_STEP: f32 = 0.2;

/// Whether a row is a short list, which should repeat slowly when held.
pub fn is_list(row: usize) -> bool {
    matches!(row, ROW_MARKER | ROW_BLEND | ROW_SPEED | ROW_VIDEO)
}

pub fn blend_name(blend: Blend) -> &'static str {
    match blend {
        Blend::Smooth => "Smooth",
        Blend::Linear => "Linear",
        Blend::Cut => "Cut",
    }
}

pub fn step_blend(blend: Blend, direction: i32) -> Blend {
    const ORDER: [Blend; 3] = [Blend::Smooth, Blend::Linear, Blend::Cut];
    let at = ORDER.iter().position(|&each| each == blend).unwrap_or(0);
    ORDER[at.saturating_add_signed(direction as isize).min(ORDER.len() - 1)]
}

/// Changes one of a marker's settings. Returns false for other rows.
pub fn adjust_marker(marker: &mut Marker, row: usize, direction: i32) -> bool {
    match row {
        ROW_LEG_TIME => {
            // Zero is "Auto".
            let seconds = marker.leg.seconds + direction as f32 * LEG_STEP;
            marker.leg.seconds = seconds.clamp(0.0, persist::LONGEST_LEG);
        }
        ROW_BLEND => marker.leg.blend = step_blend(marker.leg.blend, direction),
        // Right slows down.
        ROW_SPEED => {
            marker.speed = marker.speed.saturating_add_signed(direction as isize).min(persist::SPEEDS.len() - 1);
        }
        ROW_LOOK_AT => marker.look_at = direction > 0,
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
        assert!(adjust_marker(&mut marker, ROW_LEG_TIME, -1));
        assert_eq!(marker.leg.seconds, 0.0);
        adjust_marker(&mut marker, ROW_LEG_TIME, 1);
        adjust_marker(&mut marker, ROW_SPEED, -1);
        assert_eq!((marker.leg.seconds, marker.speed), (LEG_STEP, 0));
        assert_eq!(step_blend(Blend::Cut, 1), Blend::Cut);
        assert_eq!(step_blend(Blend::Smooth, 1), Blend::Linear);
        assert!(!adjust_marker(&mut marker, ROW_PLAY, 1));
    }
}
