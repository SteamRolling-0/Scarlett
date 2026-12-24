//! Saves a still of the game's picture, through ViceHook's own screen capture.

use std::ffi::CString;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use vicehook::sys;

/// Ticks between the menu going and the capture, so the screen is clean.
const SETTLE_TICKS: u32 = 3;

enum Stage {
    /// Waiting for the menu to leave the screen.
    Clearing(u32),
    /// Asked for, and being written.
    Saving(i32, PathBuf),
}

static SHOT: Mutex<Option<Stage>> = Mutex::new(None);

fn shot() -> MutexGuard<'static, Option<Stage>> {
    SHOT.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// How a photo ended.
pub type Outcome = Result<PathBuf, &'static str>;

/// Asks for a photo once the menu has gone.
pub fn request() {
    shot().get_or_insert(Stage::Clearing(0));
}

/// Whether a photo is being taken.
pub fn busy() -> bool {
    shot().is_some()
}

pub fn cancel() {
    *shot() = None;
}

/// Call every tick. `clear` is whether the menu has gone, and `layers` whether
/// Scarlett's looks should be in the picture.
pub fn update(clear: bool, layers: bool) -> Option<Outcome> {
    let mut pending = shot();
    let outcome = match pending.as_mut()? {
        Stage::Clearing(ticks) => {
            *ticks = if clear { *ticks + 1 } else { 0 };
            if *ticks < SETTLE_TICKS {
                return None;
            }
            match new_file() {
                None => Err("Could not create the photo folder"),
                Some((path, text)) => {
                    // Without looks, ask for the game's picture alone, which
                    // leaves out other mods' overlays too.
                    let id = unsafe { sys::captureScreen(text.as_ptr(), i32::from(layers)) };
                    if id > 0 {
                        *pending = Some(Stage::Saving(id, path));
                        return None;
                    }
                    Err("The photo was refused; see ViceHook.log")
                }
            }
        }
        Stage::Saving(id, path) => match unsafe { sys::captureScreenState(*id) } {
            0 => return None,
            1 => Ok(std::mem::take(path)),
            _ => Err("The photo could not be saved; see ViceHook.log"),
        },
    };
    *pending = None;
    Some(outcome)
}

fn new_file() -> Option<(PathBuf, CString)> {
    let home = std::env::var_os("USERPROFILE")?;
    let folder = PathBuf::from(home).join("Pictures").join("Scarlett");
    std::fs::create_dir_all(&folder).ok()?;
    let path = folder.join(crate::recorder::file_name("png"));
    let text = CString::new(path.to_str()?).ok()?;
    Some((path, text))
}
