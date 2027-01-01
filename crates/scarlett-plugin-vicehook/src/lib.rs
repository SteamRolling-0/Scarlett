//! Initial detached-camera implementation for the ViceHook host.
//! All native calls are made on ViceHook's game script fiber.

mod blips;
mod menu_ui;
mod persist;
mod controls;
mod editor;
mod shots;
mod photo;
mod playback;
mod pose;
mod raw_mouse;
mod replay;
mod scene;
mod recorder;
mod tools;
mod visuals;
mod world;

use scarlett_camera::{smooth_toward, translate_local, MoveInput};
use scarlett_core::{CameraPose, EulerAngles, Vec3};
use std::sync::{atomic::{AtomicBool, Ordering}, Mutex};
use std::time::Instant;
use vicehook::natives::{CAM, ENTITY, HUD, MISC, PAD, PED, PLAYER, STREAMING};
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
const VK_P: u32 = 0x50;
const VK_M: u32 = 0x4D;
const VK_F: u32 = 0x46;
const VK_H: u32 = 0x48;
const VK_K: u32 = 0x4B;
/// Either Alt key.
const VK_MENU: u32 = 0x12;
const VK_OEM_PLUS: u32 = 0xBB;
/// Keys that act at once while flying.
const FLY_HOTKEYS: [u32; 8] = [VK_F, VK_H, VK_K, VK_OEM_PLUS, VK_OEM_MINUS, VK_M, VK_OEM_4, VK_OEM_6];
/// World speeds on the Tools page; the last holds everything still.
const WORLD_SPEEDS: [(&str, f32); 6] =
    [("Normal", 1.0), ("50%", 0.5), ("25%", 0.25), ("10%", 0.1), ("5%", 0.05), ("Frozen", 0.0)];
/// How much Alt slows moving and looking.
const PRECISION_SCALE: f32 = 0.25;
const VK_OEM_4: u32 = 0xDB;
const VK_OEM_6: u32 = 0xDD;
const VK_Q: u32 = 0x51;
const VK_R: u32 = 0x52;
const VK_S: u32 = 0x53;
const VK_W: u32 = 0x57;
const VK_Z: u32 = 0x5A;
const VK_T: u32 = 0x54;
const VK_TAB: u32 = 0x09;
/// Keypad *, which starts and stops a replay recording.
const VK_MULTIPLY: u32 = 0x6A;
const VK_BACK: u32 = 0x08;
const VK_ESCAPE: u32 = 0x1B;
const VK_OEM_PERIOD: u32 = 0xBE;
const VK_OEM_MINUS: u32 = 0xBD;
const VK_SUBTRACT: u32 = 0x6D;
const VK_NUMPAD_DECIMAL: u32 = 0x6E;
const VK_RETURN: u32 = 0x0D;
const VK_DELETE: u32 = 0x2E;
const NUMPAD_DELETE_SCAN_CODE: u8 = 0x53;
const MENU_INPUT_KEYS: [u32; 28] = [
    0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39,
    0x60, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    VK_OEM_PERIOD, VK_BACK, VK_ESCAPE, VK_T, VK_RETURN, VK_TAB,
    VK_OEM_MINUS, VK_SUBTRACT,
];
const CAMERA_CONTROL_KEYS: [u32; 29] = [
    VK_SHIFT, VK_CONTROL, VK_SPACE, VK_LEFT, VK_UP, VK_RIGHT, VK_DOWN,
    VK_A, VK_C, VK_D, VK_E, VK_Q, VK_R, VK_S, VK_W, VK_Z,
    VK_NUMPAD_DECIMAL, VK_DELETE, VK_RETURN, VK_P, VK_M, VK_OEM_4, VK_OEM_6,
    VK_MENU, VK_F, VK_K, VK_H, VK_OEM_PLUS, VK_OEM_MINUS,
];
const ROT_ORDER_YXZ: i32 = 2;
// Typed values may go past the sliders, but only this far.
const TYPED_LOOK_LIMITS: (f32, f32) = (0.05, 20.0);
const TYPED_SPEED_LIMITS: (f32, f32) = (0.1, 1000.0);
const TYPED_BOOST_LIMITS: (f32, f32) = (0.1, 50.0);
// Holding Left or Right repeats after the delay, once per interval.
const REPEAT_DELAY_SECONDS: f32 = 0.35;
const REPEAT_INTERVAL_SECONDS: f32 = 0.05;
const WEATHER_REPEAT_SECONDS: f32 = 0.18;
// The keypad Enter that applies a typed value can be reported twice.
const ENTER_GUARD_SECONDS: f32 = 0.25;
const DEFAULT_MOVE_SPEED: f32 = 14.0;
const MIN_MOVE_SPEED: f32 = 2.0;
const MAX_MOVE_SPEED: f32 = 100.0;
const DEFAULT_LOOK_SENSITIVITY: f32 = 1.0;
const MIN_LOOK_SENSITIVITY: f32 = 0.2;
const MAX_LOOK_SENSITIVITY: f32 = 5.0;
const DEFAULT_BOOST_MULTIPLIER: f32 = 3.0;
const MIN_BOOST_MULTIPLIER: f32 = 1.0;
const MAX_BOOST_MULTIPLIER: f32 = 10.0;
const LOOK_SPEED_DEGREES: f32 = 12.0;
// Rotation per unit of the game's look input, per 1/60 s of stick deflection.
const LOOK_DEGREES_PER_INPUT_UNIT: f32 = 2.0;
const MAX_LOOK_INPUT: f32 = 10.0;
// Shown in-game, so it is clear which build is loaded.
const BUILD: &str = "build 48 (pose test)";
// Rotation per mouse count. Lower is less sensitive.
const MOUSE_RADIANS_PER_COUNT: f32 = 0.0024;
// Smoothing time constants in seconds: larger glides more, zero is instant.
const LOOK_SMOOTHING: f32 = 0.14;
const MOVE_SMOOTHING: f32 = 0.30;
const FOV_SMOOTHING: f32 = 0.12;
const VH_BLOCK_PAD_NAV: u32 = 2;
const VH_BLOCK_MOUSE: u32 = 4;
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
const GAMEPLAY_CONTROL_HASHES: [u32; 26] = {
    let mut hashes = [0; 26];
    let mut index = 0;
    while index < hashes.len() {
        hashes[index] = joaat(GAMEPLAY_CONTROL_NAMES[index]);
        index += 1;
    }
    hashes
};
const INPUT_LOOK_LR: u32 = joaat("INPUT_LOOK_LR");
const INPUT_LOOK_UD: u32 = joaat("INPUT_LOOK_UD");
// Longest frame the camera will catch up on after a stall.
const MAX_FRAME_SECONDS: f32 = 0.1;
// After freecam the player stays frozen until the ground has streamed back in.
const MIN_RELEASE_SECONDS: f32 = 0.5;
const MAX_RELEASE_SECONDS: f32 = 5.0;
/// Scenery around the first path point that is loaded before the path starts.
const PRELOAD_METRES: f32 = 300.0;
/// Longest the start waits for that scenery, in case it never reports ready.
const PRELOAD_TIMEOUT_SECONDS: f32 = 8.0;
/// Video seconds held on the last point, so the ending is not cut short.
const RECORD_TAIL_SECONDS: f32 = 0.5;
const ROLL_SPEED_DEGREES: f32 = 24.0;
const MAX_ROLL_RADIANS: f32 = 1.48;
const MAX_PITCH_DEGREES: f32 = 89.0;
const MIN_FOV_DEGREES: f32 = 15.0;
const MAX_FOV_DEGREES: f32 = 115.0;
// Menu pages, in the order of `menu_ui::PAGES`.
const PAGE_CAMERA: usize = 0;
const PAGE_TOOLS: usize = 1;
const PAGE_SCENE: usize = 5;
const PAGE_PATH: usize = 2;
const PAGE_VISUALS: usize = 3;
const PAGE_WORLD: usize = 4;
/// Settings shown at once on the longer pages, which scroll.
const VISIBLE_ROWS: usize = 6;
// Settings on the Camera page.
const ROW_FOV: usize = 3;
const ROW_ROLL: usize = 4;
// Settings on the Tools page.
const ROW_SPOT: usize = 0;
const ROW_SAVE_SPOT: usize = 1;
const ROW_GO_TO_SPOT: usize = 2;
const ROW_HIDE: usize = 3;
const ROW_WORLD_SPEED: usize = 5;
const ROW_TO_CHARACTER: usize = 6;
const FOV_SPEED_DEGREES: f32 = 35.0;


static NUMPAD_DELETE_PRESSED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
struct CameraState {
    handle: i32,
    player: Entity,
    // `pose` is what is rendered; it glides toward the targets set by input.
    pose: CameraPose,
    target_orientation: EulerAngles,
    fov_degrees: f32,
    target_fov_degrees: f32,
    movement: MoveInput,
    speed: f32,
    previous_position: Vec3,
    look_sensitivity: f32,
    move_speed: f32,
    boost_multiplier: f32,
    menu_open: bool,
    menu_fade: f32,
    menu_page: usize,
    selected_setting: usize,
    editing_value: bool,
    edit_buffer: [u8; 16],
    edit_len: usize,
    repeat_left: f32,
    repeat_right: f32,
    enter_guard: f32,
    /// The gameplay camera's field of view, which Reset goes back to.
    default_fov_degrees: f32,
    spot: usize,
    player_hidden: bool,
    /// Seconds since Play, while the camera path is running.
    playing: Option<f32>,
    /// Whether this run of the path has already tried to start a video.
    recording_started: bool,
    /// Whether the world is currently slowed for recording.
    slowed: bool,
    /// Where on the path the video began.
    record_from: Option<f32>,
    /// Seconds spent loading the first view, while it is still loading.
    preload: Option<f32>,
    /// The Editor page's section, quick shot and project slot.
    section: usize,
    shot: usize,
    slot: usize,
    typing_title: bool,
    /// The title before typing began, for Escape.
    old_title: [u8; persist::TITLE_LENGTH],
    /// The colour wash and edge blur of the marker being shown.
    wash: usize,
    blur: i32,
    title_opacity: f32,
    /// Position in `WORLD_SPEEDS`.
    world_speed: usize,
    show_controls: bool,
    /// The marker chosen on the Editor page.
    marker: usize,
    /// Seconds into the path shown by the timeline.
    preview: f32,
    /// Game speed asked for by the marker being played.
    game_speed: f32,
    /// How black a fading path has made the picture.
    fade: f32,
}

