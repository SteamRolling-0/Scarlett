//! Low-level Windows mouse capture for the detached camera.
//!
//! Raw Input can be claimed or bypassed by compatibility layers. This path
//! observes the system mouse stream, captures only while the game owns focus,
//! and swallows movement so the cursor remains a stable relative-motion anchor.

use core::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;
use std::thread::{self, JoinHandle};

const WH_MOUSE_LL: i32 = 14;
const HC_ACTION: i32 = 0;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_XBUTTONDOWN: u32 = 0x020B;
const WM_MOUSEHWHEEL: u32 = 0x020E;
const WM_QUIT: u32 = 0x0012;
const PM_NOREMOVE: u32 = 0;
const LLMHF_INJECTED: u32 = 1;
const LLMHF_LOWER_IL_INJECTED: u32 = 2;
const MOUSE_TICK_TIMEOUT_MS: u64 = 500;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct LowLevelMouseData {
    point: Point,
    mouse_data: u32,
    flags: u32,
    time: u32,
    extra_info: usize,
}

#[repr(C)]
struct Message {
    window: *mut c_void,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    point: Point,
    private: u32,
}

type LowLevelMouseProc = unsafe extern "system" fn(i32, usize, isize) -> isize;

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
    fn GetTickCount64() -> u64;
}

#[link(name = "user32")]
extern "system" {
    fn GetForegroundWindow() -> *mut c_void;
    fn GetWindowThreadProcessId(window: *mut c_void, process_id: *mut u32) -> u32;
    fn GetClassNameW(window: *mut c_void, class_name: *mut u16, max_count: i32) -> i32;
    fn GetCursorPos(point: *mut Point) -> i32;
    fn GetWindowRect(window: *mut c_void, rect: *mut Rect) -> i32;
    fn SetThreadDpiAwarenessContext(context: isize) -> isize;
    fn SetWindowsHookExW(
        hook_id: i32,
        proc: Option<LowLevelMouseProc>,
        module: *mut c_void,
        thread_id: u32,
    ) -> *mut c_void;
    fn CallNextHookEx(hook: *mut c_void, code: i32, w_param: usize, l_param: isize) -> isize;
    fn UnhookWindowsHookEx(hook: *mut c_void) -> i32;
    fn PeekMessageW(message: *mut Message, window: *mut c_void, min: u32, max: u32, remove: u32) -> i32;
    fn GetMessageW(message: *mut Message, window: *mut c_void, min: u32, max: u32) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn PostThreadMessageW(thread_id: u32, message: u32, w_param: usize, l_param: isize) -> i32;
}

static PLUGIN_MODULE: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static CAPTURE_ACTIVE: AtomicBool = AtomicBool::new(false);
static HOOK_READY: AtomicBool = AtomicBool::new(false);
static THREAD_ID: AtomicU32 = AtomicU32::new(0);
static LAST_TICK_MS: AtomicU64 = AtomicU64::new(0);
static GAME_FOREGROUND: AtomicBool = AtomicBool::new(false);

static WINDOW_LEFT: AtomicI32 = AtomicI32::new(0);
static WINDOW_TOP: AtomicI32 = AtomicI32::new(0);
static WINDOW_RIGHT: AtomicI32 = AtomicI32::new(0);
static WINDOW_BOTTOM: AtomicI32 = AtomicI32::new(0);
static CURSOR_X: AtomicI32 = AtomicI32::new(0);
static CURSOR_Y: AtomicI32 = AtomicI32::new(0);

static DELTA_X: AtomicI32 = AtomicI32::new(0);
static DELTA_Y: AtomicI32 = AtomicI32::new(0);
static HOOK_MOVES: AtomicU32 = AtomicU32::new(0);
static HOOK_CAPTURED: AtomicU32 = AtomicU32::new(0);
static HOOK_BUTTONS: AtomicU32 = AtomicU32::new(0);
static HOOK_INJECTED: AtomicU32 = AtomicU32::new(0);
static HOOK_OUTSIDE: AtomicU32 = AtomicU32::new(0);
static HOOK_OTHER: AtomicU32 = AtomicU32::new(0);

static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

pub fn set_module(module: *mut c_void) {
    PLUGIN_MODULE.store(module, Ordering::Relaxed);
}

pub fn is_game_foreground() -> bool {
    GAME_FOREGROUND.load(Ordering::Acquire)
}

pub fn take() -> (i32, i32) {
    (DELTA_X.swap(0, Ordering::Relaxed), DELTA_Y.swap(0, Ordering::Relaxed))
}

