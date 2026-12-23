//! Read the game's own WM_INPUT stream without replacing its raw-input registration.
//!
//! ViceHook loads plugins into the game process. The game already registers its
//! mouse device; we locate that registration's target HWND and subclass its
//! window procedure. This observes the same WM_INPUT packets the game receives,
//! without taking ownership of the process-wide mouse registration.

use core::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicPtr, Ordering};

const WM_MOUSEMOVE: u32 = 0x0200;
const WM_KEYDOWN: u32 = 0x0100;
const WM_SYSKEYDOWN: u32 = 0x0104;
const VK_RETURN: usize = 0x0D;
const NUMPAD_ENTER_SCAN_CODE: u32 = 0x1C;
const LPARAM_EXTENDED_KEY: u32 = 1 << 24;
const LPARAM_PREVIOUS_DOWN: u32 = 1 << 30;
const WM_INPUT: u32 = 0x00FF;
const RID_INPUT: u32 = 0x1000_0003;
const RIM_TYPEMOUSE: u32 = 0;
const MOUSE_MOVE_ABSOLUTE: u16 = 1;
const GWLP_WNDPROC: i32 = -4;
const GA_ROOT: u32 = 2;
const USAGE_PAGE_GENERIC: u16 = 1;
const USAGE_MOUSE: u16 = 2;
const GET_MODULE_HANDLE_EX_FLAG_PIN: u32 = 0x1;
const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x4;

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

#[repr(C)]
pub(crate) struct Rect {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

type WindowProc = unsafe extern "system" fn(*mut c_void, u32, usize, isize) -> isize;

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn GetModuleHandleExW(flags: u32, address: *const c_void, module: *mut *mut c_void) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn GetClientRect(window: *mut c_void, rect: *mut Rect) -> i32;
    fn IsWindow(window: *mut c_void) -> i32;
    fn GetForegroundWindow() -> *mut c_void;
    fn GetWindowThreadProcessId(window: *mut c_void, process_id: *mut u32) -> u32;
    fn GetAncestor(window: *mut c_void, flags: u32) -> *mut c_void;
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
static INPUT_WINDOW: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static PREVIOUS_WNDPROC: AtomicIsize = AtomicIsize::new(0);
// Keyboard messages normally go to the focused game window, which can differ
// from the HWND registered as the game's Raw Input mouse target.
static KEYBOARD_WINDOW: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static PREVIOUS_KEYBOARD_WNDPROC: AtomicIsize = AtomicIsize::new(0);
static LEGACY_FALLBACK: AtomicBool = AtomicBool::new(false);
static LAST_LEGACY_X: AtomicI32 = AtomicI32::new(i32::MIN);
static LAST_LEGACY_Y: AtomicI32 = AtomicI32::new(i32::MIN);

static DELTA_X: AtomicI32 = AtomicI32::new(0);
static DELTA_Y: AtomicI32 = AtomicI32::new(0);
static NUMPAD_ENTER_PRESSED: AtomicBool = AtomicBool::new(false);

fn is_numpad_enter_keydown(message: u32, w_param: usize, l_param: isize) -> bool {
    let bits = l_param as u32;
    (message == WM_KEYDOWN || message == WM_SYSKEYDOWN)
        && w_param == VK_RETURN
        && ((bits >> 16) & 0xFF) == NUMPAD_ENTER_SCAN_CODE
        && bits & LPARAM_EXTENDED_KEY != 0
        && bits & LPARAM_PREVIOUS_DOWN == 0
}

/// Consume a keypad Enter press observed from the game's actual Windows key message.
pub fn take_numpad_enter_pressed() -> bool {
    NUMPAD_ENTER_PRESSED.swap(false, Ordering::AcqRel)
}

pub fn take() -> (i32, i32) {
    (DELTA_X.swap(0, Ordering::Relaxed), DELTA_Y.swap(0, Ordering::Relaxed))
}

/// The game window's width divided by its height; 16:9 if it can't be read.
/// The game's window, or null before freecam has found it.
pub fn game_window() -> *mut c_void {
    GAME_WINDOW.load(Ordering::Acquire)
}

pub fn window_aspect() -> f32 {
    let window = GAME_WINDOW.load(Ordering::Acquire);
    let mut rect = Rect { left: 0, top: 0, right: 0, bottom: 0 };
    if !window.is_null() && unsafe { GetClientRect(window, &mut rect) } != 0 {
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        if width > 0 && height > 0 {
            return width as f32 / height as f32;
        }
    }
    16.0 / 9.0
}

/// Attach to the HWND that the game itself registered for mouse Raw Input.
pub fn start() -> bool {
    NUMPAD_ENTER_PRESSED.store(false, Ordering::Release);
    // Still hooked from before (see `stop`): never hook the same window twice.
    let hooked = INPUT_WINDOW.load(Ordering::Acquire);
    if !hooked.is_null() && unsafe { IsWindow(hooked) } != 0 {
        // `stop` may have removed only the keyboard hook.
        unsafe { hook_keyboard(GAME_WINDOW.load(Ordering::Acquire), hooked) };
        RAW_READY.store(true, Ordering::Release);
        return true;
    }

    unsafe {
        let class_name: Vec<u16> = "sgaWindowClass"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let game_window = FindWindowW(class_name.as_ptr(), core::ptr::null());
        let mut game_pid = 0u32;
        if game_window.is_null()
            || GetWindowThreadProcessId(game_window, &mut game_pid) == 0
            || game_pid != GetCurrentProcessId()
        {
            vicehook::log("SCARLETT: Could not find GTA VI sgaWindowClass in this process");
            return false;
        }

        let mut input_window = core::ptr::null_mut();
        let mut has_mouse_registration = false;
        let mut count = 0u32;
        let device_size = core::mem::size_of::<RawInputDevice>() as u32;
        let queried = GetRegisteredRawInputDevices(core::ptr::null_mut(), &mut count, device_size);

        // Subclass the actual existing Raw Input target when it belongs to the
        // game process. Some layers use a different HWND than the render window.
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
                        input_window = device.target;
                        break;
                    }
                }
            }
        }

        // A null Raw Input target receives WM_INPUT in the focused game
        // window. Without any Raw Input mouse registration, use WM_MOUSEMOVE.
        if input_window.is_null() {
            input_window = game_window;
        }
        LEGACY_FALLBACK.store(!has_mouse_registration, Ordering::Release);

        let previous = GetWindowLongPtrW(input_window, GWLP_WNDPROC);
        if previous == 0 {
            vicehook::log("SCARLETT: could not read the GTA VI window procedure");
            return false;
        }

        GAME_WINDOW.store(game_window, Ordering::Release);
        INPUT_WINDOW.store(input_window, Ordering::Release);
        PREVIOUS_WNDPROC.store(previous, Ordering::Release);
        let installed = SetWindowLongPtrW(input_window, GWLP_WNDPROC, raw_window_proc as *const () as isize);
        if installed == 0 {
            GAME_WINDOW.store(core::ptr::null_mut(), Ordering::Release);
            INPUT_WINDOW.store(core::ptr::null_mut(), Ordering::Release);
            PREVIOUS_WNDPROC.store(0, Ordering::Release);
            vicehook::log("SCARLETT: could not subclass the game's mouse-input window procedure");
            return false;
        }

        // Preserve the exact procedure returned by SetWindowLongPtr in case
        // another layer changed the window proc between the read and write.
        PREVIOUS_WNDPROC.store(installed, Ordering::Release);

        hook_keyboard(game_window, input_window);

        RAW_READY.store(true, Ordering::Release);
        vicehook::log("SCARLETT: Attached to GTA VI mouse-input window procedure");
        true
    }
}

