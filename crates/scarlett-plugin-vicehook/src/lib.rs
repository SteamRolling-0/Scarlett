//! Initial detached-camera implementation for the ViceHook host.
//! All native calls are made on ViceHook's game script fiber.

use core::ffi::c_void;
use scarlett_camera::{translate_local, MoveInput};
use scarlett_core::{CameraPose, EulerAngles, Vec3};
use std::sync::{atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU32, Ordering}, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;
use vicehook::natives::{CAM, ENTITY, PAD, PED, PLAYER, STREAMING};
use vicehook::{sys, Entity, HMODULE, Vector3};

const VK_SHIFT: u32 = 0x10;
const VK_CONTROL: u32 = 0x11;
const VK_SPACE: u32 = 0x20;
const VK_LEFT: u32 = 0x25;
const VK_UP: u32 = 0x26;
const VK_RIGHT: u32 = 0x27;
const VK_DOWN: u32 = 0x28;
const VK_A: u32 = 0x41;
const VK_C: u32 = 0x43;
const VK_D: u32 = 0x44;
const VK_E: u32 = 0x45;
const VK_Q: u32 = 0x51;
const VK_S: u32 = 0x53;
const VK_W: u32 = 0x57;
const VK_Z: u32 = 0x5A;
const VK_NUMPAD_DECIMAL: u32 = 0x6E;
const VK_DELETE: u32 = 0x2E;
const NUMPAD_DELETE_SCAN_CODE: u8 = 0x53;
const ROT_ORDER_ZYX: i32 = 2;
const BASE_SPEED: f32 = 14.0;
const BOOST_MULTIPLIER: f32 = 3.0;
const LOOK_SPEED_DEGREES: f32 = 20.0;
const MOUSE_LOOK_RADIANS_PER_PIXEL: f32 = 0.0010;
const MAX_MOUSE_DELTA_PIXELS: f32 = 80.0;
const VH_BLOCK_KEYBOARD: u32 = 1;
const VH_BLOCK_PAD_NAV: u32 = 2;
const VH_BLOCK_MOUSE: u32 = 4;
const VH_BLOCK_MOUSE_POINTER: u32 = 8;
const VH_BLOCK_FREECAM: u32 = VH_BLOCK_KEYBOARD | VH_BLOCK_PAD_NAV | VH_BLOCK_MOUSE_POINTER;
const WH_MOUSE_LL: i32 = 14;
const HC_ACTION: i32 = 0;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MBUTTONUP: u32 = 0x0208;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_XBUTTONDOWN: u32 = 0x020B;
const WM_XBUTTONUP: u32 = 0x020C;
const WM_MOUSEHWHEEL: u32 = 0x020E;
const WM_QUIT: u32 = 0x0012;
const PM_NOREMOVE: u32 = 0;
const LLMHF_INJECTED: u32 = 1;
const HASH_SET_HUD_ENABLED: u64 = 0xE51744387071BD00;
const HASH_SET_SHOW_MINIMAP_OVERRIDE: u64 = 0xA1EA197B49682366;
const HASH_SET_PLAYER_CONTROL: u64 = 0xD9EE36D7A7D55161;
const GAMEPLAY_CONTROL_NAMES: [&str; 26] = [
    "INPUT_MOVE_LR", "INPUT_MOVE_UD", "INPUT_MOVE_UP_ONLY", "INPUT_MOVE_DOWN_ONLY",
    "INPUT_MOVE_LEFT_ONLY", "INPUT_MOVE_RIGHT_ONLY", "INPUT_SPRINT", "INPUT_JUMP",
    "INPUT_DUCK", "INPUT_ENTER", "INPUT_VEH_EXIT", "INPUT_ATTACK", "INPUT_AIM",
    "INPUT_RELOAD", "INPUT_MELEE_ATTACK_LIGHT", "INPUT_MELEE_ATTACK_HEAVY",
    "INPUT_COVER", "INPUT_CONTEXT", "INPUT_VEH_ACCELERATE", "INPUT_VEH_BRAKE",
    "INPUT_VEH_MOVE_LR", "INPUT_VEH_MOVE_UD", "INPUT_VEH_HANDBRAKE", "INPUT_VEH_HORN",
    "INPUT_VEH_ATTACK", "INPUT_VEH_AIM",
];
const ROLL_SPEED_DEGREES: f32 = 55.0;
const FOV_SPEED_DEGREES: f32 = 35.0;



