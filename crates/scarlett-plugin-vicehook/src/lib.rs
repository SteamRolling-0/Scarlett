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
const LOOK_LR_CONTROL: u32 = 1;
const LOOK_UD_CONTROL: u32 = 2;
const BASE_SPEED: f32 = 14.0;
const BOOST_MULTIPLIER: f32 = 3.0;
const LOOK_SPEED_DEGREES: f32 = 80.0;
const MOUSE_LOOK_SENSITIVITY_DEGREES: f32 = 7.5;
const MOUSE_LOOK_RADIANS_PER_PIXEL: f32 = 0.0025;
const MAX_MOUSE_DELTA_PIXELS: f32 = 120.0;
const VH_BLOCK_MOUSE: u32 = 4;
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
struct ViceHookMouse {
    size: u32,
    x: f32,
    y: f32,
    inside: i32,
    buttons: u32,
    wheel: i32,
}

const _: () = assert!(core::mem::size_of::<ViceHookMouse>() == 24);

#[link(name = "user32")]
extern "system" {
    fn GetForegroundWindow() -> *mut c_void;
    fn GetClientRect(hwnd: *mut c_void, rect: *mut WinRect) -> i32;
    fn ClientToScreen(hwnd: *mut c_void, point: *mut WinPoint) -> i32;
    fn GetClipCursor(rect: *mut WinRect) -> i32;
    fn ClipCursor(rect: *const WinRect) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn ShowCursor(show: i32) -> i32;
}

#[derive(Clone, Copy, Default)]
struct MouseCapture {
    previous_clip: WinRect,
    has_previous_clip: bool,
    clip_changed: bool,
    cursor_hidden: bool,
    active: bool,
    native_axes: bool,
    center_x: i32,
    center_y: i32,
    width: f32,
    height: f32,
}