/// The registered mouse Raw Input target is not guaranteed to be the window
/// that receives normal keyboard messages. Tap the game window too when those
/// HWNDs differ, without changing its input delivery.
unsafe fn hook_keyboard(game_window: *mut c_void, input_window: *mut c_void) {
    if game_window.is_null() || game_window == input_window {
        return;
    }
    let already_hooked = KEYBOARD_WINDOW.load(Ordering::Acquire);
    if already_hooked == game_window && IsWindow(already_hooked) != 0 {
        return;
    }
    let previous = GetWindowLongPtrW(game_window, GWLP_WNDPROC);
    if previous == 0 {
        vicehook::log("SCARLETT: Could not read the game's keyboard window procedure");
        return;
    }
    let installed = SetWindowLongPtrW(game_window, GWLP_WNDPROC, keyboard_window_proc as *const () as isize);
    if installed == 0 {
        vicehook::log("SCARLETT: Could not attach the game's keyboard window procedure");
        return;
    }
    PREVIOUS_KEYBOARD_WNDPROC.store(installed, Ordering::Release);
    KEYBOARD_WINDOW.store(game_window, Ordering::Release);
}

/// Stops capturing and unhooks. The saved window procedure is never cleared,
/// because messages may still be passing through ours.
pub fn stop() {
    CAPTURE_ACTIVE.store(false, Ordering::Release);
    GAME_FOREGROUND.store(false, Ordering::Release);
    RAW_READY.store(false, Ordering::Release);
    NUMPAD_ENTER_PRESSED.store(false, Ordering::Release);
    take();

    // Restore the separate keyboard-window hook first, when it is still ours.
    let keyboard_window = KEYBOARD_WINDOW.load(Ordering::Acquire);
    if !keyboard_window.is_null() {
        let ours = keyboard_window_proc as *const () as isize;
        unsafe {
            if IsWindow(keyboard_window) == 0 {
                KEYBOARD_WINDOW.store(core::ptr::null_mut(), Ordering::Release);
                PREVIOUS_KEYBOARD_WNDPROC.store(0, Ordering::Release);
            } else if GetWindowLongPtrW(keyboard_window, GWLP_WNDPROC) != ours {
                // Another plugin is above us and may still call our procedure.
                let mut module = core::ptr::null_mut();
                GetModuleHandleExW(
                    GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                    ours as *const c_void,
                    &mut module,
                );
            } else {
                SetWindowLongPtrW(
                    keyboard_window,
                    GWLP_WNDPROC,
                    PREVIOUS_KEYBOARD_WNDPROC.load(Ordering::Acquire),
                );
                KEYBOARD_WINDOW.store(core::ptr::null_mut(), Ordering::Release);
                PREVIOUS_KEYBOARD_WNDPROC.store(0, Ordering::Release);
            }
        }
    }

    let input_window = INPUT_WINDOW.load(Ordering::Acquire);
    if input_window.is_null() {
        return;
    }
    let ours = raw_window_proc as *const () as isize;
    unsafe {
        if IsWindow(input_window) != 0 && GetWindowLongPtrW(input_window, GWLP_WNDPROC) != ours {
            // Someone hooked the window after us and still calls our procedure.
            // Stay in the chain, and keep this DLL loaded so that call stays valid.
            let mut module = core::ptr::null_mut();
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                ours as *const c_void,
                &mut module,
            );
            return;
        }
        if IsWindow(input_window) != 0 {
            SetWindowLongPtrW(input_window, GWLP_WNDPROC, PREVIOUS_WNDPROC.load(Ordering::Acquire));
        }
    }
    INPUT_WINDOW.store(core::ptr::null_mut(), Ordering::Release);
    GAME_WINDOW.store(core::ptr::null_mut(), Ordering::Release);
}
pub fn set_capture_active(active: bool) {
    take();
    NUMPAD_ENTER_PRESSED.store(false, Ordering::Release);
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
    let _ = DELTA_X.try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
        Some(value.saturating_add(dx).clamp(-4096, 4096))
    });
    let _ = DELTA_Y.try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
        Some(value.saturating_add(dy).clamp(-4096, 4096))
    });
}