#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WinRect { left:i32, top:i32, right:i32, bottom:i32 }
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WinPoint { x:i32, y:i32 }
#[repr(C)]
#[derive(Clone, Copy)]
struct WinCursorInfo { size:u32, flags:u32, cursor:*mut c_void, position:WinPoint }
#[repr(C)]
struct LowLevelMouseData { point:WinPoint, mouse_data:u32, flags:u32, time:u32, extra_info:usize }
#[repr(C)]
struct WinMessage { hwnd:*mut c_void, message:u32, w_param:usize, l_param:isize, time:u32, point:WinPoint, private:u32 }
type LowLevelMouseProc = unsafe extern "system" fn(i32, usize, isize) -> isize;

#[allow(non_snake_case)]
#[link(name="kernel32")]
extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
}

#[allow(non_snake_case)]
#[link(name="user32")]
extern "system" {
    fn GetForegroundWindow() -> *mut c_void;
    fn GetWindowThreadProcessId(window:*mut c_void, process_id:*mut u32) -> u32;
    fn GetCursorPos(point:*mut WinPoint) -> i32;
    fn GetClipCursor(rect:*mut WinRect) -> i32;
    fn GetCursorInfo(info:*mut WinCursorInfo) -> i32;
    fn SetWindowsHookExW(hook_id:i32, proc:Option<LowLevelMouseProc>, module:*mut c_void, thread_id:u32) -> *mut c_void;
    fn CallNextHookEx(hook:*mut c_void, code:i32, w_param:usize, l_param:isize) -> isize;
    fn UnhookWindowsHookEx(hook:*mut c_void) -> i32;
    fn PeekMessageW(message:*mut WinMessage, window:*mut c_void, min:u32, max:u32, remove:u32) -> i32;
    fn GetMessageW(message:*mut WinMessage, window:*mut c_void, min:u32, max:u32) -> i32;
    fn TranslateMessage(message:*const WinMessage) -> i32;
    fn DispatchMessageW(message:*const WinMessage) -> isize;
    fn PostThreadMessageW(thread_id:u32, message:u32, w_param:usize, l_param:isize) -> i32;
}

static PLUGIN_MODULE: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static MOUSE_CAPTURE_ACTIVE: AtomicBool = AtomicBool::new(false);
static MOUSE_HOOK_READY: AtomicBool = AtomicBool::new(false);
static MOUSE_HOOK_THREAD_ID: AtomicU32 = AtomicU32::new(0);
static MOUSE_DELTA_X: AtomicI32 = AtomicI32::new(0);
static MOUSE_DELTA_Y: AtomicI32 = AtomicI32::new(0);
static MOUSE_LAST_X: AtomicI32 = AtomicI32::new(0);
static MOUSE_LAST_Y: AtomicI32 = AtomicI32::new(0);
static MOUSE_LAST_VALID: AtomicBool = AtomicBool::new(false);
static MOUSE_LAST_PINNED: AtomicBool = AtomicBool::new(false);
static MOUSE_CURSOR_PINNED: AtomicBool = AtomicBool::new(false);
// Window/process and cursor state is refreshed once per game tick. The low-level
// hook callback uses only cached state and atomics; it does not call Win32 APIs.
static MOUSE_GAME_FOREGROUND: AtomicBool = AtomicBool::new(false);
static MOUSE_CURSOR_HELD: AtomicBool = AtomicBool::new(false);
static MOUSE_CURSOR_CENTER_X: AtomicI32 = AtomicI32::new(0);
static MOUSE_CURSOR_CENTER_Y: AtomicI32 = AtomicI32::new(0);
static MOUSE_CURSOR_CENTER_VALID: AtomicBool = AtomicBool::new(false);
static MOUSE_HOOK_THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static NUMPAD_DELETE_PRESSED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
struct CameraState {
    handle: i32,
    player: Entity,
    pose: CameraPose,
    fov_degrees: f32,
    previous_position: Vec3,
}

static CAMERA_STATE: Mutex<Option<CameraState>> = Mutex::new(None);

fn lock_state() -> std::sync::MutexGuard<'static, Option<CameraState>> {
    CAMERA_STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn game_vector(position: Vec3) -> Vector3 {
    Vector3::new(position.x, position.y, position.z)
}

