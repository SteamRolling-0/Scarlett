//! Initial detached-camera implementation for the ViceHook host.
//! All native calls are made on ViceHook's game script fiber.

use core::ffi::c_void;
use scarlett_camera::{translate_local, MoveInput};
use scarlett_core::{CameraPose, EulerAngles, Vec3};
use std::sync::Mutex;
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
const VK_F7: u32 = 0x76;
const ROT_ORDER_ZYX: i32 = 2;
const BASE_SPEED: f32 = 14.0;
const BOOST_MULTIPLIER: f32 = 3.0;
const LOOK_SPEED_DEGREES: f32 = 20.0;
const MOUSE_LOOK_RADIANS_PER_PIXEL: f32 = 0.0010;
const MAX_MOUSE_DELTA_PIXELS: f32 = 80.0;
// VH_BLOCK_MOUSE_POINTER from ViceHook's SDK (bit 3). It blocks clicks/wheel
// and, on cursor-pinning layers, keeps mouse movement from the game camera.
const VH_BLOCK_MOUSE_POINTER: u32 = 8;
const GAMEPLAY_CONTROLS_TO_BLOCK: [u32; 23] = [
    1, 2, 14, 15, 16, 17, 24, 25, 37, 69, 70, 140, 141, 142, 143,
    157, 158, 159, 160, 161, 162, 163, 164,
];
const ROLL_SPEED_DEGREES: f32 = 55.0;
const FOV_SPEED_DEGREES: f32 = 35.0;
const CONTROL_KEYS: [u32; 15] = [
    VK_SHIFT, VK_CONTROL, VK_SPACE, VK_LEFT, VK_UP, VK_RIGHT, VK_DOWN, VK_A,
    VK_C, VK_D, VK_E, VK_Q, VK_S, VK_W, VK_Z,
];


#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WinRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WinPoint {
    x: i32,
    y: i32,
}

#[repr(C)]
struct WinCursorInfo {
    size: u32,
    flags: u32,
    cursor: *mut c_void,
    point: WinPoint,
}

#[repr(C)]
struct ViceHookMouse {
    size: u32,
    x: f32,
    y: f32,
    inside: i32,
    buttons: u32,
    wheel: i32,
}

const CURSOR_SHOWING: u32 = 0x0000_0001;

#[link(name = "user32")]
extern "system" {
    fn GetForegroundWindow() -> *mut c_void;
    fn GetClientRect(window: *mut c_void, rect: *mut WinRect) -> i32;
    fn GetClipCursor(rect: *mut WinRect) -> i32;
    fn GetCursorInfo(info: *mut WinCursorInfo) -> i32;
}

#[derive(Clone, Copy, Default)]
struct MouseLookState {
    last_x: f32,
    last_y: f32,
    has_last: bool,
    pointer_held: bool,
}

