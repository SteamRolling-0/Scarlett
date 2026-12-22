//! Relative mouse movement through Windows Raw Input. It reports what the device
//! moved, so cursor position, cursor warps and display scaling have no effect.
//!
//! A process has one raw-input target per device type, so `start` borrows the
//! mouse registration and `stop` hands back whatever was registered before.

use core::ffi::c_void;
use std::sync::atomic::{AtomicI32, AtomicIsize, AtomicU32, Ordering};
use std::sync::{mpsc, Mutex};
use std::thread::{self, JoinHandle};

const WM_QUIT: u32 = 0x0012;
const WM_INPUT: u32 = 0x00FF;
const RID_INPUT: u32 = 0x1000_0003;
const RIM_TYPEMOUSE: u32 = 0;
const MOUSE_MOVE_ABSOLUTE: u16 = 1;
const GWLP_WNDPROC: i32 = -4;
const RIDEV_REMOVE: u32 = 0x0001;
const RIDEV_INPUTSINK: u32 = 0x0100;
const USAGE_PAGE_GENERIC: u16 = 1;
const USAGE_MOUSE: u16 = 2;
const HWND_MESSAGE: isize = -3;
const MAX_DEVICES: usize = 16;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Point { x: i32, y: i32 }
#[repr(C)]
#[derive(Clone, Copy)]
struct Device { usage_page: u16, usage: u16, flags: u32, target: *mut c_void }
#[repr(C)]
struct Header { kind: u32, size: u32, device: *mut c_void, w_param: usize }
#[repr(C)]
struct Mouse { flags: u16, buttons: u32, raw_buttons: u32, x: i32, y: i32, extra: u32 }
#[repr(C)]
struct Input { header: Header, mouse: Mouse }
#[repr(C)]
struct Message { window: *mut c_void, message: u32, w_param: usize, l_param: isize, time: u32, x: i32, y: i32, private: u32 }

const _: () = assert!(core::mem::size_of::<Mouse>() == 24);

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
}

#[link(name = "user32")]
extern "system" {
    fn GetCursorPos(point: *mut Point) -> i32;
    fn WindowFromPoint(point: Point) -> *mut c_void;
    fn GetAncestor(window: *mut c_void, flags: u32) -> *mut c_void;
    fn GetWindowThreadProcessId(window: *mut c_void, process_id: *mut u32) -> u32;
    fn CreateWindowExW(
        ex_style: u32, class: *const u16, name: *const u16, style: u32,
        x: i32, y: i32, width: i32, height: i32,
        parent: *mut c_void, menu: *mut c_void, instance: *mut c_void, param: *mut c_void,
    ) -> *mut c_void;
    fn DestroyWindow(window: *mut c_void) -> i32;
    fn SetWindowLongPtrW(window: *mut c_void, index: i32, value: isize) -> isize;
    fn CallWindowProcW(previous: Option<WindowProc>, window: *mut c_void, message: u32, w_param: usize, l_param: isize) -> isize;
    fn DefWindowProcW(window: *mut c_void, message: u32, w_param: usize, l_param: isize) -> isize;
    fn RegisterRawInputDevices(devices: *const Device, count: u32, size: u32) -> i32;
    fn GetRegisteredRawInputDevices(devices: *mut Device, count: *mut u32, size: u32) -> u32;
    fn GetRawInputData(input: *mut c_void, command: u32, data: *mut c_void, size: *mut u32, header_size: u32) -> u32;
    fn GetMessageW(message: *mut Message, window: *mut c_void, min: u32, max: u32) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn PostThreadMessageW(thread_id: u32, message: u32, w_param: usize, l_param: isize) -> i32;
}

