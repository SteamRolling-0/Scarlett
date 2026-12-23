//! Hides the game's map markers ("blips") while freecam is on. Their icons are
//! drawn floating over the world, and the HUD switch leaves them showing.
//!
//! The markers are found in the game's blip pool, laid out as ViceHook's
//! `mapMarkerInfo` reads it. Nothing is deleted: each one is marked hidden and
//! shrunk, and both are undone on the way out.

use core::ffi::c_void;
use std::sync::{Mutex, MutexGuard};
use vicehook::natives::{HUD, MAP};

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn ReadProcessMemory(
        process: *mut c_void,
        address: *const c_void,
        buffer: *mut c_void,
        size: usize,
        read: *mut usize,
    ) -> i32;
}

const ENTRY_SIZE: usize = 0x150;
const MAX_ENTRIES: u32 = 8192;
const HIDDEN_SCALE: f32 = 0.001;
const RESCAN_SECONDS: f32 = 0.5;

#[derive(Clone, Copy)]
struct Blip {
    id: i32,
    scale: f32,
}

struct Hidden {
    blips: Vec<Blip>,
    until_rescan: f32,
    reported: bool,
}

static HIDDEN: Mutex<Hidden> = Mutex::new(Hidden { blips: Vec::new(), until_rescan: 0.0, reported: false });

fn hidden() -> MutexGuard<'static, Hidden> {
    HIDDEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn hidden_modifier() -> u32 {
    crate::joaat("blip_modifier_hidden")
}

/// Reads game memory without crashing if the address turns out to be bad.
fn read<const N: usize>(address: u64) -> Option<[u8; N]> {
    let mut bytes = [0_u8; N];
    let mut done = 0;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as usize as *const c_void,
            bytes.as_mut_ptr().cast(),
            N,
            &mut done,
        )
    };
    (ok != 0 && done == N).then_some(bytes)
}

/// The id and size of a live marker in a pool slot.
fn parse_entry(entry: &[u8; ENTRY_SIZE], slot: u32) -> Option<Blip> {
    let word = |at: usize| [entry[at], entry[at + 1], entry[at + 2], entry[at + 3]];
    let id = i32::from_le_bytes(word(0x140));
    let removed = entry[0x14A] != 0;
    (id > 0 && !removed && (id as u32) >> 8 == slot).then(|| Blip { id, scale: f32::from_le_bytes(word(0xE8)) })
}

/// Every marker the game holds now; `None` if this game build can't be read.
fn live_blips() -> Option<Vec<Blip>> {
    let global = unsafe { vicehook::sys::gameFn(c"world.pool.blips".as_ptr()) } as u64;
    if global == 0 {
        return None;
    }
    let pool = u64::from_le_bytes(read::<8>(global)?);
    let header = read::<16>(pool)?;
    let entries = u64::from_le_bytes(header[0..8].try_into().ok()?);
    let stride = u32::from_le_bytes(header[8..12].try_into().ok()?);
    let count = u32::from_le_bytes(header[12..16].try_into().ok()?);
    if entries == 0 || stride as usize != ENTRY_SIZE || count > MAX_ENTRIES {
        return None;
    }
    Some(
        (0..count)
            .filter_map(|slot| {
                let entry = read::<ENTRY_SIZE>(entries + u64::from(slot) * ENTRY_SIZE as u64)?;
                parse_entry(&entry, slot)
            })
            .collect(),
    )
}

fn can_resize(scale: f32) -> bool {
    scale.is_finite() && scale > HIDDEN_SCALE && scale <= 10.0
}

/// Hides any marker not hidden yet. Call every tick while freecam is on.
pub fn update(delta_seconds: f32) {
    let mut state = hidden();
    state.until_rescan -= delta_seconds;
    if state.until_rescan > 0.0 {
        return;
    }
    state.until_rescan = RESCAN_SECONDS;

    let Some(blips) = live_blips() else {
        if !state.reported {
            state.reported = true;
            vicehook::log("SCARLETT: Could not read the game's map markers");
        }
        return;
    };
    let mut accepted = 0;
    let mut found = 0;
    for blip in blips {
        if state.blips.iter().any(|known| known.id == blip.id) {
            continue;
        }
        found += 1;
        if MAP::BLIP_ADD_MODIFIER(blip.id, hidden_modifier()) {
            accepted += 1;
        }
        if can_resize(blip.scale) {
            HUD::SET_BLIP_SCALE(blip.id, HIDDEN_SCALE);
        }
        state.blips.push(blip);
    }
    if !state.reported {
        state.reported = true;
        vicehook::log(&format!(
            "SCARLETT: Hid {found} map markers; the game took the hidden modifier on {accepted}"
        ));
    }
}

/// Puts every marker still in the game back as it was.
pub fn restore() {
    let mut state = hidden();
    let live = live_blips().unwrap_or_default();
    for blip in state.blips.drain(..) {
        if live.iter().any(|now| now.id == blip.id) {
            MAP::BLIP_REMOVE_MODIFIER(blip.id, hidden_modifier());
            if can_resize(blip.scale) {
                HUD::SET_BLIP_SCALE(blip.id, blip.scale);
            }
        }
    }
    state.until_rescan = 0.0;
    state.reported = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_live_markers_in_their_own_slot_are_read() {
        let mut entry = [0_u8; ENTRY_SIZE];
        entry[0xE8..0xEC].copy_from_slice(&1.0_f32.to_le_bytes());
        entry[0x140..0x144].copy_from_slice(&((3_i32 << 8) | 7).to_le_bytes());
        assert!(parse_entry(&entry, 3).is_some_and(|blip| blip.scale == 1.0));
        assert!(parse_entry(&entry, 4).is_none());
        entry[0x14A] = 1;
        assert!(parse_entry(&entry, 3).is_none());
    }
}
