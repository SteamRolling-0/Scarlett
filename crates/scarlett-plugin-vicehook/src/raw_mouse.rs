//! Read the game's own WM_INPUT stream without replacing its raw-input registration.
//!
//! ViceHook loads plugins into the game process. The game already registers its
//! mouse device; we locate that registration's target HWND and subclass its
//! window procedure. This observes the same WM_INPUT packets the game receives,
//! without taking ownership of the process-wide mouse registration.

use core::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicPtr, AtomicU32, Ordering};

const WM_MOUSEMOVE: u32 = 0x0200;
const WM_INPUT: u32 = 0x00FF;
const RID_INPUT: u32 = 0x1000_0003;
const RIM_TYPEMOUSE: u32 = 0;
const MOUSE_MOVE_ABSOLUTE: u16 = 1;
const GWLP_WNDPROC: i32 = -4;
const GA_ROOT: u32 = 2;
const USAGE_PAGE_GENERIC: u16 = 1;
const USAGE_MOUSE: u16 = 2;
const MAX_CLASS_CHARS: usize = 128;

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct RawInputDevice {
    usage_page: u16,
    usage: u16,
    flags: u32,
    target: *mut c_void,
}

#[repr(C)]
#[allow(dead_code)]
struct RawInputHeader {
    kind: u32,
    size: u32,
    device: *mut c_void,
    w_param: usize,
}

#[repr(C)]
#[allow(dead_code)]
struct RawMouse {
    flags: u16,
    buttons: u32,
    raw_buttons: u32,
    last_x: i32,
    last_y: i32,
    extra: u32,
}

#[repr(C)]
struct RawInput {
    header: RawInputHeader,
    mouse: RawMouse,
}

type WindowProc = unsafe extern "system" fn(*mut c_void, u32, usize, isize) -> isize;

#[link(name = "user32")]
extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn GetForegroundWindow() -> *mut c_void;
    fn GetWindowThreadProcessId(window: *mut c_void, process_id: *mut u32) -> u32;
    fn GetAncestor(window: *mut c_void, flags: u32) -> *mut c_void;
    fn GetClassNameW(window: *mut c_void, class_name: *mut u16, max_count: i32) -> i32;
    fn FindWindowW(class_name: *const u16, window_name: *const u16) -> *mut c_void;
    fn GetRegisteredRawInputDevices(devices: *mut RawInputDevice, count: *mut u32, size: u32) -> u32;
    fn GetRawInputData(input: *mut c_void, command: u32, data: *mut c_void, size: *mut u32, header_size: u32) -> u32;
    fn GetWindowLongPtrW(window: *mut c_void, index: i32) -> isize;
    fn SetWindowLongPtrW(window: *mut c_void, index: i32, value: isize) -> isize;
    fn CallWindowProcW(previous: Option<WindowProc>, window: *mut c_void, message: u32, w_param: usize, l_param: isize) -> isize;
}

static CAPTURE_ACTIVE: AtomicBool = AtomicBool::new(false);
static RAW_READY: AtomicBool = AtomicBool::new(false);
static GAME_FOREGROUND: AtomicBool = AtomicBool::new(false);
static GAME_WINDOW: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static PREVIOUS_WNDPROC: AtomicIsize = AtomicIsize::new(0);
static LEGACY_FALLBACK: AtomicBool = AtomicBool::new(false);
static LAST_LEGACY_X: AtomicI32 = AtomicI32::new(i32::MIN);
static LAST_LEGACY_Y: AtomicI32 = AtomicI32::new(i32::MIN);

static DELTA_X: AtomicI32 = AtomicI32::new(0);
static DELTA_Y: AtomicI32 = AtomicI32::new(0);
static RAW_MESSAGES: AtomicU32 = AtomicU32::new(0);
static RAW_ACCEPTED: AtomicU32 = AtomicU32::new(0);
static RAW_READ_ERRORS: AtomicU32 = AtomicU32::new(0);
static RAW_NON_MOUSE: AtomicU32 = AtomicU32::new(0);
static RAW_ABSOLUTE: AtomicU32 = AtomicU32::new(0);
static LEGACY_MOVES: AtomicU32 = AtomicU32::new(0);

pub fn take() -> (i32, i32) {
    (DELTA_X.swap(0, Ordering::Relaxed), DELTA_Y.swap(0, Ordering::Relaxed))
}

pub fn take_diagnostics() -> (u32, u32, u32, u32, u32, u32) {
    (
        RAW_MESSAGES.swap(0, Ordering::Relaxed),
        RAW_ACCEPTED.swap(0, Ordering::Relaxed),
        RAW_READ_ERRORS.swap(0, Ordering::Relaxed),
        RAW_NON_MOUSE.swap(0, Ordering::Relaxed),
        RAW_ABSOLUTE.swap(0, Ordering::Relaxed),
        LEGACY_MOVES.swap(0, Ordering::Relaxed),
    )
}