static DELTA_X: AtomicI32 = AtomicI32::new(0);
static DELTA_Y: AtomicI32 = AtomicI32::new(0);
static RAW_MESSAGES: AtomicU32 = AtomicU32::new(0);
static RAW_ACCEPTED: AtomicU32 = AtomicU32::new(0);
static RAW_READ_ERRORS: AtomicU32 = AtomicU32::new(0);
static RAW_NON_MOUSE: AtomicU32 = AtomicU32::new(0);
static RAW_ABSOLUTE: AtomicU32 = AtomicU32::new(0);
static RAW_OUTSIDE_GAME: AtomicU32 = AtomicU32::new(0);
static THREAD_ID: AtomicU32 = AtomicU32::new(0);
static PREVIOUS_WNDPROC: AtomicIsize = AtomicIsize::new(0);
static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

/// Movement in mouse counts since the last call.
pub fn take() -> (i32, i32) {
    (DELTA_X.swap(0, Ordering::Relaxed), DELTA_Y.swap(0, Ordering::Relaxed))
}

/// Raw-input health counters since the last call: messages, accepted packets,
/// read errors, non-mouse packets, absolute packets and packets outside the game.
pub fn take_diagnostics() -> (u32, u32, u32, u32, u32, u32) {
    (
        RAW_MESSAGES.swap(0, Ordering::Relaxed),
        RAW_ACCEPTED.swap(0, Ordering::Relaxed),
        RAW_READ_ERRORS.swap(0, Ordering::Relaxed),
        RAW_NON_MOUSE.swap(0, Ordering::Relaxed),
        RAW_ABSOLUTE.swap(0, Ordering::Relaxed),
        RAW_OUTSIDE_GAME.swap(0, Ordering::Relaxed),
    )
}