/// Mouse hook counters since last report: moves, captured moves, buttons,
/// injected moves, moves outside the focused game window and other messages.
pub fn take_diagnostics() -> (u32, u32, u32, u32, u32, u32) {
    (
        HOOK_MOVES.swap(0, Ordering::Relaxed),
        HOOK_CAPTURED.swap(0, Ordering::Relaxed),
        HOOK_BUTTONS.swap(0, Ordering::Relaxed),
        HOOK_INJECTED.swap(0, Ordering::Relaxed),
        HOOK_OUTSIDE.swap(0, Ordering::Relaxed),
        HOOK_OTHER.swap(0, Ordering::Relaxed),
    )
}

pub fn start() -> bool {
    let mut slot = THREAD.lock().unwrap_or_else(|p| p.into_inner());
    if slot.is_some() {
        return HOOK_READY.load(Ordering::Acquire);
    }

    let (ready, started) = std::sync::mpsc::channel();
    let Ok(handle) = thread::Builder::new()
        .name("ScarlettMouseHook".to_string())
        .spawn(move || listen(ready))
    else {
        return false;
    };

    if started.recv() == Ok(true) {
        take();
        *slot = Some(handle);
        true
    } else {
        let _ = handle.join();
        false
    }
}

pub fn stop() {
    CAPTURE_ACTIVE.store(false, Ordering::Release);
    GAME_FOREGROUND.store(false, Ordering::Release);
    let id = THREAD_ID.load(Ordering::Relaxed);
    if id != 0 {
        unsafe { PostThreadMessageW(id, WM_QUIT, 0, 0) };
    }
    if let Some(handle) = THREAD.lock().unwrap_or_else(|p| p.into_inner()).take() {
        let _ = handle.join();
    }
    HOOK_READY.store(false, Ordering::Release);
    take();
}

pub fn set_capture_active(active: bool) {
    if !active {
        CAPTURE_ACTIVE.store(false, Ordering::Release);
        return;
    }
    take();
    LAST_TICK_MS.store(unsafe { GetTickCount64() }, Ordering::Relaxed);
    CAPTURE_ACTIVE.store(HOOK_READY.load(Ordering::Acquire), Ordering::Release);
}

/// Refresh focus, window bounds and cursor anchor on the game script thread.
/// The hook callback only reads cached atomics and never calls window APIs.
pub fn update_context() {
    LAST_TICK_MS.store(unsafe { GetTickCount64() }, Ordering::Relaxed);

    unsafe {
        let window = GetForegroundWindow();
        let mut process_id = 0;
        let has_owner = !window.is_null()
            && GetWindowThreadProcessId(window, &mut process_id) != 0;
        let same_process = has_owner && process_id == GetCurrentProcessId();

        // VODKA may host this plugin in a different process from the actual
        // GTA window. Accept the known GTA VI window class as well as a
        // same-process window; requiring the plugin PID rejects real gameplay.
        let mut class_name = [0u16; 128];
        let class_len = if !window.is_null() {
            GetClassNameW(window, class_name.as_mut_ptr(), class_name.len() as i32)
        } else {
            0
        };
        let gta_window = class_len > 0
            && String::from_utf16_lossy(&class_name[..class_len as usize])
                .eq_ignore_ascii_case("sgaWindowClass");

        if !same_process && !gta_window {
            GAME_FOREGROUND.store(false, Ordering::Release);
            return;
        }

        let mut rect = Rect::default();
        let mut cursor = Point::default();
        if GetWindowRect(window, &mut rect) == 0 || GetCursorPos(&mut cursor) == 0 {
            GAME_FOREGROUND.store(false, Ordering::Release);
            return;
        }

        WINDOW_LEFT.store(rect.left, Ordering::Relaxed);
        WINDOW_TOP.store(rect.top, Ordering::Relaxed);
        WINDOW_RIGHT.store(rect.right, Ordering::Relaxed);
        WINDOW_BOTTOM.store(rect.bottom, Ordering::Relaxed);
        CURSOR_X.store(cursor.x, Ordering::Relaxed);
        CURSOR_Y.store(cursor.y, Ordering::Relaxed);
        GAME_FOREGROUND.store(rect.right > rect.left && rect.bottom > rect.top, Ordering::Release);
    }
}

fn point_inside_game(point: Point) -> bool {
    point.x >= WINDOW_LEFT.load(Ordering::Relaxed)
        && point.x < WINDOW_RIGHT.load(Ordering::Relaxed)
        && point.y >= WINDOW_TOP.load(Ordering::Relaxed)
        && point.y < WINDOW_BOTTOM.load(Ordering::Relaxed)
}