fn world_vector(vector: Vector3) -> Vec3 {
    Vec3 { x: vector.x, y: vector.y, z: vector.z }
}

fn joaat(value: &str) -> u32 {
    let mut hash = 0u32;
    for byte in value.bytes() {
        hash = hash.wrapping_add(byte.to_ascii_lowercase() as u32);
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash.wrapping_add(hash << 15)
}

fn invoke_bool_native(hash: u64, value: bool) {
    unsafe {
        sys::nativeInit(hash);
        sys::nativePush64(u64::from(value));
        let _ = sys::nativeCall();
    }
}

fn set_player_control_enabled(enabled: bool) {
    unsafe {
        sys::nativeInit(HASH_SET_PLAYER_CONTROL);
        sys::nativePush64(PLAYER::GET_PLAYER_INDEX() as u32 as u64);
        sys::nativePush64(u64::from(enabled));
        sys::nativePush64(0);
        let _ = sys::nativeCall();
    }
}

fn set_game_hud_visible(visible: bool) {
    invoke_bool_native(HASH_SET_HUD_ENABLED, visible);
    invoke_bool_native(HASH_SET_SHOW_MINIMAP_OVERRIDE, visible);
}

fn key_axis(positive: u32, negative: u32) -> f32 {
    let positive_value = if vicehook::key_down(positive) { 1.0 } else { 0.0 };
    let negative_value = if vicehook::key_down(negative) { 1.0 } else { 0.0 };
    positive_value - negative_value
}


fn cursor_is_hidden() -> bool {
    unsafe {
        let mut info = WinCursorInfo {
            size: core::mem::size_of::<WinCursorInfo>() as u32,
            flags: 0,
            cursor: core::ptr::null_mut(),
            position: WinPoint::default(),
        };
        GetCursorInfo(&mut info) != 0 && info.flags & 1 == 0
    }
}

// Called on the game script fiber, not from the low-level hook callback. Keeping
// the Win32 queries out of the callback avoids hook timeouts and input hitching.
fn refresh_mouse_context() {
    unsafe {
        let window = GetForegroundWindow();
        let mut process_id = 0;
        let has_game_focus = !window.is_null()
            && GetWindowThreadProcessId(window, &mut process_id) != 0
            && process_id != 0
            && process_id == GetCurrentProcessId();

        MOUSE_GAME_FOREGROUND.store(has_game_focus, Ordering::Release);
        if !has_game_focus {
            MOUSE_LAST_VALID.store(false, Ordering::Relaxed);
            MOUSE_CURSOR_CENTER_VALID.store(false, Ordering::Release);
            return;
        }

        let mut clip = WinRect::default();
        let pinned = GetClipCursor(&mut clip) != 0
            && clip.right - clip.left <= 4
            && clip.bottom - clip.top <= 4;
        let held = pinned || cursor_is_hidden();
        let was_held = MOUSE_LAST_PINNED.swap(held, Ordering::Relaxed);
        MOUSE_CURSOR_PINNED.store(pinned, Ordering::Release);
        MOUSE_CURSOR_HELD.store(held, Ordering::Release);
        if was_held != held {
            MOUSE_LAST_VALID.store(false, Ordering::Relaxed);
        }

        if pinned {
            let mut cursor = WinPoint::default();
            if GetCursorPos(&mut cursor) != 0 {
                MOUSE_CURSOR_CENTER_X.store(cursor.x, Ordering::Relaxed);
                MOUSE_CURSOR_CENTER_Y.store(cursor.y, Ordering::Relaxed);
                MOUSE_CURSOR_CENTER_VALID.store(true, Ordering::Release);
            } else {
                MOUSE_CURSOR_CENTER_VALID.store(false, Ordering::Release);
            }
        } else {
            MOUSE_CURSOR_CENTER_VALID.store(false, Ordering::Relaxed);
        }
    }
}

fn add_mouse_delta(dx: i32, dy: i32) {
    // Bound the accumulator as well as the per-frame read. A stalled game tick
    // must not overflow the counters or produce a huge camera jump on resume.
    let _ = MOUSE_DELTA_X.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
        Some(value.saturating_add(dx).clamp(-4096, 4096))
    });
    let _ = MOUSE_DELTA_Y.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
        Some(value.saturating_add(dy).clamp(-4096, 4096))
    });
}