pub fn is_game_foreground() -> bool {
    GAME_FOREGROUND.load(Ordering::Acquire)
}

/// Attach to the HWND that the game itself registered for mouse Raw Input.
pub fn start() -> bool {
    if RAW_READY.load(Ordering::Acquire) {
        return true;
    }

    unsafe {
        let mut target = core::ptr::null_mut();
        let mut has_mouse_registration = false;
        let mut count = 0u32;
        let device_size = core::mem::size_of::<RawInputDevice>() as u32;
        let queried = GetRegisteredRawInputDevices(core::ptr::null_mut(), &mut count, device_size);

        // Inspect the existing registration if available, but never replace it.
        if queried != u32::MAX && count > 0 && count <= 64 {
            let mut devices = vec![
                RawInputDevice {
                    usage_page: 0,
                    usage: 0,
                    flags: 0,
                    target: core::ptr::null_mut(),
                };
                count as usize
            ];
            let received = GetRegisteredRawInputDevices(devices.as_mut_ptr(), &mut count, device_size);
            if received != u32::MAX {
                for device in devices.iter().take(received as usize) {
                    if device.usage_page != USAGE_PAGE_GENERIC || device.usage != USAGE_MOUSE {
                        continue;
                    }
                    has_mouse_registration = true;
                    if device.target.is_null() {
                        continue;
                    }

                    let mut pid = 0u32;
                    if GetWindowThreadProcessId(device.target, &mut pid) != 0
                        && pid == GetCurrentProcessId()
                    {
                        let mut class_name = [0u16; MAX_CLASS_CHARS];
                        let len = GetClassNameW(
                            device.target,
                            class_name.as_mut_ptr(),
                            class_name.len() as i32,
                        );
                        if len > 0
                            && String::from_utf16_lossy(&class_name[..len as usize])
                                .eq_ignore_ascii_case("sgaWindowClass")
                        {
                            target = device.target;
                            break;
                        }
                    }
                }
            }
        }

        if target.is_null() {
            // A null registration target routes WM_INPUT to the focused window.
            // If no mouse Raw Input registration exists, WM_MOUSEMOVE is the
            // fallback for compatibility paths that still emit legacy messages.
            let class_name: Vec<u16> = "sgaWindowClass"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let candidate = FindWindowW(class_name.as_ptr(), core::ptr::null());
            let mut pid = 0u32;
            if !candidate.is_null()
                && GetWindowThreadProcessId(candidate, &mut pid) != 0
                && pid == GetCurrentProcessId()
            {
                target = candidate;
            }
            LEGACY_FALLBACK.store(!has_mouse_registration, Ordering::Release);
        } else {
            LEGACY_FALLBACK.store(false, Ordering::Release);
        }

        if target.is_null() {
            vicehook::log("SCARLETT: GTA VI game window could not be found for mouse input capture");
            return false;
        }

        let previous = GetWindowLongPtrW(target, GWLP_WNDPROC);
        if previous == 0 {
            vicehook::log("SCARLETT: could not read the GTA VI window procedure");
            return false;
        }

        GAME_WINDOW.store(target, Ordering::Release);
        PREVIOUS_WNDPROC.store(previous, Ordering::Release);
        let installed = SetWindowLongPtrW(target, GWLP_WNDPROC, raw_window_proc as *const () as isize);
        if installed == 0 {
            GAME_WINDOW.store(core::ptr::null_mut(), Ordering::Release);
            PREVIOUS_WNDPROC.store(0, Ordering::Release);
            vicehook::log("SCARLETT: could not subclass the GTA VI window procedure");
            return false;
        }

        // Preserve the exact procedure returned by SetWindowLongPtr in case
        // another layer changed the window proc between the read and write.
        PREVIOUS_WNDPROC.store(installed, Ordering::Release);
        RAW_READY.store(true, Ordering::Release);
        vicehook::log("SCARLETT: attached to GTA VI window Raw Input procedure");
        true
    }
}

pub fn stop() {
    CAPTURE_ACTIVE.store(false, Ordering::Release);
    GAME_FOREGROUND.store(false, Ordering::Release);

    unsafe {
        let window = GAME_WINDOW.swap(core::ptr::null_mut(), Ordering::AcqRel);
        let previous = PREVIOUS_WNDPROC.swap(0, Ordering::AcqRel);
        if !window.is_null() && previous != 0 {
            let current = GetWindowLongPtrW(window, GWLP_WNDPROC);
            let ours = raw_window_proc as *const () as isize;
            // Do not overwrite a different plugin's later subclass.
            if current == ours {
                SetWindowLongPtrW(window, GWLP_WNDPROC, previous);
            }
        }
    }

    RAW_READY.store(false, Ordering::Release);
    take();
}