/// Starts listening. Returns false if Windows refused the registration.
pub fn start() -> bool {
    let mut slot = THREAD.lock().unwrap_or_else(|p| p.into_inner());
    if slot.is_some() {
        return true;
    }
    let (ready, started) = mpsc::channel();
    let Ok(handle) = thread::Builder::new()
        .name("ScarlettRawMouse".to_string())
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

/// Stops listening and restores the previous mouse registration.
pub fn stop() {
    let Some(handle) = THREAD.lock().unwrap_or_else(|p| p.into_inner()).take() else {
        return;
    };
    unsafe { PostThreadMessageW(THREAD_ID.load(Ordering::Relaxed), WM_QUIT, 0, 0) };
    let _ = handle.join();
    take();
}

fn previous_mouse_registration() -> Option<Device> {
    let empty = Device { usage_page: 0, usage: 0, flags: 0, target: core::ptr::null_mut() };
    let mut devices = [empty; MAX_DEVICES];
    let mut capacity = MAX_DEVICES as u32;
    let found = unsafe {
        GetRegisteredRawInputDevices(devices.as_mut_ptr(), &mut capacity, core::mem::size_of::<Device>() as u32)
    };
    // An error is reported as u32::MAX.
    let found = if found == u32::MAX { 0 } else { (found as usize).min(MAX_DEVICES) };
    devices[..found]
        .iter()
        .copied()
        .find(|d| d.usage_page == USAGE_PAGE_GENERIC && d.usage == USAGE_MOUSE)
}

fn register(device: &Device) -> bool {
    unsafe { RegisterRawInputDevices(device, 1, core::mem::size_of::<Device>() as u32) != 0 }
}

// RIDEV_INPUTSINK deliberately delivers input even when another window is
// foreground. Do not reject that input merely because the launcher/overlay is
// the foreground window; instead accept it only while the pointer is over a
// window belonging to the game process.
fn cursor_over_game() -> bool {
    unsafe {
        let mut point = Point::default();
        if GetCursorPos(&mut point) == 0 {
            return false;
        }
        let under_pointer = WindowFromPoint(point);
        if under_pointer.is_null() {
            return false;
        }
        // GA_ROOT = 2: normalize child-window hits to the owning top-level window.
        let root = GetAncestor(under_pointer, 2);
        let window = if root.is_null() { under_pointer } else { root };
        let mut process_id = 0;
        GetWindowThreadProcessId(window, &mut process_id) != 0
            && process_id == GetCurrentProcessId()
    }
}

type WindowProc = unsafe extern "system" fn(*mut c_void, u32, usize, isize) -> isize;

/// Receive WM_INPUT in the target window procedure itself. This avoids relying
/// on the STATIC control's default message handling to forward the raw event.
unsafe extern "system" fn raw_window_proc(
    window: *mut c_void,
    message: u32,
    w_param: usize,
    l_param: isize,
) -> isize {
    if message == WM_INPUT {
        read(l_param as *mut c_void);
    }
    let previous = PREVIOUS_WNDPROC.load(Ordering::Relaxed);
    if previous != 0 {
        let previous_proc: WindowProc = unsafe { core::mem::transmute(previous) };
        unsafe { CallWindowProcW(Some(previous_proc), window, message, w_param, l_param) }
    } else {
        unsafe { DefWindowProcW(window, message, w_param, l_param) }
    }
}

fn read(handle: *mut c_void) {
    RAW_MESSAGES.fetch_add(1, Ordering::Relaxed);
    let mut input: Input = unsafe { core::mem::zeroed() };
    let mut size = core::mem::size_of::<Input>() as u32;
    let copied = unsafe {
        GetRawInputData(
            handle, RID_INPUT, (&mut input as *mut Input).cast(), &mut size,
            core::mem::size_of::<Header>() as u32,
        )
    };
    if copied == u32::MAX || copied < core::mem::size_of::<Input>() as u32 {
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
    if !cursor_over_game() {
        RAW_OUTSIDE_GAME.fetch_add(1, Ordering::Relaxed);
        return;
    }
    RAW_ACCEPTED.fetch_add(1, Ordering::Relaxed);
    DELTA_X.fetch_add(input.mouse.x, Ordering::Relaxed);
    DELTA_Y.fetch_add(input.mouse.y, Ordering::Relaxed);
}

fn listen(ready: mpsc::Sender<bool>) {
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let null = core::ptr::null_mut();
    let window = unsafe {
        CreateWindowExW(
            0, class.as_ptr(), core::ptr::null(), 0, 0, 0, 0, 0,
            HWND_MESSAGE as *mut c_void, null, null, null,
        )
    };
    if window.is_null() {
        let _ = ready.send(false);
        return;
    }
    // Subclass the hidden target so WM_INPUT is handled by Scarlett's own
    // window procedure before the original STATIC procedure performs cleanup.
    let previous_proc = unsafe {
        SetWindowLongPtrW(window, GWLP_WNDPROC, raw_window_proc as *const () as isize)
    };
    if previous_proc == 0 {
        unsafe { DestroyWindow(window) };
        let _ = ready.send(false);
        return;
    }
    PREVIOUS_WNDPROC.store(previous_proc, Ordering::Relaxed);

    let previous = previous_mouse_registration();
    let ours = Device { usage_page: USAGE_PAGE_GENERIC, usage: USAGE_MOUSE, flags: RIDEV_INPUTSINK, target: window };
    if !register(&ours) {
        let previous_proc = PREVIOUS_WNDPROC.swap(0, Ordering::Relaxed);
        if previous_proc != 0 {
            unsafe { SetWindowLongPtrW(window, GWLP_WNDPROC, previous_proc) };
        }
        unsafe { DestroyWindow(window) };
        let _ = ready.send(false);
        return;
    }
    THREAD_ID.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
    let mut message: Message = unsafe { core::mem::zeroed() };
    // Creating the window gave this thread a message queue, so WM_QUIT can arrive.
    let _ = ready.send(true);
    while unsafe { GetMessageW(&mut message, null, 0, 0) } > 0 {
        unsafe { DispatchMessageW(&message) };
    }
    register(&previous.unwrap_or(Device {
        usage_page: USAGE_PAGE_GENERIC, usage: USAGE_MOUSE, flags: RIDEV_REMOVE, target: null,
    }));
    let previous_proc = PREVIOUS_WNDPROC.swap(0, Ordering::Relaxed);
    if previous_proc != 0 {
        unsafe { SetWindowLongPtrW(window, GWLP_WNDPROC, previous_proc) };
    }
    unsafe { DestroyWindow(window) };
}