/// Menu settings and camera spots; read from disk the first time they're needed.
static SAVED: Mutex<Option<persist::Saved>> = Mutex::new(None);

fn saved() -> persist::Saved {
    let mut cache = SAVED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *cache.get_or_insert_with(|| {
        let defaults = persist::Saved {
            look_sensitivity: DEFAULT_LOOK_SENSITIVITY,
            move_speed: DEFAULT_MOVE_SPEED,
            boost_multiplier: DEFAULT_BOOST_MULTIPLIER,
            spots: [None; persist::SPOTS],
            path: [None; persist::PATH_POINTS],
            markers: [persist::Marker::default(); persist::PATH_POINTS],
            fade: false,
            title: [0; persist::TITLE_LENGTH],
            path_duration: 10.0,
            path_delay: 3.0,
            path_smooth: true,
            video: 0,
        };
        persist::load(defaults, [TYPED_LOOK_LIMITS, TYPED_SPEED_LIMITS, TYPED_BOOST_LIMITS])
    })
}

/// Updates the settings in memory only.
fn keep(value: persist::Saved) {
    *SAVED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(value);
}

fn save(value: persist::Saved) {
    keep(value);
    if let Err(error) = persist::store(&value) {
        vicehook::log(&format!("SCARLETT: Could not save settings: {error}"));
    }
}

fn save_settings(camera: &CameraState) {
    let mut value = saved();
    value.look_sensitivity = camera.look_sensitivity;
    value.move_speed = camera.move_speed;
    value.boost_multiplier = camera.boost_multiplier;
    save(value);
}

static CAMERA_STATE: Mutex<Option<CameraState>> = Mutex::new(None);

// A player still frozen after freecam, and how long it has been waiting.
static PENDING_RELEASE: Mutex<Option<(Entity, f32)>> = Mutex::new(None);

fn lock_release() -> std::sync::MutexGuard<'static, Option<(Entity, f32)>> {
    PENDING_RELEASE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn lock_state() -> std::sync::MutexGuard<'static, Option<CameraState>> {
    CAMERA_STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn game_vector(position: Vec3) -> Vector3 {
    Vector3::new(position.x, position.y, position.z)
}

fn world_vector(vector: Vector3) -> Vec3 {
    Vec3 { x: vector.x, y: vector.y, z: vector.z }
}