pub fn set_capture_active(active: bool) {
    take();
    LAST_LEGACY_X.store(i32::MIN, Ordering::Relaxed);
    LAST_LEGACY_Y.store(i32::MIN, Ordering::Relaxed);
    CAPTURE_ACTIVE.store(active && RAW_READY.load(Ordering::Acquire), Ordering::Release);
}

/// Update the foreground gate. Input is only consumed while GTA's own window
/// is foreground; the underlying game still receives every WM_INPUT message.
pub fn update_context() {
    let window = GAME_WINDOW.load(Ordering::Acquire);
    if window.is_null() {
        GAME_FOREGROUND.store(false, Ordering::Release);
        return;
    }

    unsafe {
        let foreground = GetForegroundWindow();
        let root = if foreground.is_null() {
            core::ptr::null_mut()
        } else {
            GetAncestor(foreground, GA_ROOT)
        };
        let foreground_root = if root.is_null() { foreground } else { root };
        GAME_FOREGROUND.store(foreground_root == window, Ordering::Release);
    }
}

fn add_delta(dx: i32, dy: i32) {
    let _ = DELTA_X.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
        Some(value.saturating_add(dx).clamp(-4096, 4096))
    });
    let _ = DELTA_Y.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
        Some(value.saturating_add(dy).clamp(-4096, 4096))
    });
}

unsafe fn read_raw_input(handle: *mut c_void) {
    RAW_MESSAGES.fetch_add(1, Ordering::Relaxed);

    if !CAPTURE_ACTIVE.load(Ordering::Acquire)
        || !GAME_FOREGROUND.load(Ordering::Acquire)
    {
        return;
    }

    let mut input: RawInput = core::mem::zeroed();
    let mut size = core::mem::size_of::<RawInput>() as u32;
    let copied = GetRawInputData(
        handle,
        RID_INPUT,
        (&mut input as *mut RawInput).cast(),
        &mut size,
        core::mem::size_of::<RawInputHeader>() as u32,
    );

    if copied == u32::MAX || copied < core::mem::size_of::<RawInputHeader>() as u32 {
        RAW_READ_ERRORS.fetch_add(1, Ordering::Relaxed);
        return;
    }
    if input.header.kind != RIM_TYPEMOUSE {
        RAW_NON_MOUSE.fetch_add(1, Ordering::Relaxed);
        return;
    }
    if input.mouse.flags & MOUSE_MOVE_ABSOLUTE != 0 {
        RAW_ABSOLUTE.fetch_add(1, Ordering::Relaxed);
        return;
    }

    add_delta(input.mouse.last_x, input.mouse.last_y);
    RAW_ACCEPTED.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "system" fn raw_window_proc(
    window: *mut c_void,
    message: u32,
    w_param: usize,
    l_param: isize,
) -> isize {
    if message == WM_INPUT {
        unsafe { read_raw_input(l_param as *mut c_void) };
    } else if message == WM_MOUSEMOVE
        && LEGACY_FALLBACK.load(Ordering::Acquire)
        && CAPTURE_ACTIVE.load(Ordering::Acquire)
        && GAME_FOREGROUND.load(Ordering::Acquire)
    {
        let packed = l_param as u32;
        let x = (packed as u16 as i16) as i32;
        let y = ((packed >> 16) as u16 as i16) as i32;
        let previous_x = LAST_LEGACY_X.swap(x, Ordering::Relaxed);
        let previous_y = LAST_LEGACY_Y.swap(y, Ordering::Relaxed);
        if previous_x != i32::MIN && previous_y != i32::MIN {
            add_delta(x - previous_x, y - previous_y);
        }
        LEGACY_MOVES.fetch_add(1, Ordering::Relaxed);
    }

    let previous = PREVIOUS_WNDPROC.load(Ordering::Acquire);
    if previous != 0 {
        let proc: WindowProc = unsafe { core::mem::transmute(previous) };
        unsafe { CallWindowProcW(Some(proc), window, message, w_param, l_param) }
    } else {
        unsafe { 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_delta_accumulates_and_clamps() {
        DELTA_X.store(0, Ordering::Relaxed);
        DELTA_Y.store(0, Ordering::Relaxed);
        add_delta(100, -50);
        assert_eq!(take(), (100, -50));
        add_delta(10_000, -10_000);
        assert_eq!(take(), (4096, -4096));
    }

    #[test]
    fn raw_mouse_layout_matches_windows_x64_layout() {
        assert_eq!(core::mem::size_of::<RawMouse>(), 24);
        assert_eq!(core::mem::size_of::<RawInputHeader>(), 24);
        assert_eq!(core::mem::size_of::<RawInput>(), 48);
    }
}