#[derive(Clone, Copy)]
struct CameraState {
    handle: i32,
    player: Entity,
    pose: CameraPose,
    fov_degrees: f32,
    previous_position: Vec3,
    mouse_capture: MouseCapture,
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

fn apply_mouse_look(orientation: &mut EulerAngles, yaw_delta: f32, pitch_delta: f32) {
    let yaw_delta = if yaw_delta.is_finite() { yaw_delta.clamp(-0.5, 0.5) } else { 0.0 };
    let pitch_delta = if pitch_delta.is_finite() { pitch_delta.clamp(-0.5, 0.5) } else { 0.0 };
    orientation.yaw -= yaw_delta;
    orientation.pitch -= pitch_delta;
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
    let ok = unsafe { sys::getMouseState((&mut mouse as *mut ViceHookMouse).cast::<c_void>()) };
    (ok != 0).then_some(mouse)
}

fn begin_mouse_capture() -> MouseCapture {
    let mut capture = MouseCapture::default();
    let mut previous_clip = WinRect::default();

    unsafe {
        if GetClipCursor(&mut previous_clip) != 0 {
            capture.previous_clip = previous_clip;
            capture.has_previous_clip = true;
        }

        let window = GetForegroundWindow();
        if window.is_null() {
            capture.active = true;
            capture.native_axes = true;
            return capture;
        }

        let mut client = WinRect::default();
        if GetClientRect(window, &mut client) == 0 {
            capture.active = true;
            capture.native_axes = true;
            return capture;
        }

        let width = client.right - client.left;
        let height = client.bottom - client.top;
        if width <= 0 || height <= 0 {
            capture.active = true;
            capture.native_axes = true;
            return capture;
        }

        // If the host layer already pins its cursor, let the game's own look
        // axes provide relative motion instead of fighting its cursor capture.
        if capture.has_previous_clip
            && previous_clip.right - previous_clip.left <= 4
            && previous_clip.bottom - previous_clip.top <= 4
        {
            capture.active = true;
            capture.native_axes = true;
            return capture;
        }

        let mut top_left = WinPoint { x: client.left, y: client.top };
        let mut bottom_right = WinPoint { x: client.right, y: client.bottom };
        let mut center = WinPoint { x: width / 2, y: height / 2 };
        if ClientToScreen(window, &mut top_left) == 0
            || ClientToScreen(window, &mut bottom_right) == 0
            || ClientToScreen(window, &mut center) == 0
        {
            capture.active = true;
            capture.native_axes = true;
            return capture;
        }

        let bounds = WinRect {
            left: top_left.x,
            top: top_left.y,
            right: bottom_right.x,
            bottom: bottom_right.y,
        };
        if ClipCursor(&bounds) == 0 {
            capture.active = true;
            capture.native_axes = true;
            return capture;
        }

        capture.clip_changed = true;
        capture.center_x = center.x;
        capture.center_y = center.y;
        capture.width = width as f32;
        capture.height = height as f32;

        if SetCursorPos(center.x, center.y) != 0 {
            ShowCursor(0);
            capture.cursor_hidden = true;
        } else {
            capture.native_axes = true;
        }
        capture.active = true;
    }

    capture
}

fn release_mouse_capture(capture: &mut MouseCapture) {
    unsafe {
        if capture.clip_changed && capture.has_previous_clip {
            ClipCursor(&capture.previous_clip);
        }
        if capture.cursor_hidden {
            ShowCursor(1);
        }
    }

    *capture = MouseCapture::default();
}

fn read_mouse_delta(capture: &mut MouseCapture) -> (f32, f32) {
    // ViceHook reports normalized cursor coordinates and the active window.
    // When we own the cursor, recenter it every frame and turn the offset into
    // relative mouse motion. This avoids hitting the edge of the game window.
    let Some(mouse) = read_mouse_state() else {
        release_mouse_capture(capture);
        return (0.0, 0.0);
    };

    if !capture.active {
        *capture = begin_mouse_capture();
        return (0.0, 0.0);
    }

    if capture.native_axes {
        let sensitivity = MOUSE_LOOK_SENSITIVITY_DEGREES.to_radians();
        return (
            PAD::GET_CONTROL_NORMAL(0, LOOK_LR_CONTROL) * sensitivity,
            PAD::GET_CONTROL_NORMAL(0, LOOK_UD_CONTROL) * sensitivity,
        );
    }

    if mouse.inside == 0 || capture.width <= 0.0 || capture.height <= 0.0 {
        return (0.0, 0.0);
    }

    let dx = (mouse.x * capture.width - capture.width * 0.5)
        .clamp(-MAX_MOUSE_DELTA_PIXELS, MAX_MOUSE_DELTA_PIXELS);
    let dy = (mouse.y * capture.height - capture.height * 0.5)
        .clamp(-MAX_MOUSE_DELTA_PIXELS, MAX_MOUSE_DELTA_PIXELS);

    unsafe {
        SetCursorPos(capture.center_x, capture.center_y);
    }

    (dx * MOUSE_LOOK_RADIANS_PER_PIXEL, dy * MOUSE_LOOK_RADIANS_PER_PIXEL)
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
    release_mouse_capture(&mut camera.mouse_capture);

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

    let mouse_capture = begin_mouse_capture();

    *state = Some(CameraState {
        handle: camera,
        player,
        pose,
        fov_degrees,
        previous_position: world_position,
        mouse_capture,
    });

    vicehook::log("SCARLETT: detached camera enabled");
    vicehook::notify("SCARLETT freecam enabled — F7 to exit");
}

fn block_game_controls() {
    for key in CONTROL_KEYS.into_iter().chain([VK_F7]) {
        unsafe { sys::blockGameKey(key as i32) };
    }

    // Block clicks and the wheel at ViceHook's input layer, then suppress
    // gameplay actions that can still be triggered by keyboard/controller.
    unsafe { sys::blockGameInput(VH_BLOCK_MOUSE) };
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

    // Read the game's configured look axes before disabling them. This keeps
    // the user's mouse sensitivity/input path while preventing the gameplay
    // camera from moving underneath SCARLETT's scripted camera.
    let mouse_look_x = PAD::GET_CONTROL_NORMAL(0, LOOK_LR_CONTROL);
    let mouse_look_y = PAD::GET_CONTROL_NORMAL(0, LOOK_UD_CONTROL);
    PAD::DISABLE_CONTROL_ACTION(0, LOOK_LR_CONTROL, true);
    PAD::DISABLE_CONTROL_ACTION(0, LOOK_UD_CONTROL, true);

    // Sample mouse input before disabling gameplay actions below.
    let mouse_delta = if toggle_off {
        (0.0, 0.0)
    } else {
        let Some(camera) = state.as_mut() else {
            return;
        };
        read_mouse_delta(&mut camera.mouse_capture)
    };

    block_game_controls();

    if toggle_off {
        cleanup(state);
        vicehook::notify("SCARLETT freecam disabled");
        return;
    }

    let Some(camera) = state.as_mut() else {
        return;
    };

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
    fn mouse_look_uses_native_axis_directions() {
        let mut orientation = EulerAngles {
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
        };

        apply_mouse_look(&mut orientation, 1.0, 1.0);

        assert!(orientation.yaw < 0.0);
        assert!(orientation.pitch < 0.0);
    }

    #[test]
    fn mouse_look_ignores_non_finite_input_and_clamps_axes() {
        let mut orientation = EulerAngles {
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
        };

        apply_mouse_look(&mut orientation, f32::NAN, 4.0);

        assert_eq!(orientation.yaw, 0.0);
        assert!((orientation.pitch + MOUSE_LOOK_SENSITIVITY_DEGREES.to_radians()).abs() < 1e-6);
    }
}