#[derive(Clone, Copy)]
struct CameraState {
    handle: i32,
    player: Entity,
    pose: CameraPose,
    fov_degrees: f32,
    previous_position: Vec3,
    mouse_look: MouseLookState,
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

fn key_axis(positive: u32, negative: u32) -> f32 {
    let positive_value = if vicehook::key_down(positive) { 1.0 } else { 0.0 };
    let negative_value = if vicehook::key_down(negative) { 1.0 } else { 0.0 };
    positive_value - negative_value
}


fn read_mouse_state() -> Option<ViceHookMouse> {
    let mut mouse = ViceHookMouse {
        size: core::mem::size_of::<ViceHookMouse>() as u32,
        x: 0.0,
        y: 0.0,
        inside: 0,
        buttons: 0,
        wheel: 0,
    };
    let ok = unsafe {
        sys::getMouseState((&mut mouse as *mut ViceHookMouse).cast::<c_void>())
    };
    (ok != 0).then_some(mouse)
}

fn mouse_window_size() -> Option<(f32, f32)> {
    unsafe {
        let window = GetForegroundWindow();
        if window.is_null() {
            return None;
        }
        let mut rect = WinRect::default();
        if GetClientRect(window, &mut rect) == 0 {
            return None;
        }
        let width = (rect.right - rect.left) as f32;
        let height = (rect.bottom - rect.top) as f32;
        (width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0)
            .then_some((width, height))
    }
}

fn mouse_cursor_is_held() -> bool {
    unsafe {
        let mut clip = WinRect::default();
        let pinned = GetClipCursor(&mut clip) != 0
            && clip.right - clip.left <= 4
            && clip.bottom - clip.top <= 4;

        let mut info = WinCursorInfo {
            size: core::mem::size_of::<WinCursorInfo>() as u32,
            flags: 0,
            cursor: core::ptr::null_mut(),
            point: WinPoint::default(),
        };
        let hidden = GetCursorInfo(&mut info) != 0 && info.flags & CURSOR_SHOWING == 0;
        pinned || hidden
    }
}

fn mouse_delta_from_positions(
    previous: (f32, f32),
    current: (f32, f32),
    width: f32,
    height: f32,
) -> (f32, f32) {
    let dx_pixels = (current.0 - previous.0) * width;
    let dy_pixels = (current.1 - previous.1) * height;
    let dx_pixels = if dx_pixels.is_finite() {
        dx_pixels.clamp(-MAX_MOUSE_DELTA_PIXELS, MAX_MOUSE_DELTA_PIXELS)
    } else {
        0.0
    };
    let dy_pixels = if dy_pixels.is_finite() {
        dy_pixels.clamp(-MAX_MOUSE_DELTA_PIXELS, MAX_MOUSE_DELTA_PIXELS)
    } else {
        0.0
    };
    (
        dx_pixels * MOUSE_LOOK_RADIANS_PER_PIXEL,
        dy_pixels * MOUSE_LOOK_RADIANS_PER_PIXEL,
    )
}

fn read_mouse_delta(look: &mut MouseLookState) -> (f32, f32) {
    let Some(mouse) = read_mouse_state() else {
        look.has_last = false;
        return (0.0, 0.0);
    };
    if mouse.inside == 0 || !mouse.x.is_finite() || !mouse.y.is_finite() {
        look.has_last = false;
        return (0.0, 0.0);
    }
    let Some((width, height)) = mouse_window_size() else {
        look.has_last = false;
        return (0.0, 0.0);
    };

    let pointer_held = mouse_cursor_is_held();
    if !look.has_last || look.pointer_held != pointer_held {
        look.last_x = mouse.x;
        look.last_y = mouse.y;
        look.pointer_held = pointer_held;
        look.has_last = true;
        return (0.0, 0.0);
    }

    let delta = mouse_delta_from_positions(
        (look.last_x, look.last_y),
        (mouse.x, mouse.y),
        width,
        height,
    );
    // Advance the baseline every tick. A stationary cursor therefore produces
    // exactly zero rotation instead of reapplying its offset from screen centre.
    look.last_x = mouse.x;
    look.last_y = mouse.y;
    delta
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
    let Some(camera) = state.take() else {
        return;
    };

    CAM::RENDER_SCRIPT_CAMS(false, true, 250, true, false, 0);
    if CAM::DOES_CAM_EXIST(camera.handle) {
        CAM::SET_CAM_ACTIVE(camera.handle, false);
        CAM::DESTROY_CAM(camera.handle, false);
    }
    STREAMING::CLEAR_FOCUS();

    if camera.player.valid() && ENTITY::DOES_ENTITY_EXIST(camera.player) {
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

    *state = Some(CameraState {
        handle: camera,
        player,
        pose,
        fov_degrees,
        previous_position: world_position,
        mouse_look: MouseLookState::default(),
    });

    vicehook::log("SCARLETT: detached camera enabled");
    vicehook::notify("SCARLETT freecam enabled — F7 to exit");
}

fn block_game_controls() {
    for key in CONTROL_KEYS.into_iter().chain([VK_F7]) {
        unsafe { sys::blockGameKey(key as i32) };
    }

    // Use the host-aware pointer mode: on cursor-pinning layers this also
    // blocks mouse movement from the game's camera while getMouseState tracks it.
    unsafe { sys::blockGameInput(VH_BLOCK_MOUSE_POINTER) };
    for control in GAMEPLAY_CONTROLS_TO_BLOCK {
        PAD::DISABLE_CONTROL_ACTION(0, control, true);
    }
}

fn update_freecam(state: &mut Option<CameraState>, delta_seconds: f32) {
    if state.is_none() {
        if vicehook::key_pressed(VK_F7) {
            unsafe { sys::blockGameKey(VK_F7 as i32) };
            enable_freecam(state);
        }
        return;
    }

    let toggle_off = vicehook::key_pressed(VK_F7);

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

    block_game_controls();

    if toggle_off {
        cleanup(state);
        vicehook::notify("SCARLETT freecam disabled");
        return;
    }

    let Some(camera) = state.as_mut() else {
        return;
    };

    let mouse_delta = read_mouse_delta(&mut camera.mouse_look);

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
    vicehook::notify("SCARLETT ready — press F7 for freecam");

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
        vicehook::log("SCARLETT: freecam loop panicked; camera state restored");
    }
}

unsafe extern "C" fn script_entry() {
    vicehook::run_script(main);
}

unsafe extern "C" fn on_unload() {
    cleanup(&mut lock_state());
    vicehook::log("SCARLETT: camera state restored before plugin reload");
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
            sys::scriptRegister(module, Some(script_entry));
            sys::keyboardHandlerRegister(Some(vicehook::on_key));
            sys::unloadHandlerRegister(module, Some(on_unload));
        },
        0 => unsafe {
            sys::keyboardHandlerUnregister(Some(vicehook::on_key));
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
    fn stationary_mouse_position_produces_no_camera_rotation() {
        let delta = mouse_delta_from_positions((0.5, 0.5), (0.5, 0.5), 2560.0, 1600.0);
        assert_eq!(delta, (0.0, 0.0));
    }

    #[test]
    fn mouse_delta_uses_change_since_previous_sample() {
        let delta = mouse_delta_from_positions((0.5, 0.5), (0.51, 0.505), 2560.0, 1600.0);
        assert!((delta.0 - 0.0256).abs() < 1e-6);
        assert!((delta.1 - 0.008).abs() < 1e-6);
    }

    #[test]
    fn mouse_delta_is_clamped_after_a_large_input_spike() {
        let delta = mouse_delta_from_positions((0.0, 0.0), (1.0, 1.0), 2560.0, 1600.0);
        assert!((delta.0 - MAX_MOUSE_DELTA_PIXELS * MOUSE_LOOK_RADIANS_PER_PIXEL).abs() < 1e-6);
        assert!((delta.1 - MAX_MOUSE_DELTA_PIXELS * MOUSE_LOOK_RADIANS_PER_PIXEL).abs() < 1e-6);
    }

    #[test]
    fn arrow_look_speed_is_lower_than_the_previous_poc() {
        assert!(LOOK_SPEED_DEGREES <= 20.0);
    }
}