fn add_delta(dx: i32, dy: i32) {
    let _ = DELTA_X.try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
        Some(value.saturating_add(dx).clamp(-4096, 4096))
    });
    let _ = DELTA_Y.try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
        Some(value.saturating_add(dy).clamp(-4096, 4096))
    });
}

fn is_mouse_press_or_wheel(message: u32) -> bool {
    matches!(
        message,
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
            | WM_MOUSEWHEEL | WM_MOUSEHWHEEL
    )
}

unsafe extern "system" fn mouse_hook_proc(code: i32, w_param: usize, l_param: isize) -> isize {
    let message = w_param as u32;
    if code == HC_ACTION
        && CAPTURE_ACTIVE.load(Ordering::Acquire)
        && GAME_FOREGROUND.load(Ordering::Acquire)
        && unsafe { GetTickCount64() }.saturating_sub(LAST_TICK_MS.load(Ordering::Relaxed))
            < MOUSE_TICK_TIMEOUT_MS
        && (message == WM_MOUSEMOVE || is_mouse_press_or_wheel(message))
    {
        let event = unsafe { &*(l_param as *const LowLevelMouseData) };
        if point_inside_game(event.point) {
            if message == WM_MOUSEMOVE {
                HOOK_MOVES.fetch_add(1, Ordering::Relaxed);
                if event.flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED) != 0 {
                    HOOK_INJECTED.fetch_add(1, Ordering::Relaxed);
                }

                // The movement event is swallowed, so Windows leaves the cursor
                // at the cached anchor. Every event reports anchor-to-event motion,
                // not the derivative of the previous event's speed.
                let dx = event.point.x.saturating_sub(CURSOR_X.load(Ordering::Relaxed));
                let dy = event.point.y.saturating_sub(CURSOR_Y.load(Ordering::Relaxed));
                add_delta(dx, dy);
                HOOK_CAPTURED.fetch_add(1, Ordering::Relaxed);
            } else {
                HOOK_BUTTONS.fetch_add(1, Ordering::Relaxed);
            }
            return 1;
        }
        if message == WM_MOUSEMOVE {
            HOOK_OUTSIDE.fetch_add(1, Ordering::Relaxed);
        }
    } else if code == HC_ACTION && CAPTURE_ACTIVE.load(Ordering::Relaxed) {
        HOOK_OTHER.fetch_add(1, Ordering::Relaxed);
    }

    unsafe { CallNextHookEx(core::ptr::null_mut(), code, w_param, l_param) }
}

fn listen(ready: std::sync::mpsc::Sender<bool>) {
    unsafe {
        let mut message: Message = core::mem::zeroed();
        SetThreadDpiAwarenessContext(-4);
        PeekMessageW(&mut message, core::ptr::null_mut(), 0, 0, PM_NOREMOVE);
        THREAD_ID.store(GetCurrentThreadId(), Ordering::Relaxed);

        let module = PLUGIN_MODULE.load(Ordering::Relaxed);
        let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), module, 0);
        if hook.is_null() {
            THREAD_ID.store(0, Ordering::Relaxed);
            HOOK_READY.store(false, Ordering::Release);
            let _ = ready.send(false);
            return;
        }

        HOOK_READY.store(true, Ordering::Release);
        let _ = ready.send(true);
        vicehook::log("SCARLETT: low-level mouse capture ready");

        while GetMessageW(&mut message, core::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }

        CAPTURE_ACTIVE.store(false, Ordering::Release);
        UnhookWindowsHookEx(hook);
        HOOK_READY.store(false, Ordering::Release);
        THREAD_ID.store(0, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_press_filter_excludes_release_events() {
        assert!(is_mouse_press_or_wheel(WM_LBUTTONDOWN));
        assert!(is_mouse_press_or_wheel(WM_MOUSEWHEEL));
        assert!(!is_mouse_press_or_wheel(0x0202));
        assert!(!is_mouse_press_or_wheel(0x0205));
    }

    #[test]
    fn movement_from_anchor_is_stable_for_each_event() {
        let anchor = Point { x: 960, y: 540 };
        for _ in 0..3 {
            let event = Point { x: 970, y: 535 };
            assert_eq!(
                (event.x.saturating_sub(anchor.x), event.y.saturating_sub(anchor.y)),
                (10, -5)
            );
        }
    }
}