fn is_mouse_button_or_wheel(message: u32) -> bool {
    matches!(
        message,
        WM_LBUTTONDOWN | WM_LBUTTONUP
            | WM_RBUTTONDOWN | WM_RBUTTONUP
            | WM_MBUTTONDOWN | WM_MBUTTONUP
            | WM_MOUSEWHEEL | WM_MOUSEHWHEEL
            | WM_XBUTTONDOWN | WM_XBUTTONUP
    )
}

unsafe extern "system" fn mouse_hook_proc(code: i32, w_param: usize, l_param: isize) -> isize {
    if code >= HC_ACTION && MOUSE_CAPTURE_ACTIVE.load(Ordering::Acquire)
        && MOUSE_GAME_FOREGROUND.load(Ordering::Acquire)
    {
        let message = w_param as u32;
        if message == WM_MOUSEMOVE {
            let event = unsafe { &*(l_param as *const LowLevelMouseData) };

            if MOUSE_CURSOR_PINNED.load(Ordering::Acquire) {
                // A pinned cursor stays at a fixed lock point, so each host
                // event is a relative offset from that point.
                if MOUSE_CURSOR_CENTER_VALID.load(Ordering::Acquire) {
                    let dx = event.point.x - MOUSE_CURSOR_CENTER_X.load(Ordering::Relaxed);
                    let dy = event.point.y - MOUSE_CURSOR_CENTER_Y.load(Ordering::Relaxed);
                    add_mouse_delta(dx, dy);
                }
            } else if MOUSE_CURSOR_HELD.load(Ordering::Acquire)
                || event.flags & LLMHF_INJECTED == 0
            {
                // Hidden-but-unpinned hosts may inject actual mouse events. Use
                // consecutive points in that mode; only ignore injected events
                // when the cursor is visible and unpinned (likely a warp).
                let had_previous = MOUSE_LAST_VALID.swap(true, Ordering::Relaxed);
                let old_x = MOUSE_LAST_X.swap(event.point.x, Ordering::Relaxed);
                let old_y = MOUSE_LAST_Y.swap(event.point.y, Ordering::Relaxed);
                if had_previous {
                    add_mouse_delta(event.point.x - old_x, event.point.y - old_y);
                }
            }

            return 1; // mouse motion belongs exclusively to the detached camera
        }

        if is_mouse_button_or_wheel(message) {
            return 1; // eat clicks and wheel before they can reach gameplay
        }
    }

    unsafe { CallNextHookEx(core::ptr::null_mut(), code, w_param, l_param) }
}