unsafe fn read_raw_input(handle: *mut c_void) {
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
        return;
    }
    if input.header.kind != RIM_TYPEMOUSE {
        return;
    }
    if input.mouse.flags & MOUSE_MOVE_ABSOLUTE != 0 {
        return;
    }

    add_delta(input.mouse.last_x, input.mouse.last_y);
}

unsafe extern "system" fn keyboard_window_proc(
    window: *mut c_void,
    message: u32,
    w_param: usize,
    l_param: isize,
) -> isize {
    if is_numpad_enter_keydown(message, w_param, l_param) {
        NUMPAD_ENTER_PRESSED.store(true, Ordering::Release);
    }

    let previous = PREVIOUS_KEYBOARD_WNDPROC.load(Ordering::Acquire);
    if previous != 0 {
        let proc: WindowProc = unsafe { core::mem::transmute(previous) };
        unsafe { CallWindowProcW(Some(proc), window, message, w_param, l_param) }
    } else {
        0
    }
}

unsafe extern "system" fn raw_window_proc(
    window: *mut c_void,
    message: u32,
    w_param: usize,
    l_param: isize,
) -> isize {
    if is_numpad_enter_keydown(message, w_param, l_param) {
        NUMPAD_ENTER_PRESSED.store(true, Ordering::Release);
    }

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
    }

    let previous = PREVIOUS_WNDPROC.load(Ordering::Acquire);
    if previous != 0 {
        let proc: WindowProc = unsafe { core::mem::transmute(previous) };
        unsafe { CallWindowProcW(Some(proc), window, message, w_param, l_param) }
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keypad_enter_uses_extended_win32_key_message_not_plain_enter() {
        let keypad_enter = ((NUMPAD_ENTER_SCAN_CODE << 16) | LPARAM_EXTENDED_KEY) as isize;
        let main_enter = (NUMPAD_ENTER_SCAN_CODE << 16) as isize;
        assert!(is_numpad_enter_keydown(WM_KEYDOWN, VK_RETURN, keypad_enter));
        assert!(is_numpad_enter_keydown(WM_SYSKEYDOWN, VK_RETURN, keypad_enter));
        assert!(!is_numpad_enter_keydown(WM_KEYDOWN, VK_RETURN, main_enter));
        assert!(!is_numpad_enter_keydown(
            WM_KEYDOWN,
            VK_RETURN,
            keypad_enter | LPARAM_PREVIOUS_DOWN as isize,
        ));
        assert!(!is_numpad_enter_keydown(WM_KEYDOWN, 0x70, keypad_enter));
    }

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