const fn joaat(value: &str) -> u32 {
    let bytes = value.as_bytes();
    let mut hash = 0u32;
    let mut index = 0;
    while index < bytes.len() {
        hash = hash.wrapping_add(bytes[index].to_ascii_lowercase() as u32);
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
        index += 1;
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


/// Turns the game's look input (mouse or right stick) into (yaw, pitch) radians.
/// It is relative movement, so cursor position and screen scaling do not matter.
fn look_input_to_radians(x: f32, y: f32, sensitivity: f32) -> (f32, f32) {
    let scale = |value: f32| {
        if !value.is_finite() {
            return 0.0;
        }
        value.clamp(-MAX_LOOK_INPUT, MAX_LOOK_INPUT) * LOOK_DEGREES_PER_INPUT_UNIT.to_radians() * sensitivity
    };
    (scale(x), scale(y))
}

fn stick_to_radians((x, y): (f32, f32), delta_seconds: f32, sensitivity: f32) -> (f32, f32) {
    let (yaw, pitch) = look_input_to_radians(x, y, sensitivity);
    let frames = delta_seconds * 60.0;
    (yaw * frames, pitch * frames)
}

fn read_look_input() -> (f32, f32) {
    (
        PAD::GET_CONTROL_UNBOUND_NORMAL(0, INPUT_LOOK_LR),
        PAD::GET_CONTROL_UNBOUND_NORMAL(0, INPUT_LOOK_UD),
    )
}

fn mouse_counts_to_radians(x: i32, y: i32, sensitivity: f32) -> (f32, f32) {
    (x as f32 * MOUSE_RADIANS_PER_COUNT * sensitivity, y as f32 * MOUSE_RADIANS_PER_COUNT * sensitivity)
}

/// GTA VI 1.0.2.1 camera rotation natives exchange radians, not degrees.
fn native_rotation_to_pose(rotation: Vector3) -> EulerAngles {
    EulerAngles { yaw: rotation.z, pitch: rotation.x, roll: rotation.y }
}

fn pose_rotation_to_native(orientation: EulerAngles) -> Vector3 {
    Vector3::new(orientation.pitch, orientation.roll, orientation.yaw)
}

fn apply_look(orientation: &mut EulerAngles, yaw_delta: f32, pitch_delta: f32) {
    if yaw_delta.is_finite() {
        orientation.yaw -= yaw_delta;
    }
    if pitch_delta.is_finite() {
        orientation.pitch -= pitch_delta;
    }
}

/// Removes whole turns from both yaws together, so smoothing never sees a jump
/// and f32 precision does not degrade after spinning many times.
fn wrap_yaw(current: &mut f32, target: &mut f32) {
    let turns = (*current / core::f32::consts::TAU).trunc() * core::f32::consts::TAU;
    *current -= turns;
    *target -= turns;
}

fn cleanup(state: &mut Option<CameraState>) {
    recorder::stop();
    raw_mouse::stop();
    let Some(mut camera) = state.take() else {
        return;
    };
    restore_speed(&mut camera);
    replay::close();
    stop_preload(&mut camera);
    visuals::restore_vehicle();
    photo::cancel();

    save_settings(&camera);

    blips::restore();
    set_player_control_enabled(true);
    set_game_hud_visible(true);

    CAM::RENDER_SCRIPT_CAMS(false, false, 0, true, false, 0);
    if CAM::DOES_CAM_EXIST(camera.handle) {
        CAM::SET_CAM_ACTIVE(camera.handle, false);
        CAM::DESTROY_CAM(camera.handle, false);
    }
    STREAMING::CLEAR_FOCUS();

    if camera.player.valid() && ENTITY::DOES_ENTITY_EXIST(camera.player) {
        PLAYER::DISABLE_PLAYER_FIRING(PLAYER::GET_PLAYER_INDEX() as u64, false);
        if camera.player_hidden {
            ENTITY::SET_ENTITY_VISIBLE(camera.player, true);
        }
        *lock_release() = Some((camera.player, 0.0));
    }
}

fn ready_to_release(waited_seconds: f32, ground_loaded: bool) -> bool {
    waited_seconds >= MAX_RELEASE_SECONDS
        || (waited_seconds >= MIN_RELEASE_SECONDS && ground_loaded)
}

/// Runs each tick after freecam: unfreezes the player once it is safe to.
fn update_release(delta_seconds: f32) {
    let mut pending = lock_release();
    let Some((player, waited)) = pending.as_mut() else {
        return;
    };
    let player = *player;
    if !player.valid() || !ENTITY::DOES_ENTITY_EXIST(player) {
        *pending = None;
        return;
    }
    *waited += delta_seconds;
    STREAMING::REQUEST_COLLISION_AT_COORD(ENTITY::GET_ENTITY_COORDS(player, true));
    if ready_to_release(*waited, ENTITY::HAS_COLLISION_LOADED_AROUND_ENTITY(player)) {
        ENTITY::FREEZE_ENTITY_POSITION(player, false);
        *pending = None;
    }
}

/// Unfreezes at once, for when the plugin is about to stop running.
fn release_now() {
    if let Some((player, _)) = lock_release().take() {
        if player.valid() && ENTITY::DOES_ENTITY_EXIST(player) {
            ENTITY::FREEZE_ENTITY_POSITION(player, false);
        }
    }
}

fn enable_freecam(state: &mut Option<CameraState>) {
    if !CAM::IS_GAMEPLAY_CAM_RENDERING() {
        vicehook::notify("SCARLETT: Gameplay camera is not available");
        return;
    }

    let player = PLAYER::PLAYER_PED_ID();
    if !player.valid() || !ENTITY::DOES_ENTITY_EXIST(player) {
        vicehook::notify("SCARLETT: Player is not available");
        return;
    }
    if PED::IS_PED_IN_ANY_VEHICLE(player, false, false, false) {
        vicehook::notify("SCARLETT: Exit your vehicle before enabling freecam");
        return;
    }

    let position = CAM::GET_GAMEPLAY_CAM_COORD();
    // GTA VI 1.0.2.1 returns camera Euler angles in radians.
    let rotation_radians = CAM::GET_GAMEPLAY_CAM_ROT(ROT_ORDER_YXZ);
    let fov_degrees = CAM::GET_GAMEPLAY_CAM_FOV();
    if !fov_degrees.is_finite() || !(1.0..=179.0).contains(&fov_degrees) {
        vicehook::notify("SCARLETT: Invalid gameplay camera FOV");
        return;
    }

    let camera = CAM::CREATE_CAMERA_WITH_PARAMS(
        joaat("DEFAULT_SCRIPTED_CAMERA"),
        position,
        rotation_radians,
        fov_degrees,
        true,
        ROT_ORDER_YXZ,
    );
    if camera <= 0 || !CAM::DOES_CAM_EXIST(camera) {
        vicehook::notify("SCARLETT: Scripted camera creation failed");
        return;
    }

    let world_position = world_vector(position);
    let pose = CameraPose {
        position: world_position,
        orientation: native_rotation_to_pose(rotation_radians),
        vertical_fov_radians: fov_degrees.to_radians(),
    };

    if !raw_mouse::start() {
        vicehook::log("SCARLETT: Could not attach to the game's Raw Input window procedure");
        vicehook::notify("SCARLETT: Mouse capture unavailable; use the arrow keys");
    }

    CAM::SET_CAM_ACTIVE(camera, true);
    CAM::RENDER_SCRIPT_CAMS(true, true, 250, true, false, 0);
    ENTITY::FREEZE_ENTITY_POSITION(player, true);
    STREAMING::SET_FOCUS_POS_AND_VEL(position, Vector3::new(0.0, 0.0, 0.0));

    // Freecam owns the freeze again.
    lock_release().take();

    let settings = saved();
    *state = Some(CameraState {
        handle: camera,
        player,
        pose,
        target_orientation: pose.orientation,
        fov_degrees,
        target_fov_degrees: fov_degrees,
        movement: MoveInput::default(),
        speed: settings.move_speed,
        previous_position: world_position,
        look_sensitivity: settings.look_sensitivity,
        move_speed: settings.move_speed,
        boost_multiplier: settings.boost_multiplier,
        menu_open: false,
        menu_fade: 0.0,
        menu_page: 0,
        selected_setting: 0,
        editing_value: false,
        edit_buffer: [0; 16],
        edit_len: 0,
        repeat_left: 0.0,
        repeat_right: 0.0,
        enter_guard: 0.0,
        default_fov_degrees: fov_degrees,
        spot: 0,
        player_hidden: false,
        playing: None,
        recording_started: false,
        slowed: false,
        record_from: None,
        preload: None,
        section: 0,
        shot: 0,
        slot: 0,
        typing_title: false,
        old_title: [0; persist::TITLE_LENGTH],
        wash: 0,
        blur: 0,
        title_opacity: 0.0,
        world_speed: 0,
        show_controls: false,
        marker: 0,
        preview: 0.0,
        game_speed: 1.0,
        fade: 0.0,
    });

    raw_mouse::set_capture_active(true);
    // A P pressed before freecam was on must not start the path now.
    let _ = vicehook::key_pressed(VK_P);
    for key in FLY_HOTKEYS {
        let _ = vicehook::key_pressed(key);
    }
    set_player_control_enabled(false);

    // Block input on the same tick as activation; do not leave a one-frame
    // window in which the equipped weapon or player controls can react.
    block_game_controls(false);

    vicehook::log("SCARLETT: Detached camera enabled");
}

fn block_game_controls(menu_open: bool) {
    // Keep pad navigation and mouse clicks from reaching the game, but do not
    // blanket-block the keyboard: that suppresses unrelated hotkeys such as F9.
    // Block only keys owned by SCARLETT's camera and menu instead.
    unsafe { sys::blockGameInput(VH_BLOCK_PAD_NAV | VH_BLOCK_MOUSE) };
    for key in CAMERA_CONTROL_KEYS {
        unsafe { sys::blockGameKey(key as i32) };
    }
    if menu_open {
        for key in MENU_INPUT_KEYS {
            unsafe { sys::blockGameKey(key as i32) };
        }
    }

    // GTA VI DISABLE_CONTROL_ACTION expects hashed control names, not indices.
    for hash in GAMEPLAY_CONTROL_HASHES {
        PAD::DISABLE_CONTROL_ACTION(0, hash, true);
    }

    set_player_control_enabled(false);
    PLAYER::DISABLE_PLAYER_FIRING(PLAYER::GET_PLAYER_INDEX() as u64, true);

    // The game can bring parts of the HUD back on its own, so hide it every tick.
    set_game_hud_visible(false);
    HUD::BUSYSPINNER_OFF();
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

/// Applies a typed value, limited to what the camera can cope with.
/// Returns the value actually used. Field of view and roll are in degrees.
fn set_selected_setting_value(camera: &mut CameraState, value: f32) -> f32 {
    match camera.selected_setting {
        ROW_FOV => {
            camera.target_fov_degrees = value.clamp(MIN_FOV_DEGREES, MAX_FOV_DEGREES);
            camera.target_fov_degrees
        }
        ROW_ROLL => {
            let limit = MAX_ROLL_RADIANS.to_degrees();
            let used = value.clamp(-limit, limit);
            camera.target_orientation.roll = used.to_radians();
            used
        }
        row => {
            let (setting, (minimum, maximum)) = match row {
                0 => (&mut camera.look_sensitivity, TYPED_LOOK_LIMITS),
                1 => (&mut camera.move_speed, TYPED_SPEED_LIMITS),
                _ => (&mut camera.boost_multiplier, TYPED_BOOST_LIMITS),
            };
            *setting = value.clamp(minimum, maximum);
            *setting
        }
    }
}

/// Puts the selected Camera setting back to how it started.
fn reset_selected_setting(camera: &mut CameraState) {
    match camera.selected_setting {
        0 => camera.look_sensitivity = DEFAULT_LOOK_SENSITIVITY,
        1 => camera.move_speed = DEFAULT_MOVE_SPEED,
        2 => camera.boost_multiplier = DEFAULT_BOOST_MULTIPLIER,
        ROW_FOV => camera.target_fov_degrees = camera.default_fov_degrees,
        _ => camera.target_orientation.roll = 0.0,
    }
}

/// One arrow step along the slider. A typed value outside the slider's range
/// is stepped from where it is, never snapped back to the end of the slider.
fn step_value(current: f32, change: f32, minimum: f32, maximum: f32) -> f32 {
    (current + change).clamp(current.min(minimum), current.max(maximum))
}

fn adjust_selected_setting(camera: &mut CameraState, direction: f32) {
    let (setting, step, minimum, maximum) = match camera.selected_setting {
        ROW_FOV => (&mut camera.target_fov_degrees, 1.0, MIN_FOV_DEGREES, MAX_FOV_DEGREES),
        ROW_ROLL => (
            &mut camera.target_orientation.roll,
            1.0f32.to_radians(),
            -MAX_ROLL_RADIANS,
            MAX_ROLL_RADIANS,
        ),
        0 => (&mut camera.look_sensitivity, 0.1, MIN_LOOK_SENSITIVITY, MAX_LOOK_SENSITIVITY),
        1 => (&mut camera.move_speed, 1.0, MIN_MOVE_SPEED, MAX_MOVE_SPEED),
        _ => (&mut camera.boost_multiplier, 0.1, MIN_BOOST_MULTIPLIER, MAX_BOOST_MULTIPLIER),
    };
    *setting = step_value(*setting, direction * step, minimum, maximum);
}

/// Jumps straight to a saved view, with no glide from the old one.
fn go_to_spot(camera: &mut CameraState, spot: persist::Spot) {
    let max_pitch = MAX_PITCH_DEGREES.to_radians();
    let orientation = EulerAngles {
        yaw: spot.orientation.yaw,
        pitch: spot.orientation.pitch.clamp(-max_pitch, max_pitch),
        roll: spot.orientation.roll.clamp(-MAX_ROLL_RADIANS, MAX_ROLL_RADIANS),
    };
    camera.pose.position = spot.position;
    camera.previous_position = spot.position;
    camera.pose.orientation = orientation;
    camera.target_orientation = orientation;
    camera.fov_degrees = spot.fov_degrees.clamp(MIN_FOV_DEGREES, MAX_FOV_DEGREES);
    camera.target_fov_degrees = camera.fov_degrees;
    camera.movement = MoveInput::default();
}

/// Left or Right on the Tools page. Actions run on a fresh press of Right only,
/// so holding the key can't repeat them.
fn use_tool(camera: &mut CameraState, direction: i32, fresh_right: bool) {
    match camera.selected_setting {
        ROW_SPOT => {
            camera.spot = camera.spot.saturating_add_signed(direction as isize).min(persist::SPOTS - 1);
        }
        ROW_HIDE => {
            camera.player_hidden = direction > 0;
            ENTITY::SET_ENTITY_VISIBLE(camera.player, !camera.player_hidden);
        }
        ROW_WORLD_SPEED => {
            camera.world_speed =
                camera.world_speed.saturating_add_signed(direction as isize).min(WORLD_SPEEDS.len() - 1);
        }
        _ if !fresh_right => {}
        ROW_TO_CHARACTER => go_to_character(camera),
        ROW_SAVE_SPOT => {
            let mut value = saved();
            value.spots[camera.spot] = Some(current_view(camera));
            save(value);
        }
        ROW_GO_TO_SPOT => match saved().spots[camera.spot] {
            Some(spot) => go_to_spot(camera, spot),
            None => vicehook::notify("SCARLETT: Nothing saved in this spot yet"),
        },
        _ => {
            if let Err(reason) = tools::teleport_below(camera.player, game_vector(camera.pose.position)) {
                vicehook::notify(&format!("SCARLETT: {reason}"));
            }
        }
    }
}

fn current_view(camera: &CameraState) -> persist::Spot {
    persist::Spot {
        position: camera.pose.position,
        orientation: camera.target_orientation,
        fov_degrees: camera.target_fov_degrees,
    }
}

/// Brings the camera back to a few metres behind the character, facing them.
fn go_to_character(camera: &mut CameraState) {
    if !camera.player.valid() || !ENTITY::DOES_ENTITY_EXIST(camera.player) {
        return;
    }
    let character = world_vector(ENTITY::GET_ENTITY_COORDS(camera.player, true));
    let yaw = camera.target_orientation.yaw;
    let mut view = current_view(camera);
    view.position = Vec3 { x: character.x + yaw.sin() * 5.0, y: character.y - yaw.cos() * 5.0, z: character.z + 1.5 };
    view.orientation.roll = 0.0;
    playback::aim(&mut view, character, 1.0);
    go_to_spot(camera, view);
}

/// The one-press keys. Left alone while a title is being typed, so the letters
/// reach the title.
fn fly_hotkeys(camera: &mut CameraState) {
    if camera.typing_title {
        return;
    }
    let pressed = [VK_F, VK_H, VK_K, VK_OEM_PLUS, VK_OEM_MINUS].map(|key| {
        // Not read while a number is typed, where minus belongs to the number.
        !(camera.editing_value && key == VK_OEM_MINUS) && vicehook::key_pressed(key)
    });
    if camera.editing_value {
        return;
    }
    let [freeze, help, photograph, faster, slower] = pressed;
    if freeze {
        camera.world_speed = if camera.world_speed == 0 { WORLD_SPEEDS.len() - 1 } else { 0 };
    }
    if help {
        camera.show_controls = !camera.show_controls;
    }
    if photograph && camera.playing.is_none() {
        camera.menu_open = false;
        photo::request();
    }
    if faster != slower {
        let factor = if faster { 1.25 } else { 0.8 };
        camera.move_speed = (camera.move_speed * factor).clamp(MIN_MOVE_SPEED, MAX_MOVE_SPEED);
        vicehook::notify(&format!("SCARLETT: Speed {:.1} m/s", camera.move_speed));
    }
}

/// Slows or freezes the world: the Tools setting, and while a shot plays the
/// marker's speed and the slow motion that video rendering needs.
fn update_speed(camera: &mut CameraState) {
    let mut scale = WORLD_SPEEDS[camera.world_speed].1;
    if camera.playing.is_some() {
        scale *= camera.game_speed;
        if recorder::phase() != recorder::Phase::Idle {
            scale *= recorder::RENDER_SPEED;
        }
    }
    if scale < 1.0 {
        MISC::SET_TIME_SCALE(scale);
        camera.slowed = true;
    } else {
        restore_speed(camera);
    }
}

/// Starts the camera path, closing the menu so it isn't in the shot.
fn start_playback(camera: &mut CameraState) {
    let Some(first) = playback::view_at(&saved(), 0.0).map(|moment| moment.view) else {
        vicehook::notify("SCARLETT: Add at least two path points first");
        return;
    };
    go_to_spot(camera, first);
    camera.menu_open = false;
    camera.editing_value = false;
    camera.playing = Some(0.0);
    camera.preview = 0.0;
    replay::begin_shot();
    camera.game_speed = 1.0;
    camera.recording_started = false;
    camera.record_from = None;
    STREAMING::NEW_LOAD_SCENE_START_SPHERE(game_vector(first.position), PRELOAD_METRES, 0);
    camera.preload = Some(0.0);
    // Keep any changed timings even if the game closes mid-shot.
    save(saved());
}

fn play(camera: &mut CameraState, elapsed: f32, delta_seconds: f32) {
    // While recording, the path follows the video's own clock, so the two
    // cannot drift apart. It waits while the encoder starts.
    let phase = recorder::phase();
    let elapsed = match phase {
        recorder::Phase::Idle => elapsed + delta_seconds,
        recorder::Phase::Starting => elapsed,
        recorder::Phase::Capturing(video_seconds) => *camera.record_from.get_or_insert(elapsed) + video_seconds,
    };
    let value = saved();
    // The path does not set off until the first view has loaded.
    let elapsed = match camera.preload {
        Some(waited) if STREAMING::IS_LOAD_SCENE_LOADED() || waited >= PRELOAD_TIMEOUT_SECONDS => {
            stop_preload(camera);
            elapsed
        }
        Some(waited) => {
            camera.preload = Some(waited + delta_seconds);
            elapsed.min(value.path_delay - 0.001)
        }
        None => elapsed,
    };
    let Some(moment) = playback::view_at(&value, elapsed) else {
        camera.playing = None;
        return;
    };
    show_moment(camera, &moment);
    // The marker's speed starts when the path sets off.
    camera.game_speed = if elapsed >= value.path_delay { moment.speed } else { 1.0 };
    camera.fade = moment.fade;
    camera.title_opacity = moment.title;
    let total = playback::seconds(&value);
    let into = (elapsed - value.path_delay).clamp(0.0, total);
    // The recording slows with the marker's speed, as the game does.
    replay::advance((into - camera.preview).clamp(0.0, 0.5) * moment.speed);
    camera.preview = into;
    let holding_tail = matches!(phase, recorder::Phase::Capturing(_))
        && elapsed < value.path_delay + total + RECORD_TAIL_SECONDS;
    camera.playing = (!moment.finished || holding_tail).then_some(elapsed);
}

/// Puts the camera where the path says. Set directly, without the smoothing of
/// manual flight.
fn show_moment(camera: &mut CameraState, moment: &playback::Moment) {
    let mut view = moment.view;
    if moment.look_at > 0.0 && camera.player.valid() && ENTITY::DOES_ENTITY_EXIST(camera.player) {
        let target = world_vector(ENTITY::GET_ENTITY_COORDS(camera.player, true));
        playback::aim(&mut view, target, moment.look_at);
    }
    // The curve can bulge slightly past a point, so pitch is still limited.
    let max_pitch = MAX_PITCH_DEGREES.to_radians();
    let mut orientation = view.orientation;
    orientation.pitch = orientation.pitch.clamp(-max_pitch, max_pitch);
    camera.pose.position = view.position;
    camera.pose.orientation = orientation;
    camera.target_orientation = orientation;
    camera.fov_degrees = view.fov_degrees.clamp(MIN_FOV_DEGREES, MAX_FOV_DEGREES);
    camera.target_fov_degrees = camera.fov_degrees;
    camera.pose.vertical_fov_radians = camera.fov_degrees.to_radians();
    (camera.wash, camera.blur) = (moment.wash, moment.blur);
}

/// Shows the chosen marker's view and moves the timeline to it.
fn go_to_marker(camera: &mut CameraState, value: &persist::Saved) {
    if let Some(spot) = value.path.get(camera.marker).copied().flatten() {
        go_to_spot(camera, spot);
        camera.preview = playback::point_times(value).get(camera.marker).copied().unwrap_or(0.0);
    }
}

/// The markers before the last change that added or removed some.
static UNDO: Mutex<Option<persist::Saved>> = Mutex::new(None);

fn lock_undo() -> std::sync::MutexGuard<'static, Option<persist::Saved>> {
    UNDO.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn editor_item(camera: &CameraState) -> editor::Item {
    let items = editor::items(camera.section);
    items[camera.selected_setting.min(items.len() - 1)]
}

/// Saves a change to the markers, keeping what was there for Undo.
fn change_shot(value: persist::Saved) {
    *lock_undo() = Some(saved());
    save(value);
}

fn add_marker(camera: &mut CameraState) {
    let mut value = saved();
    let count = playback::point_count(&value);
    let at = if count == 0 { 0 } else { camera.marker.min(count - 1) + 1 };
    if playback::insert(&mut value, at, current_view(camera)) {
        camera.marker = at;
        camera.preview = playback::point_times(&value).get(at).copied().unwrap_or(0.0);
        change_shot(value);
        vicehook::notify(&format!("SCARLETT: Marker {} added", at + 1));
    } else {
        vicehook::notify("SCARLETT: The timeline is full");
    }
}

/// Moves to the marker `direction` away and shows its view.
fn step_marker(camera: &mut CameraState, direction: i32) {
    let value = saved();
    let count = playback::point_count(&value);
    camera.marker = camera.marker.saturating_add_signed(direction as isize).min(count.saturating_sub(1));
    go_to_marker(camera, &value);
}

fn create_shot(camera: &mut CameraState) {
    let mut value = saved();
    if playback::point_count(&value) > 0 {
        vicehook::notify("SCARLETT: Clear the markers first (Project section)");
        return;
    }
    if !camera.player.valid() || !ENTITY::DOES_ENTITY_EXIST(camera.player) {
        return;
    }
    let character = world_vector(ENTITY::GET_ENTITY_COORDS(camera.player, true));
    for (index, view) in shots::build(camera.shot, current_view(camera), character).into_iter().enumerate() {
        playback::insert(&mut value, index, view);
    }
    camera.marker = 0;
    camera.preview = 0.0;
    change_shot(value);
    vicehook::notify("SCARLETT: Shot created - press P to play it");
}

/// Left or Right on the Editor page. Actions run on a fresh press of Right only.
fn use_editor(camera: &mut CameraState, direction: i32, fresh_right: bool) {
    use editor::Item;
    let mut value = saved();
    let count = playback::point_count(&value);
    camera.marker = camera.marker.min(count.saturating_sub(1));
    let step = direction as f32;
    let stepped = |current: usize, choices: usize| current.saturating_add_signed(direction as isize).min(choices - 1);
    let item = editor_item(camera);
    match item {
        Item::Section => {
            camera.section = stepped(camera.section, editor::SECTIONS.len());
            return;
        }
        Item::Replay(control) => {
            replay::adjust(control, direction, fresh_right, camera.player);
            return;
        }
        Item::Marker => {
            step_marker(camera, direction);
            return;
        }
        Item::Shot => {
            camera.shot = stepped(camera.shot, shots::NAMES.len());
            return;
        }
        Item::Slot => {
            camera.slot = stepped(camera.slot, persist::PROJECTS);
            return;
        }
        Item::Timeline => {
            let total = playback::seconds(&value);
            camera.preview = (camera.preview + step * editor::SCRUB_STEP).clamp(0.0, total);
            if let Some(moment) = playback::view_at(&value, value.path_delay + camera.preview) {
                camera.movement = MoveInput::default();
                show_moment(camera, &moment);
                // So the jump is not read as speed.
                camera.previous_position = camera.pose.position;
            }
            return;
        }
        Item::Duration => {
            let (minimum, maximum) = persist::DURATION_LIMITS;
            value.path_duration = (value.path_duration + step).clamp(minimum, maximum);
        }
        Item::Delay => {
            let (minimum, maximum) = persist::DELAY_LIMITS;
            value.path_delay = (value.path_delay + step).clamp(minimum, maximum);
        }
        Item::Ease => value.path_smooth = direction > 0,
        Item::Fade => value.fade = direction > 0,
        Item::Video => value.video = stepped(value.video, recorder::FORMATS.len() + 1),
        Item::LegTime | Item::Blend | Item::Speed | Item::LookAt | Item::Shake | Item::Filter | Item::Blur => {
            if count == 0 {
                return;
            }
            editor::adjust_marker(&mut value.markers[camera.marker], item, direction);
        }
        _ if !fresh_right => return,
        Item::Add => {
            add_marker(camera);
            return;
        }
        Item::CreateShot => {
            create_shot(camera);
            return;
        }
        Item::Update => {
            match value.path.get_mut(camera.marker) {
                Some(slot @ Some(_)) => *slot = Some(current_view(camera)),
                _ => return vicehook::notify("SCARLETT: Add a marker first"),
            }
            change_shot(value);
            return;
        }
        Item::Delete => {
            playback::remove(&mut value, camera.marker);
            camera.marker = camera.marker.min(count.saturating_sub(2));
            change_shot(value);
            return;
        }
        Item::Clear => {
            value.path = [None; persist::PATH_POINTS];
            value.markers = [persist::Marker::default(); persist::PATH_POINTS];
            camera.marker = 0;
            camera.preview = 0.0;
            change_shot(value);
            return;
        }
        Item::Undo => {
            let previous = lock_undo().take();
            match previous {
                Some(previous) => {
                    value.take_shot(&previous);
                    save(value);
                }
                None => vicehook::notify("SCARLETT: Nothing to undo"),
            }
            return;
        }
        Item::Title => {
            camera.old_title = value.title;
            camera.typing_title = true;
            camera.editing_value = true;
            // Presses made earlier must not appear in the title.
            for key in TITLE_KEYS {
                let _ = vicehook::key_pressed(key);
            }
            return;
        }
        Item::SaveProject => {
            match persist::store_project(camera.slot, &value) {
                Ok(()) => vicehook::notify(&format!("SCARLETT: Saved project {}", camera.slot + 1)),
                Err(error) => vicehook::notify(&format!("SCARLETT: Could not save: {error}")),
            }
            return;
        }
        Item::LoadProject => {
            let limits = [TYPED_LOOK_LIMITS, TYPED_SPEED_LIMITS, TYPED_BOOST_LIMITS];
            match persist::load_project(camera.slot, value, limits) {
                Some(loaded) => {
                    camera.marker = 0;
                    camera.preview = 0.0;
                    change_shot(loaded);
                }
                None => vicehook::notify("SCARLETT: Nothing saved in this project yet"),
            }
            return;
        }
        Item::Play => {
            start_playback(camera);
            return;
        }
        Item::Export => {
            match playback::export(&value) {
                Ok(file) => vicehook::notify(&format!("SCARLETT: Exported to {}", file.display())),
                Err(reason) => vicehook::notify(&format!("SCARLETT: {reason}")),
            }
            return;
        }
    }
    // Sliders repeat while held, so these are written to disk when the menu closes.
    if matches!(item, Item::Duration | Item::Delay | Item::LegTime | Item::Blur) {
        keep(value);
    } else {
        save(value);
    }
}

/// Space, digits, letters, minus, period, Backspace, Enter and Escape.
const TITLE_KEYS: [u32; 42] = {
    let mut keys = [0; 42];
    let mut index = 0;
    while index < 10 {
        keys[index] = 0x30 + index as u32;
        index += 1;
    }
    while index < 36 {
        keys[index] = 0x41 + (index - 10) as u32;
        index += 1;
    }
    let rest = [VK_SPACE, VK_OEM_MINUS, VK_OEM_PERIOD, VK_BACK, VK_RETURN, VK_ESCAPE];
    while index < 42 {
        keys[index] = rest[index - 36];
        index += 1;
    }
    keys
};

fn type_title(camera: &mut CameraState) {
    let mut value = saved();
    let mut title = value.title_text().to_owned();
    for key in TITLE_KEYS {
        // Keep the letters from reaching the game while typing.
        unsafe { sys::blockGameKey(key as i32) };
        if !vicehook::key_pressed(key) {
            continue;
        }
        match key {
            VK_RETURN | VK_ESCAPE => {
                camera.typing_title = false;
                camera.editing_value = false;
                camera.enter_guard = ENTER_GUARD_SECONDS;
                value.set_title(&title);
                if key == VK_ESCAPE {
                    value.title = camera.old_title;
                }
                save(value);
                return;
            }
            VK_BACK => {
                title.pop();
            }
            VK_OEM_MINUS => title.push('-'),
            VK_OEM_PERIOD => title.push('.'),
            _ => {
                let typed = char::from(key as u8);
                title.push(if vicehook::key_down(VK_SHIFT) { typed } else { typed.to_ascii_lowercase() });
            }
        }
    }
    value.set_title(&title);
    keep(value);
}

/// The keys that work while flying, with or without the menu.
fn editor_hotkeys(camera: &mut CameraState) {
    let add = vicehook::key_pressed(VK_M);
    let back = vicehook::key_pressed(VK_OEM_4);
    let on = vicehook::key_pressed(VK_OEM_6);
    if camera.editing_value || camera.playing.is_some() {
        return;
    }
    if add {
        add_marker(camera);
    }
    if back != on {
        step_marker(camera, if on { 1 } else { -1 });
    }
}

/// Markers in the world and the timeline, while the Editor page is open.
fn draw_editor_guides(camera: &CameraState) {
    let value = saved();
    let aspect = raw_mouse::window_aspect();
    let view = persist::Spot {
        position: camera.pose.position,
        orientation: camera.pose.orientation,
        fov_degrees: camera.fov_degrees,
    };
    let places: Vec<_> = value.path.iter().map_while(|point| *point).map(|point| shots::project(view, point.position, aspect)).collect();
    let (route, times) = playback::overview(&value, 80);
    let route: Vec<_> = route.into_iter().map(|point| shots::project(view, point, aspect)).collect();
    editor::draw_in_world(&places, &route, camera.marker, aspect);
    editor::draw_timeline(&times, camera.marker, camera.preview);
}

/// Whether an arrow should step this tick: once when pressed, then repeatedly
/// while held. `timer` counts down to the next repeat.
fn repeat_step(timer: &mut f32, pressed: bool, held: bool, delta_seconds: f32) -> bool {
    if pressed {
        *timer = REPEAT_DELAY_SECONDS;
        return true;
    }
    if !held {
        return false;
    }
    *timer -= delta_seconds;
    if *timer <= 0.0 {
        *timer = REPEAT_INTERVAL_SECONDS;
        return true;
    }
    false
}

fn next_setting(selected: usize, up: bool, count: usize) -> usize {
    (selected + if up { count - 1 } else { 1 }) % count
}

/// Forgets presses made while the menu was closed, so they don't act on opening.
fn discard_menu_presses() {
    for key in MENU_INPUT_KEYS.into_iter().chain([VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT]) {
        let _ = vicehook::key_pressed(key);
    }
}

fn append_edit_char(camera: &mut CameraState, character: u8) {
    if camera.edit_len >= camera.edit_buffer.len() {
        return;
    }
    if character == b'.'
        && camera.edit_buffer[..camera.edit_len].contains(&b'.')
    {
        return;
    }
    camera.edit_buffer[camera.edit_len] = character;
    camera.edit_len += 1;
}

fn parse_custom_setting_value(text: &str) -> Option<f32> {
    let value = text.parse::<f32>().ok()?;
    (value.is_finite() && value > 0.0).then_some(value)
}

fn commit_typed_value(camera: &mut CameraState) -> bool {
    let Ok(text) = core::str::from_utf8(&camera.edit_buffer[..camera.edit_len]) else {
        return false;
    };
    let value = if camera.selected_setting == ROW_ROLL {
        text.parse::<f32>().ok().filter(|value| value.is_finite())
    } else {
        parse_custom_setting_value(text)
    };
    let Some(value) = value else {
        return false;
    };
    if set_selected_setting_value(camera, value) != value {
        vicehook::notify("SCARLETT: Value limited to the allowed range");
    }
    camera.enter_guard = ENTER_GUARD_SECONDS;
    camera.editing_value = false;
    camera.edit_len = 0;
    camera.edit_buffer = [0; 16];
    true
}

/// How many settings a menu page has.
fn page_rows(page: usize, section: usize) -> usize {
    match page {
        PAGE_PATH => editor::items(section).len(),
        PAGE_CAMERA => 5,
        PAGE_SCENE => scene::ROWS,
        PAGE_TOOLS => 7,
        PAGE_VISUALS => visuals::row_count(),
        _ => world::WEATHER_ROWS + world::TIME_ROWS + world::CROWD_ROWS,
    }
}

/// The first row shown when only `visible` of `count` fit.
fn first_visible(selected: usize, count: usize, visible: usize) -> usize {
    selected.saturating_sub(visible / 2).min(count.saturating_sub(visible))
}

fn update_settings_menu(camera: &mut CameraState, delta_seconds: f32) {
    if camera.typing_title {
        type_title(camera);
        return;
    }
    if camera.editing_value {
        // Navigation keys are ignored in text-entry mode; consume their press
        // edges so they cannot move selection after the editor closes.
        let _ = vicehook::key_pressed(VK_UP);
        let _ = vicehook::key_pressed(VK_DOWN);
        let _ = vicehook::key_pressed(VK_LEFT);
        let _ = vicehook::key_pressed(VK_RIGHT);
        let _ = vicehook::key_pressed(VK_T);
        let _ = vicehook::key_pressed(VK_TAB);
        if vicehook::key_pressed(VK_ESCAPE) {
            camera.editing_value = false;
            camera.edit_len = 0;
            camera.edit_buffer = [0; 16];
            return;
        }

        if vicehook::key_pressed(VK_BACK) && camera.edit_len > 0 {
            camera.edit_len -= 1;
            camera.edit_buffer[camera.edit_len] = 0;
        }

        for digit in 0..10u32 {
            if vicehook::key_pressed(0x30 + digit)
                || vicehook::key_pressed(0x60 + digit)
            {
                append_edit_char(camera, b'0' + digit as u8);
            }
        }
        if vicehook::key_pressed(VK_OEM_PERIOD) {
            append_edit_char(camera, b'.');
        }
        let minus = vicehook::key_pressed(VK_OEM_MINUS) | vicehook::key_pressed(VK_SUBTRACT);
        if minus && camera.selected_setting == ROW_ROLL && camera.edit_len == 0 {
            append_edit_char(camera, b'-');
        }
        if vicehook::key_pressed(VK_RETURN) && !commit_typed_value(camera) {
            vicehook::notify(if camera.selected_setting == ROW_ROLL {
                "SCARLETT: Enter a number"
            } else {
                "SCARLETT: Enter a number above 0"
            });
        }
        return;
    }

    // Consume entry/edit keys outside text-entry mode so a press made
    // before T cannot linger and appear in the value being typed.
    for key in MENU_INPUT_KEYS {
        if key != VK_T && key != VK_TAB && key != VK_BACK {
            let _ = vicehook::key_pressed(key);
        }
    }
    if vicehook::key_pressed(VK_TAB) {
        camera.menu_page = (camera.menu_page + 1) % menu_ui::PAGES.len();
        camera.selected_setting = 0;
    }
    let reset = vicehook::key_pressed(VK_BACK);
    if reset && camera.menu_page == PAGE_CAMERA {
        reset_selected_setting(camera);
    }
    if reset && camera.menu_page == PAGE_PATH && editor_item(camera) == editor::Item::LegTime {
        let mut value = saved();
        if let Some(marker) = value.markers.get_mut(camera.marker) {
            marker.leg.seconds = 0.0;
            save(value);
        }
    }
    if reset && camera.menu_page == PAGE_VISUALS {
        visuals::reset(camera.selected_setting);
    }
    // Only the camera's numbers can be typed.
    if vicehook::key_pressed(VK_T) && camera.menu_page == PAGE_CAMERA {
        camera.editing_value = true;
        camera.edit_buffer = [0; 16];
        camera.edit_len = 0;
        return;
    }

    let rows = page_rows(camera.menu_page, camera.section);
    if vicehook::key_pressed(VK_UP) {
        camera.selected_setting = next_setting(camera.selected_setting, true, rows);
    }
    if vicehook::key_pressed(VK_DOWN) {
        camera.selected_setting = next_setting(camera.selected_setting, false, rows);
    }
    let fresh_right = vicehook::key_pressed(VK_RIGHT);
    let increase = repeat_step(&mut camera.repeat_right, fresh_right, vicehook::key_down(VK_RIGHT), delta_seconds);
    let decrease = repeat_step(
        &mut camera.repeat_left,
        vicehook::key_pressed(VK_LEFT),
        vicehook::key_down(VK_LEFT),
        delta_seconds,
    );
    let direction = f32::from(i8::from(increase) - i8::from(decrease));
    // Step through long lists slowly enough to see each choice.
    let is_list = match camera.menu_page {
        PAGE_TOOLS => matches!(camera.selected_setting, ROW_SPOT | ROW_WORLD_SPEED),
        PAGE_WORLD => {
            camera.selected_setting == 0 || camera.selected_setting >= world::WEATHER_ROWS + world::TIME_ROWS
        }
        PAGE_VISUALS => visuals::is_list(camera.selected_setting),
        PAGE_SCENE => true,
        PAGE_PATH => editor_item(camera).is_list(),
        _ => false,
    };
    if is_list {
        if increase {
            camera.repeat_right = camera.repeat_right.max(WEATHER_REPEAT_SECONDS);
        }
        if decrease {
            camera.repeat_left = camera.repeat_left.max(WEATHER_REPEAT_SECONDS);
        }
    }
    if direction != 0.0 {
        match camera.menu_page {
            PAGE_CAMERA => adjust_selected_setting(camera, direction),
            PAGE_TOOLS => use_tool(camera, direction as i32, fresh_right),
            PAGE_SCENE => scene::adjust(
                camera.selected_setting,
                direction as i32,
                fresh_right,
                camera.player,
                game_vector(camera.pose.position),
                camera.pose.orientation.yaw,
            ),
            PAGE_PATH => use_editor(camera, direction as i32, fresh_right),
            PAGE_VISUALS => {
                if visuals::adjust(camera.selected_setting, direction as i32, fresh_right) {
                    camera.menu_open = false;
                    photo::request();
                }
            }
            _ => match camera.selected_setting.checked_sub(world::WEATHER_ROWS) {
                None => world::adjust_weather(camera.selected_setting, direction as i32),
                Some(row) if row < world::TIME_ROWS => world::adjust_time(row, direction as i32),
                Some(row) => world::adjust_crowd(row - world::TIME_ROWS, direction as i32),
            },
        }
    }
}

fn slider_ratio(value: f32, minimum: f32, maximum: f32) -> f32 {
    ((value - minimum) / (maximum - minimum)).clamp(0.0, 1.0)
}

fn draw_settings_menu(camera: &CameraState) {
    let row = |label, value: String, current: f32, minimum: f32, maximum: f32| menu_ui::Row {
        label,
        value,
        ratio: slider_ratio(current, minimum, maximum),
        custom: current < minimum || current > maximum,
        slider: true,
    };
    let camera_rows = || {
        [
            row(
                "Look Sensitivity",
                format!("{:.2}×", camera.look_sensitivity),
                camera.look_sensitivity,
                MIN_LOOK_SENSITIVITY,
                MAX_LOOK_SENSITIVITY,
            ),
            row(
                "Movement Speed",
                format!("{:.1} m/s", camera.move_speed),
                camera.move_speed,
                MIN_MOVE_SPEED,
                MAX_MOVE_SPEED,
            ),
            row(
                "Shift Boost",
                format!("{:.2}×", camera.boost_multiplier),
                camera.boost_multiplier,
                MIN_BOOST_MULTIPLIER,
                MAX_BOOST_MULTIPLIER,
            ),
            row(
                "Field of View",
                format!("{:.0}°", camera.target_fov_degrees),
                camera.target_fov_degrees,
                MIN_FOV_DEGREES,
                MAX_FOV_DEGREES,
            ),
            row(
                "Roll",
                // Adding zero turns "-0" into "0".
                format!("{:.0}°", camera.target_orientation.roll.to_degrees().round() + 0.0),
                camera.target_orientation.roll,
                -MAX_ROLL_RADIANS,
                MAX_ROLL_RADIANS,
            ),
        ]
    };
    let tool_rows = || {
        let filled = saved().spots[camera.spot].is_some();
        let choice = |label, value: String, ratio| menu_ui::Row { label, value, ratio, custom: false, slider: true };
        let action = |label, value: &str| menu_ui::Row {
            label,
            value: value.to_owned(),
            ratio: 0.0,
            custom: false,
            slider: false,
        };
        let state = if filled { "Saved" } else { "Empty" };
        [
            choice(
                "Camera Spot",
                format!("{} · {state}", camera.spot + 1),
                camera.spot as f32 / (persist::SPOTS - 1) as f32,
            ),
            action("Save Spot", "→"),
            action("Go to Spot", if filled { "→" } else { "Empty" }),
            choice(
                "Hide Character",
                if camera.player_hidden { "On" } else { "Off" }.to_owned(),
                if camera.player_hidden { 1.0 } else { 0.0 },
            ),
            action("Teleport Here", "→"),
            choice(
                "World Speed (F)",
                WORLD_SPEEDS[camera.world_speed].0.to_owned(),
                camera.world_speed as f32 / (WORLD_SPEEDS.len() - 1) as f32,
            ),
            action("Return to Character", "→"),
        ]
    };
    let path_rows = || -> Vec<menu_ui::Row> {
        use editor::Item;
        let value = saved();
        let count = playback::point_count(&value);
        let chosen = camera.marker.min(count.saturating_sub(1));
        let marker = value.markers[chosen];
        let total = playback::seconds(&value);
        let slider = |label, text: String, ratio| menu_ui::Row { label, value: text, ratio, custom: false, slider: true };
        let action = |label, text: String| menu_ui::Row { label, value: text, ratio: 0.0, custom: false, slider: false };
        let press = || "→".to_owned();
        let on_off = |on: bool| if on { "On" } else { "Off" }.to_owned();
        let pick = |text: &str| format!("‹ {text} ›");
        let with_marker = |text: String| if count == 0 { "No Markers".to_owned() } else { text };
        let ready = || if count < 2 { "Needs 2 Markers".to_owned() } else { press() };
        // Time, blend, speed, shake and looks apply from a marker to the next,
        // so the last has none.
        let onward = |text: String| {
            if count > 0 && chosen + 1 == count { "Last Marker".to_owned() } else { with_marker(text) }
        };
        let row = |item: &Item| match item {
            Item::Section => action("Section", pick(editor::SECTIONS[camera.section].0)),
            Item::Add => action("Add Marker (M)", format!("{count} / {}", persist::PATH_POINTS)),
            Item::Marker => action("Marker", with_marker(pick(&format!("{} / {count}", chosen + 1)))),
            Item::Timeline => slider(
                "Timeline",
                format!("{:.1} / {total:.1} s", camera.preview.min(total)),
                slider_ratio(camera.preview, 0.0, total.max(0.1)),
            ),
            Item::Play => action("Play Shot (P)", ready()),
            Item::Undo => action("Undo", press()),
            Item::Update => action("Update Marker", with_marker(press())),
            Item::Delete => action("Delete Marker", with_marker(press())),
            Item::LegTime => {
                let time = if marker.leg.seconds > 0.0 {
                    format!("{:.1} s", marker.leg.seconds)
                } else {
                    "Auto".to_owned()
                };
                slider("Time to Next", onward(time), slider_ratio(marker.leg.seconds, 0.0, 30.0))
            }
            Item::Blend => action("Transition", onward(pick(editor::blend_name(marker.leg.blend)))),
            Item::Speed => action("Game Speed", onward(pick(&format!("{:.0}%", persist::SPEEDS[marker.speed] * 100.0)))),
            Item::LookAt => action("Look at Character", with_marker(on_off(marker.look_at))),
            Item::Shake => action("Camera Shake", onward(pick(persist::SHAKES[marker.shake].0))),
            Item::Filter => action("Filter", onward(pick(visuals::wash_name(marker.wash)))),
            Item::Blur => slider("Edge Blur", onward(marker.blur.to_string()), marker.blur as f32 / 10.0),
            Item::Shot => action("Quick Shot", pick(shots::NAMES[camera.shot])),
            Item::CreateShot => action("Create Shot", press()),
            Item::Duration => slider(
                "Auto Duration",
                format!("{:.0} s", value.path_duration),
                slider_ratio(value.path_duration, persist::DURATION_LIMITS.0, 60.0),
            ),
            Item::Delay => slider(
                "Start Delay",
                format!("{:.0} s", value.path_delay),
                slider_ratio(value.path_delay, persist::DELAY_LIMITS.0, persist::DELAY_LIMITS.1),
            ),
            Item::Ease => action("Smooth Start & Stop", on_off(value.path_smooth)),
            Item::Fade => action("Fade In & Out", on_off(value.fade)),
            Item::Title => {
                let title = value.title_text();
                action("Title Text", if title.is_empty() { press() } else { title.to_owned() })
            }
            Item::Video => action(
                "Video",
                pick(value.video.checked_sub(1).map_or("Off", |index| recorder::FORMATS[index].name)),
            ),
            Item::Slot => {
                let state = if persist::has_project(camera.slot) { "Saved" } else { "Empty" };
                action("Project Slot", pick(&format!("{} · {state}", camera.slot + 1)))
            }
            Item::SaveProject => action("Save Project", press()),
            Item::LoadProject => action("Load Project", press()),
            Item::Clear => action("Clear All Markers", with_marker(press())),
            Item::Export => action("Export to CSV", ready()),
            &Item::Replay(control) => {
                use replay::Control;
                let label = match control {
                    Control::Record => "Record (Num *)",
                    Control::Moment => "Moment",
                    Control::Play => "Play Recording",
                    Control::WithShot => "Play With Shot",
                    Control::Exit => "Exit Replay",
                    Control::Discard => "Discard Recording",
                };
                match replay::value(control) {
                    (text, Some(ratio)) => slider(label, text, ratio),
                    (text, None) => action(label, text),
                }
            }
        };
        editor::items(camera.section).iter().map(row).collect()
    };
    let shown = |(label, value, ratio)| menu_ui::Row { label, value, ratio, custom: false, slider: true };
    let visual_row = |(label, value, ratio): visuals::Shown| menu_ui::Row {
        label,
        value,
        ratio: ratio.unwrap_or(0.0),
        custom: false,
        slider: ratio.is_some(),
    };
    let mut rows: Vec<menu_ui::Row> = match camera.menu_page {
        PAGE_CAMERA => camera_rows().into(),
        PAGE_TOOLS => tool_rows().into(),
        PAGE_SCENE => scene::rows()
            .into_iter()
            .map(|(label, value)| menu_ui::Row { label, value, ratio: 0.0, custom: false, slider: false })
            .collect(),
        PAGE_PATH => path_rows(),
        PAGE_VISUALS => visuals::rows().into_iter().map(visual_row).collect(),
        _ => world::weather_rows()
            .into_iter()
            .chain(world::time_rows())
            .chain(world::crowd_rows())
            .map(shown)
            .collect(),
    };
    // Long lists scroll to keep the selected row in view.
    let mut selected = camera.selected_setting;
    let mut position = None;
    if camera.menu_page != PAGE_CAMERA {
        let count = rows.len();
        let first = first_visible(selected, count, VISIBLE_ROWS);
        position = Some((selected + 1, count));
        selected -= first;
        rows = rows.into_iter().skip(first).take(VISIBLE_ROWS).collect();
    }
    let title = camera.typing_title.then(saved);
    let menu = menu_ui::Menu {
        rows,
        page: camera.menu_page,
        selected,
        position,
        typing: if let Some(title) = &title {
            Some(title.title_text())
        } else {
            camera
                .editing_value
                .then(|| core::str::from_utf8(&camera.edit_buffer[..camera.edit_len]).unwrap_or(""))
        },
        help: match camera.menu_page {
            PAGE_PATH => Some(editor_item(camera).help()),
            PAGE_SCENE => Some(scene::help(camera.selected_setting)),
            _ => None,
        },
    };
    menu_ui::draw(&menu, raw_mouse::window_aspect(), camera.menu_fade);
}

fn update_photo(camera: &CameraState) {
    let clear = !camera.menu_open && camera.menu_fade <= 0.0;
    let Some(outcome) = photo::update(clear, visuals::has_layers()) else {
        return;
    };
    match outcome {
        Ok(file) => {
            vicehook::log(&format!("SCARLETT: Photo saved to {}", file.display()));
            vicehook::notify("SCARLETT: Photo saved to Pictures\\Scarlett");
        }
        Err(reason) => vicehook::notify(&format!("SCARLETT: {reason}")),
    }
}

/// Records while the path is moving, with the menu fully gone.
fn update_recording(camera: &mut CameraState) {
    let Some(elapsed) = camera.playing else {
        recorder::stop();
        stop_preload(camera);
        return;
    };
    let value = saved();
    if let Some(format) = value.video.checked_sub(1) {
        if !camera.recording_started && elapsed >= value.path_delay && camera.menu_fade <= 0.0 {
            camera.recording_started = true;
            if let Err(reason) = recorder::start(raw_mouse::game_window(), format) {
                vicehook::notify(&format!("SCARLETT: {reason}"));
            }
        }
    }
}

fn stop_preload(camera: &mut CameraState) {
    if camera.preload.take().is_some() {
        STREAMING::NEW_LOAD_SCENE_STOP();
    }
}

/// Puts the world back to normal speed, if a path or a recording slowed it.
fn restore_speed(camera: &mut CameraState) {
    if camera.slowed {
        MISC::SET_TIME_SCALE(1.0);
        camera.slowed = false;
    }
}

/// Says where a video went, or why there isn't one. Runs every tick, since a
/// file can finish saving after freecam has been turned off.
fn report_recording() {
    match recorder::take_result() {
        Some(Ok(video)) => {
            vicehook::log(&format!("SCARLETT: Recorded {}", video.details));
            vicehook::notify(&format!("SCARLETT: Video saved to {}", video.file.display()));
        }
        Some(Err(reason)) => {
            vicehook::log(&format!("SCARLETT: Recording failed: {reason}"));
            vicehook::notify(&format!("SCARLETT: Recording failed: {reason}"));
        }
        None => {}
    }
}

/// Manual flight: applies this tick's input to the camera.
fn fly(camera: &mut CameraState, (mouse_x, mouse_y): (i32, i32), delta_seconds: f32) {
    // Input changes the targets; the rendered pose eases toward them below.
    // With the menu open the arrow keys belong to it.
    let arrows = !camera.menu_open;
    let precision = if vicehook::key_down(VK_MENU) { PRECISION_SCALE } else { 1.0 };
    let target = &mut camera.target_orientation;
    let look_step = LOOK_SPEED_DEGREES.to_radians() * delta_seconds * precision;
    if arrows && vicehook::key_down(VK_UP) {
        target.pitch += look_step;
    }
    if arrows && vicehook::key_down(VK_DOWN) {
        target.pitch -= look_step;
    }
    if arrows && vicehook::key_down(VK_LEFT) {
        target.yaw += look_step;
    }
    if arrows && vicehook::key_down(VK_RIGHT) {
        target.yaw -= look_step;
    }

    // The mouse is already a distance moved; a stick is a rate, so scale it by time.
    let (yaw_delta, pitch_delta) = if mouse_x != 0 || mouse_y != 0 {
        mouse_counts_to_radians(mouse_x, mouse_y, camera.look_sensitivity)
    } else {
        stick_to_radians(read_look_input(), delta_seconds, camera.look_sensitivity)
    };
    apply_look(target, yaw_delta * precision, pitch_delta * precision);

    let roll_step = ROLL_SPEED_DEGREES.to_radians() * delta_seconds * precision;
    if vicehook::key_down(VK_Q) {
        target.roll -= roll_step;
    }
    if vicehook::key_down(VK_E) {
        target.roll += roll_step;
    }

    // R removes tilt only; the view direction stays where it is.
    if vicehook::key_down(VK_R) {
        target.roll = 0.0;
    }

    // Yaw is deliberately not wrapped here: wrapping would make smoothing spin
    // the long way round when crossing north.
    let max_pitch = MAX_PITCH_DEGREES.to_radians();
    target.pitch = target.pitch.clamp(-max_pitch, max_pitch);
    target.roll = target.roll.clamp(-MAX_ROLL_RADIANS, MAX_ROLL_RADIANS);

    let target = *target;
    let orientation = &mut camera.pose.orientation;
    // Mouse input updates the target, then the rendered camera eases toward it.
    // This keeps fast mouse movement responsive without snapping the view each tick.
    let ease = |current, goal| smooth_toward(current, goal, LOOK_SMOOTHING, delta_seconds);
    orientation.yaw = ease(orientation.yaw, target.yaw);
    orientation.pitch = ease(orientation.pitch, target.pitch);
    orientation.roll = ease(orientation.roll, target.roll);
    wrap_yaw(&mut orientation.yaw, &mut camera.target_orientation.yaw);

    let boost = if vicehook::key_down(VK_SHIFT) { camera.boost_multiplier } else { 1.0 };
    let glide = |current, goal| smooth_toward(current, goal, MOVE_SMOOTHING, delta_seconds);
    camera.movement = MoveInput {
        forward: glide(camera.movement.forward, key_axis(VK_W, VK_S)),
        right: glide(camera.movement.right, key_axis(VK_D, VK_A)),
        up: glide(camera.movement.up, key_axis(VK_SPACE, VK_CONTROL)),
    };
    camera.speed = glide(camera.speed, camera.move_speed * boost * precision);
    translate_local(&mut camera.pose, camera.movement, camera.speed, delta_seconds);

    let fov_step = FOV_SPEED_DEGREES * delta_seconds;
    if vicehook::key_down(VK_Z) {
        camera.target_fov_degrees = (camera.target_fov_degrees - fov_step).clamp(MIN_FOV_DEGREES, MAX_FOV_DEGREES);
    }
    if vicehook::key_down(VK_C) {
        camera.target_fov_degrees = (camera.target_fov_degrees + fov_step).clamp(MIN_FOV_DEGREES, MAX_FOV_DEGREES);
    }
    camera.fov_degrees = smooth_toward(
        camera.fov_degrees, camera.target_fov_degrees, FOV_SMOOTHING, delta_seconds,
    );
    camera.pose.vertical_fov_radians = camera.fov_degrees.to_radians();
}

fn update_freecam(state: &mut Option<CameraState>, delta_seconds: f32) {
    if state.is_none() {
        if numpad_delete_pressed() {
            enable_freecam(state);
        }
        return;
    }

    let mut toggle_off = numpad_delete_pressed();

    let Some(snapshot) = *state else {
        return;
    };
    if !CAM::DOES_CAM_EXIST(snapshot.handle)
        || !snapshot.player.valid()
        || !ENTITY::DOES_ENTITY_EXIST(snapshot.player)
    {
        cleanup(state);
        vicehook::notify("SCARLETT: Camera or player was lost; restored");
        return;
    }

    block_game_controls(snapshot.menu_open);

    // While typing, the keypad's "." is a decimal point, not the freecam toggle.
    if toggle_off && snapshot.editing_value {
        if let Some(camera) = state.as_mut() {
            append_edit_char(camera, b'.');
        }
        toggle_off = false;
    }

    if toggle_off {
        cleanup(state);
        vicehook::notify("SCARLETT: Freecam disabled");
        return;
    }

    let enter = raw_mouse::take_numpad_enter_pressed();

    raw_mouse::update_context();

    let Some(camera) = state.as_mut() else {
        return;
    };

    // While typing, Enter belongs to the value editor.
    camera.enter_guard = (camera.enter_guard - delta_seconds).max(0.0);
    // Not read while typing, so a "p" reaches the title.
    let play_key = !camera.editing_value && vicehook::key_pressed(VK_P);
    if camera.playing.is_some() {
        // Either key stops the path where it is.
        if enter || play_key {
            camera.playing = None;
        }
    } else if play_key {
        start_playback(camera);
    } else if enter && !camera.editing_value && camera.enter_guard <= 0.0 {
        camera.menu_open = !camera.menu_open;
        discard_menu_presses();
        // Saved on closing too, in case the game exits while freecam is on.
        if !camera.menu_open {
            (camera.typing_title, camera.editing_value) = (false, false);
            save_settings(camera);
        }
    }
    fly_hotkeys(camera);
    camera.menu_fade = menu_ui::step_fade(camera.menu_fade, camera.menu_open, delta_seconds);
    if camera.menu_open {
        update_settings_menu(camera, delta_seconds);
    }
    // Under the menu, so the menu stays readable.
    // The guide grid stays off the screen while a path plays or a photo is taken.
    let guides_off = camera.playing.is_some() || photo::busy();
    let editing = camera.menu_open && camera.menu_page == PAGE_PATH && camera.playing.is_none();
    let item = editing.then(|| editor_item(camera));
    if camera.playing.is_some() || item == Some(editor::Item::Timeline) {
        visuals::draw_marker_look(camera.wash, camera.blur);
    } else if matches!(item, Some(editor::Item::Filter | editor::Item::Blur)) {
        let value = saved();
        let count = playback::point_count(&value);
        if count > 0 {
            let marker = value.markers[camera.marker.min(count - 1)];
            visuals::draw_marker_look(marker.wash, marker.blur);
        }
    }
    visuals::draw(raw_mouse::window_aspect(), guides_off);
    if camera.playing.is_none() {
        (camera.fade, camera.title_opacity) = (0.0, 0.0);
    }
    if editing && !photo::busy() {
        draw_editor_guides(camera);
    }
    if camera.title_opacity > 0.0 {
        editor::draw_title(saved().title_text(), camera.title_opacity);
    }
    editor::draw_fade(camera.fade);
    if camera.show_controls && camera.playing.is_none() && !photo::busy() {
        controls::draw(raw_mouse::window_aspect());
    }
    // Drawn while open and while fading out. The camera stays under control.
    if camera.menu_fade > 0.0 {
        draw_settings_menu(camera);
    }

    blips::update(delta_seconds);
    // The game can make the character visible again on its own.
    if camera.player_hidden {
        ENTITY::SET_ENTITY_VISIBLE(camera.player, false);
    }

    editor_hotkeys(camera);

    // Taken every tick so movement made during playback isn't applied after it.
    let mouse = raw_mouse::take();
    match camera.playing {
        Some(elapsed) => play(camera, elapsed, delta_seconds),
        None if camera.typing_title => {}
        None => fly(camera, mouse, delta_seconds),
    }
    update_recording(camera);
    if camera.playing.is_none() {
        replay::end_shot();
    }
    update_speed(camera);
    update_photo(camera);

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

    let rotation = pose_rotation_to_native(camera.pose.orientation);
    let position = game_vector(position);
    CAM::SET_CAM_COORD(camera.handle, position, false);
    CAM::SET_CAM_ROT(camera.handle, rotation, ROT_ORDER_YXZ, false);
    CAM::SET_CAM_FOV(camera.handle, camera.fov_degrees);
    STREAMING::SET_FOCUS_POS_AND_VEL(position, game_vector(velocity));
}

/// Replay records with freecam off as well as on.
fn update_replay(delta_seconds: f32) {
    let player = PLAYER::PLAYER_PED_ID();
    // While typing, keys belong to the text.
    let state = *lock_state();
    let typing = state.is_some_and(|camera| camera.editing_value);
    if vicehook::key_pressed(VK_MULTIPLY) && !typing {
        replay::toggle_recording(player, state.is_some());
    }
    replay::tick(delta_seconds, player);
    if let Some(seconds) = replay::recorded_seconds() {
        editor::draw_recording(seconds);
    }
}

fn run_camera_loop() {
    vicehook::log("SCARLETT: Rust freecam adapter loaded");
    vicehook::notify(&format!("SCARLETT {BUILD} Ready - press Num Delete for freecam"));

    let mut previous_frame = Instant::now();
    loop {
        let now = Instant::now();
        let delta_seconds = now
            .duration_since(previous_frame)
            .as_secs_f32()
            .min(MAX_FRAME_SECONDS);
        previous_frame = now;

        update_release(delta_seconds);
        report_recording();
        world::tick();
        scene::tick();
        update_replay(delta_seconds);
        update_freecam(&mut lock_state(), delta_seconds);
        vicehook::wait(0);
    }
}

fn main() {
    if std::panic::catch_unwind(run_camera_loop).is_err() {
        cleanup(&mut lock_state());
        release_now();
        vicehook::log("SCARLETT: Freecam loop panicked; camera restored");
    }
}

unsafe extern "C" fn script_entry() {
    vicehook::run_script(main);
}

unsafe extern "C" fn on_unload() {
    cleanup(&mut lock_state());
    release_now();
    world::release();
    // The recorder thread must be gone before the plugin is.
    recorder::shutdown();
    vicehook::log("SCARLETT: Camera restored before plugin reload");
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
    fn no_look_input_produces_no_rotation() {
        assert_eq!(look_input_to_radians(0.0, 0.0, 1.0), (0.0, 0.0));
    }
    #[test]
    fn look_input_is_scaled_and_bad_values_are_bounded() {
        let (x, y) = look_input_to_radians(1.0, -1000.0, 1.0);
        assert!((x - LOOK_DEGREES_PER_INPUT_UNIT.to_radians()).abs() < 1e-6);
        assert!((y + MAX_LOOK_INPUT * LOOK_DEGREES_PER_INPUT_UNIT.to_radians()).abs() < 1e-6);
        assert_eq!(look_input_to_radians(f32::NAN, f32::INFINITY, 1.0), (0.0, 0.0));
    }
    #[test]
    fn mouse_counts_turn_in_the_direction_moved() {
        let (x, y) = mouse_counts_to_radians(100, -100, 1.0);
        assert!((x - 100.0 * MOUSE_RADIANS_PER_COUNT).abs() < 1e-6);
        assert!((y + 100.0 * MOUSE_RADIANS_PER_COUNT).abs() < 1e-6);
    }
    #[test]
    fn stick_turn_speed_does_not_depend_on_frame_rate() {
        let at_30 = stick_to_radians((1.0, 0.0), 1.0 / 30.0, 1.0).0;
        let at_60 = stick_to_radians((1.0, 0.0), 1.0 / 60.0, 1.0).0;
        assert!((at_30 - 2.0 * at_60).abs() < 1e-6);
    }
    #[test]
    fn wrapping_yaw_keeps_the_gap_to_the_target() {
        let (mut current, mut target) = (20.0, 20.5);
        wrap_yaw(&mut current, &mut target);
        assert!(current.abs() < core::f32::consts::TAU);
        assert!((target - current - 0.5).abs() < 1e-5);
    }
    #[test]
    fn player_is_released_when_ground_loads_or_after_the_timeout() {
        assert!(!ready_to_release(0.1, true));
        assert!(!ready_to_release(2.0, false));
        assert!(ready_to_release(MIN_RELEASE_SECONDS, true));
        assert!(ready_to_release(MAX_RELEASE_SECONDS, false));
    }
    #[test]
    fn gta_vi_camera_rotation_round_trips_in_radians() {
        let native = Vector3::new(0.25, -0.5, 1.0);
        let pose = native_rotation_to_pose(native);
        assert!((pose.pitch - 0.25).abs() < 1e-6);
        assert!((pose.roll + 0.5).abs() < 1e-6);
        assert!((pose.yaw - 1.0).abs() < 1e-6);
        let output = pose_rotation_to_native(pose);
        assert!((output.x - 0.25).abs() < 1e-6);
        assert!((output.y + 0.5).abs() < 1e-6);
        assert!((output.z - 1.0).abs() < 1e-6);
    }
    #[test]
    fn freecam_blocks_camera_keys_without_disabling_unrelated_hotkeys() {
        assert_eq!(VH_BLOCK_PAD_NAV, 2);
        assert!(CAMERA_CONTROL_KEYS.contains(&VK_RETURN));
        assert!(CAMERA_CONTROL_KEYS.contains(&VK_NUMPAD_DECIMAL));
        assert!(!CAMERA_CONTROL_KEYS.contains(&0x78)); // F9 remains available to the game.
    }
    #[test]
    fn slider_ranges_match_requested_limits() {
        assert_eq!(MAX_MOVE_SPEED, 100.0);
        assert_eq!(MAX_LOOK_SENSITIVITY, 5.0);
        assert_eq!(MAX_BOOST_MULTIPLIER, 10.0);
        assert_eq!(slider_ratio(200.0, MIN_MOVE_SPEED, MAX_MOVE_SPEED), 1.0);
        assert_eq!(slider_ratio(8.0, MIN_LOOK_SENSITIVITY, MAX_LOOK_SENSITIVITY), 1.0);
    }
    #[test]
    fn long_lists_scroll_with_the_selection() {
        assert_eq!(first_visible(0, 13, 6), 0);
        assert_eq!(first_visible(7, 13, 6), 4);
        assert_eq!(first_visible(12, 13, 6), 7);
        assert_eq!(first_visible(2, 4, 6), 0);
    }
    #[test]
    fn up_and_down_select_in_opposite_directions() {
        assert_eq!(next_setting(0, true, 3), 2);
        assert_eq!(next_setting(0, false, 3), 1);
        assert_eq!(next_setting(next_setting(1, true, 3), false, 3), 1);
        assert_eq!(next_setting(1, false, 2), 0);
    }
    #[test]
    fn a_held_arrow_repeats_after_a_delay() {
        let mut timer = 0.0;
        assert!(repeat_step(&mut timer, true, true, 0.02));
        assert!(!repeat_step(&mut timer, false, true, 0.02));
        assert!(repeat_step(&mut timer, false, true, REPEAT_DELAY_SECONDS));
        assert!(repeat_step(&mut timer, false, true, REPEAT_INTERVAL_SECONDS));
        assert!(!repeat_step(&mut timer, false, false, 1.0));
    }
    #[test]
    fn arrows_do_not_snap_a_typed_value_back() {
        assert_eq!(step_value(150.0, 1.0, 2.0, 100.0), 150.0);
        assert_eq!(step_value(150.0, -1.0, 2.0, 100.0), 149.0);
        assert_eq!(step_value(100.0, 1.0, 2.0, 100.0), 100.0);
        assert_eq!(step_value(2.0, -1.0, 2.0, 100.0), 2.0);
    }
    #[test]
    fn typed_values_can_exceed_slider_ranges() {
        assert_eq!(parse_custom_setting_value("150"), Some(150.0));
        assert_eq!(parse_custom_setting_value("7.5"), Some(7.5));
        assert_eq!(parse_custom_setting_value("25"), Some(25.0));
        assert_eq!(parse_custom_setting_value("0"), None);
        assert_eq!(parse_custom_setting_value("-0.5"), None);
        assert_eq!(parse_custom_setting_value("NaN"), None);
        assert_eq!(parse_custom_setting_value("inf"), None);
    }
    #[test]
    fn gameplay_controls_use_hashed_names() {
        assert_eq!(GAMEPLAY_CONTROL_NAMES.len(), 26);
        assert!(GAMEPLAY_CONTROL_NAMES.contains(&"INPUT_ATTACK"));
        assert!(GAMEPLAY_CONTROL_NAMES.contains(&"INPUT_AIM"));
        assert!(GAMEPLAY_CONTROL_NAMES.contains(&"INPUT_MOVE_LR"));
        assert_ne!(joaat("INPUT_ATTACK"), joaat("INPUT_AIM"));
        assert_eq!(joaat("adder"), 0xB779_A091);
    }
    #[test]
    fn numpad_decimal_is_the_toggle_key() {
        assert_eq!(VK_NUMPAD_DECIMAL,0x6E);
        assert_eq!(VK_RETURN, 0x0D);
        assert_eq!(NUMPAD_DELETE_SCAN_CODE,0x53);
    }
}