fn mouse_hook_thread_main() {
    unsafe {
        let mut message = WinMessage {
            hwnd:core::ptr::null_mut(), message:0, w_param:0, l_param:0,
            time:0, point:WinPoint::default(), private:0,
        };
        PeekMessageW(&mut message, core::ptr::null_mut(), 0, 0, PM_NOREMOVE);
        MOUSE_HOOK_THREAD_ID.store(GetCurrentThreadId(), Ordering::Relaxed);
        let hook = SetWindowsHookExW(
            WH_MOUSE_LL, Some(mouse_hook_proc), PLUGIN_MODULE.load(Ordering::Relaxed), 0
        );
        if hook.is_null() {
            MOUSE_HOOK_THREAD_ID.store(0, Ordering::Relaxed);
            vicehook::log("SCARLETT: could not install the mouse input hook");
            return;
        }
        MOUSE_HOOK_READY.store(true, Ordering::Relaxed);
        vicehook::log("SCARLETT: relative mouse hook ready");
        while GetMessageW(&mut message, core::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        MOUSE_HOOK_READY.store(false, Ordering::Relaxed);
        MOUSE_CAPTURE_ACTIVE.store(false, Ordering::Relaxed);
        UnhookWindowsHookEx(hook);
        MOUSE_HOOK_THREAD_ID.store(0, Ordering::Relaxed);
    }
}

fn start_mouse_hook() {
    let mut slot = MOUSE_HOOK_THREAD.lock().unwrap_or_else(|p| p.into_inner());
    if slot.is_some() { return; }
    match thread::Builder::new().name("ScarlettMouseHook".to_string()).spawn(mouse_hook_thread_main) {
        Ok(handle) => *slot = Some(handle),
        Err(_) => vicehook::log("SCARLETT: failed to start the mouse input thread"),
    }
}

fn stop_mouse_hook() {
    MOUSE_CAPTURE_ACTIVE.store(false, Ordering::Release);
    MOUSE_GAME_FOREGROUND.store(false, Ordering::Release);
    MOUSE_CURSOR_HELD.store(false, Ordering::Relaxed);
    MOUSE_CURSOR_PINNED.store(false, Ordering::Relaxed);
    MOUSE_CURSOR_CENTER_VALID.store(false, Ordering::Relaxed);
    let id = MOUSE_HOOK_THREAD_ID.load(Ordering::Relaxed);
    if id != 0 { unsafe { PostThreadMessageW(id, WM_QUIT, 0, 0) }; }
    let handle = MOUSE_HOOK_THREAD.lock().unwrap_or_else(|p| p.into_inner()).take();
    if let Some(handle) = handle { let _ = handle.join(); }
    MOUSE_HOOK_READY.store(false, Ordering::Relaxed);
}

fn reset_mouse_input_baseline() {
    MOUSE_DELTA_X.store(0, Ordering::Relaxed);
    MOUSE_DELTA_Y.store(0, Ordering::Relaxed);
    MOUSE_LAST_VALID.store(false, Ordering::Relaxed);
    refresh_mouse_context();

    if !MOUSE_CURSOR_HELD.load(Ordering::Relaxed) {
        let mut cursor = WinPoint::default();
        if unsafe { GetCursorPos(&mut cursor) } != 0 {
            MOUSE_LAST_X.store(cursor.x, Ordering::Relaxed);
            MOUSE_LAST_Y.store(cursor.y, Ordering::Relaxed);
            MOUSE_LAST_VALID.store(true, Ordering::Relaxed);
        }
    }
}

fn mouse_pixels_to_radians(dx:f32, dy:f32) -> (f32, f32) {
    let dx = if dx.is_finite() { dx.clamp(-MAX_MOUSE_DELTA_PIXELS, MAX_MOUSE_DELTA_PIXELS) } else { 0.0 };
    let dy = if dy.is_finite() { dy.clamp(-MAX_MOUSE_DELTA_PIXELS, MAX_MOUSE_DELTA_PIXELS) } else { 0.0 };
    (dx * MOUSE_LOOK_RADIANS_PER_PIXEL, dy * MOUSE_LOOK_RADIANS_PER_PIXEL)
}

fn read_mouse_delta() -> (f32, f32) {
    let dx = MOUSE_DELTA_X.swap(0, Ordering::Relaxed) as f32;
    let dy = MOUSE_DELTA_Y.swap(0, Ordering::Relaxed) as f32;
    mouse_pixels_to_radians(dx, dy)
}

fn apply_mouse_look(orientation: &mut EulerAngles, yaw_delta: f32, pitch_delta: f32) {
    if yaw_delta.is_finite() {
        orientation.yaw -= yaw_delta;
    }
    if pitch_delta.is_finite() {
        orientation.pitch -= pitch_delta;
    }
}

fn cleanup(state: &mut Option<CameraState>) {
    MOUSE_CAPTURE_ACTIVE.store(false, Ordering::Release);
    MOUSE_GAME_FOREGROUND.store(false, Ordering::Release);
    MOUSE_CURSOR_HELD.store(false, Ordering::Relaxed);
    MOUSE_CURSOR_CENTER_VALID.store(false, Ordering::Relaxed);
    reset_mouse_input_baseline();
    let Some(camera) = state.take() else {
        return;
    };

    set_player_control_enabled(true);
    set_game_hud_visible(true);

    CAM::RENDER_SCRIPT_CAMS(false, true, 250, true, false, 0);
    if CAM::DOES_CAM_EXIST(camera.handle) {
        CAM::SET_CAM_ACTIVE(camera.handle, false);
        CAM::DESTROY_CAM(camera.handle, false);
    }
    STREAMING::CLEAR_FOCUS();

    if camera.player.valid() && ENTITY::DOES_ENTITY_EXIST(camera.player) {
        PLAYER::DISABLE_PLAYER_FIRING(PLAYER::GET_PLAYER_INDEX() as u64, false);
        ENTITY::FREEZE_ENTITY_POSITION(camera.player, false);
    }
}

fn enable_freecam(state: &mut Option<CameraState>) {
    if !CAM::IS_GAMEPLAY_CAM_RENDERING() {
        vicehook::notify("SCARLETT: gameplay camera is not available");
        return;
    }

    let player = PLAYER::PLAYER_PED_ID();
    if !player.valid() || !ENTITY::DOES_ENTITY_EXIST(player) {
        vicehook::notify("SCARLETT: player is not available");
        return;
    }
    if PED::IS_PED_IN_ANY_VEHICLE(player, false, false, false) {
        vicehook::notify("SCARLETT: exit your vehicle before enabling freecam");
        return;
    }

    let position = CAM::GET_GAMEPLAY_CAM_COORD();
    // The GTA VI camera native catalogue and ViceHook's own code use degrees
    // for camera Euler angles. Keep native values unchanged at the ABI.
    let rotation_degrees = CAM::GET_GAMEPLAY_CAM_ROT(ROT_ORDER_ZYX);
    let fov_degrees = CAM::GET_GAMEPLAY_CAM_FOV();
    if !fov_degrees.is_finite() || !(1.0..=179.0).contains(&fov_degrees) {
        vicehook::notify("SCARLETT: invalid gameplay camera FOV");
        return;
    }

    let camera = CAM::CREATE_CAMERA_WITH_PARAMS(
        joaat("DEFAULT_SCRIPTED_CAMERA"),
        position,
        rotation_degrees,
        fov_degrees,
        true,
        ROT_ORDER_ZYX,
    );
    if camera <= 0 || !CAM::DOES_CAM_EXIST(camera) {
        vicehook::notify("SCARLETT: scripted camera creation failed");
        return;
    }

    let pitch = rotation_degrees.x.to_radians();
    let roll = rotation_degrees.y.to_radians();
    let yaw = rotation_degrees.z.to_radians();
    let world_position = world_vector(position);
    let pose = CameraPose {
        position: world_position,
        orientation: EulerAngles { yaw, pitch, roll },
        vertical_fov_radians: fov_degrees.to_radians(),
    };

    CAM::SET_CAM_ACTIVE(camera, true);
    CAM::RENDER_SCRIPT_CAMS(true, true, 250, true, false, 0);
    ENTITY::FREEZE_ENTITY_POSITION(player, true);
    STREAMING::SET_FOCUS_POS_AND_VEL(position, Vector3::new(0.0, 0.0, 0.0));

    reset_mouse_input_baseline();
    MOUSE_CAPTURE_ACTIVE.store(MOUSE_HOOK_READY.load(Ordering::Acquire), Ordering::Release);

    *state = Some(CameraState {
        handle: camera,
        player,
        pose,
        fov_degrees,
        previous_position: world_position,
    });

    set_game_hud_visible(false);
    set_player_control_enabled(false);

    // Block input on the same tick as activation; do not leave a one-frame
    // window in which the equipped weapon or player controls can react.
    block_game_controls();

    vicehook::log("SCARLETT: detached camera enabled");
    if !MOUSE_HOOK_READY.load(Ordering::Relaxed) {
        vicehook::notify("SCARLETT: mouse hook unavailable; check ViceHook.log");
    }
    vicehook::notify("SCARLETT freecam enabled — Num Delete to exit");
}

fn block_game_controls() {
    unsafe { sys::blockGameInput(VH_BLOCK_FREECAM | VH_BLOCK_MOUSE) };

    // GTA VI DISABLE_CONTROL_ACTION expects hashed control names, not indices.
    for name in GAMEPLAY_CONTROL_NAMES {
        PAD::DISABLE_CONTROL_ACTION(0, joaat(name), true);
    }

    set_player_control_enabled(false);
    PLAYER::DISABLE_PLAYER_FIRING(PLAYER::GET_PLAYER_INDEX() as u64, true);
}

unsafe extern "C" fn scarlett_key_handler(
    vk:u32, repeats:u16, scan_code:u8, is_extended:i32, is_with_alt:i32,
    was_down_before:i32, is_up_now:i32,
) {
    unsafe { vicehook::on_key(vk, repeats, scan_code, is_extended, is_with_alt, was_down_before, is_up_now); }

    // Keypad Decimal has VK_DECIMAL with NumLock on, and VK_DELETE with
    // the non-extended keypad scan code when NumLock is off.
    let num_delete = vk == VK_NUMPAD_DECIMAL
        || (vk == VK_DELETE && scan_code == NUMPAD_DELETE_SCAN_CODE && is_extended == 0);
    if num_delete && is_up_now == 0 && was_down_before == 0 {
        NUMPAD_DELETE_PRESSED.store(true, Ordering::Relaxed);
    }
}
fn numpad_delete_pressed() -> bool {
    NUMPAD_DELETE_PRESSED.swap(false, Ordering::Relaxed)
}

fn update_freecam(state: &mut Option<CameraState>, delta_seconds: f32) {
    if state.is_none() {
        if numpad_delete_pressed() {
            enable_freecam(state);
        }
        return;
    }

    let toggle_off = numpad_delete_pressed();

    let Some(snapshot) = *state else {
        return;
    };
    if !CAM::DOES_CAM_EXIST(snapshot.handle)
        || !snapshot.player.valid()
        || !ENTITY::DOES_ENTITY_EXIST(snapshot.player)
    {
        cleanup(state);
        vicehook::notify("SCARLETT: camera or player was lost; restored");
        return;
    }

    refresh_mouse_context();
    block_game_controls();

    if toggle_off {
        cleanup(state);
        vicehook::notify("SCARLETT freecam disabled");
        return;
    }

    let Some(camera) = state.as_mut() else {
        return;
    };

    let mouse_delta = read_mouse_delta();

    let look_step = LOOK_SPEED_DEGREES.to_radians() * delta_seconds;
    if vicehook::key_down(VK_UP) {
        camera.pose.orientation.pitch += look_step;
    }
    if vicehook::key_down(VK_DOWN) {
        camera.pose.orientation.pitch -= look_step;
    }
    if vicehook::key_down(VK_LEFT) {
        camera.pose.orientation.yaw += look_step;
    }
    if vicehook::key_down(VK_RIGHT) {
        camera.pose.orientation.yaw -= look_step;
    }

    apply_mouse_look(&mut camera.pose.orientation, mouse_delta.0, mouse_delta.1);

    let roll_step = ROLL_SPEED_DEGREES.to_radians() * delta_seconds;
    if vicehook::key_down(VK_Q) {
        camera.pose.orientation.roll -= roll_step;
    }
    if vicehook::key_down(VK_E) {
        camera.pose.orientation.roll += roll_step;
    }

    let max_pitch = 89.0f32.to_radians();
    camera.pose.orientation.pitch = camera.pose.orientation.pitch.clamp(-max_pitch, max_pitch);
    camera.pose.orientation.yaw = camera.pose.orientation.yaw.rem_euclid(std::f32::consts::TAU);
    camera.pose.orientation.roll = camera.pose.orientation.roll.clamp(-1.48, 1.48);

    let input = MoveInput {
        forward: key_axis(VK_W, VK_S),
        right: key_axis(VK_D, VK_A),
        up: key_axis(VK_SPACE, VK_CONTROL),
    };
    let speed = BASE_SPEED
        * if vicehook::key_down(VK_SHIFT) { BOOST_MULTIPLIER } else { 1.0 };
    translate_local(&mut camera.pose, input, speed, delta_seconds);

    let fov_step = FOV_SPEED_DEGREES * delta_seconds;
    if vicehook::key_down(VK_Z) {
        camera.fov_degrees = (camera.fov_degrees - fov_step).clamp(15.0, 115.0);
    }
    if vicehook::key_down(VK_C) {
        camera.fov_degrees = (camera.fov_degrees + fov_step).clamp(15.0, 115.0);
    }
    camera.pose.vertical_fov_radians = camera.fov_degrees.to_radians();

    let position = camera.pose.position;
    let velocity = if delta_seconds > 0.0 {
        Vec3 {
            x: (position.x - camera.previous_position.x) / delta_seconds,
            y: (position.y - camera.previous_position.y) / delta_seconds,
            z: (position.z - camera.previous_position.z) / delta_seconds,
        }
    } else {
        Vec3 { x: 0.0, y: 0.0, z: 0.0 }
    };
    camera.previous_position = position;

    let rotation = Vector3::new(
        camera.pose.orientation.pitch.to_degrees(),
        camera.pose.orientation.roll.to_degrees(),
        camera.pose.orientation.yaw.to_degrees(),
    );
    let position = game_vector(position);
    CAM::SET_CAM_COORD(camera.handle, position, false);
    CAM::SET_CAM_ROT(camera.handle, rotation, ROT_ORDER_ZYX, false);
    CAM::SET_CAM_FOV(camera.handle, camera.fov_degrees);
    STREAMING::SET_FOCUS_POS_AND_VEL(position, game_vector(velocity));
}

fn run_camera_loop() {
    vicehook::log("SCARLETT: Rust freecam adapter loaded");
    start_mouse_hook();
    vicehook::notify("SCARLETT ready — press Num Delete for freecam");

    let mut previous_frame = Instant::now();
    loop {
        let now = Instant::now();
        let delta_seconds = previous_frame.elapsed().as_secs_f32().clamp(0.001, 0.05);
        previous_frame = now;

        update_freecam(&mut lock_state(), delta_seconds);
        vicehook::wait(0);
    }
}

fn main() {
    if std::panic::catch_unwind(run_camera_loop).is_err() {
        cleanup(&mut lock_state());
        stop_mouse_hook();
        vicehook::log("SCARLETT: freecam loop panicked; camera and mouse hook restored");
    }
}

unsafe extern "C" fn script_entry() {
    vicehook::run_script(main);
}

unsafe extern "C" fn on_unload() {
    cleanup(&mut lock_state());
    stop_mouse_hook();
    vicehook::log("SCARLETT: camera and mouse hook stopped before plugin reload");
}

/// # Safety
/// Called by the Windows loader. ViceHook's registration functions must be available
/// and the supplied module handle must be the loaded SCARLETT plugin module.
#[allow(non_snake_case)]
#[no_mangle]
pub unsafe extern "system" fn DllMain(
    module: HMODULE,
    reason: u32,
    _: *mut core::ffi::c_void,
) -> i32 {
    match reason {
        1 => unsafe {
            PLUGIN_MODULE.store(module, Ordering::Relaxed);
            sys::scriptRegister(module, Some(script_entry));
            sys::keyboardHandlerRegister(Some(scarlett_key_handler));
            sys::unloadHandlerRegister(module, Some(on_unload));
        },
        0 => unsafe {
            sys::keyboardHandlerUnregister(Some(scarlett_key_handler));
            sys::scriptUnregister(module);
        },
        _ => {}
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zero_mouse_delta_produces_no_rotation() {
        assert_eq!(mouse_pixels_to_radians(0.0, 0.0), (0.0, 0.0));
    }
    #[test]
    fn mouse_pixels_convert_to_camera_radians() {
        let d=mouse_pixels_to_radians(10.0,5.0);
        assert!((d.0-0.01).abs()<1e-6);
        assert!((d.1-0.005).abs()<1e-6);
    }
    #[test]
    fn mouse_delta_spikes_are_clamped() {
        let d=mouse_pixels_to_radians(500.0,-500.0);
        assert!((d.0-MAX_MOUSE_DELTA_PIXELS*MOUSE_LOOK_RADIANS_PER_PIXEL).abs()<1e-6);
        assert!((d.1+MAX_MOUSE_DELTA_PIXELS*MOUSE_LOOK_RADIANS_PER_PIXEL).abs()<1e-6);
    }
    #[test]
    fn freecam_blocks_keyboard_mouse_pointer_and_pad_navigation() {
        assert_eq!(VH_BLOCK_FREECAM, VH_BLOCK_KEYBOARD | VH_BLOCK_PAD_NAV | VH_BLOCK_MOUSE_POINTER);
        assert_eq!(VH_BLOCK_FREECAM, 11);
    }
    #[test]
    fn gameplay_controls_use_hashed_names() {
        assert_eq!(GAMEPLAY_CONTROL_NAMES.len(), 26);
        assert!(GAMEPLAY_CONTROL_NAMES.contains(&"INPUT_ATTACK"));
        assert!(GAMEPLAY_CONTROL_NAMES.contains(&"INPUT_AIM"));
        assert!(GAMEPLAY_CONTROL_NAMES.contains(&"INPUT_MOVE_LR"));
        assert_ne!(joaat("INPUT_ATTACK"), joaat("INPUT_AIM"));
    }
    #[test]
    fn numpad_decimal_is_the_toggle_key() {
        assert_eq!(VK_NUMPAD_DECIMAL,0x6E);
        assert_eq!(NUMPAD_DELETE_SCAN_CODE,0x53);
    }
}
