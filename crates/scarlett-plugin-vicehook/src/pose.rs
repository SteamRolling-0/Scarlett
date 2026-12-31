//! Records and replays the character's full pose, bone by bone.
//!
//! Once a frame the game builds each skeleton's pose from its animation: one
//! function (the pass) works through the skeleton and calls another (the fetch)
//! for each bone's local turn, position and scale. Both are found and hooked
//! the way ViceHook's own bone code does it (src/pose.cpp, game build
//! 1.0.2.1). Nothing is touched until the first recording.
//!
//! The hooks run on the game's threads, so they only read and write plain
//! atomics: no locks and no allocation.

use core::ffi::{c_char, c_void};
use std::cell::Cell;
use std::sync::atomic::{AtomicI64, AtomicPtr, AtomicU32, AtomicU8, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard};

use vicehook::{sys, Entity};

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleExA(flags: u32, name: *const c_char, module: *mut *mut c_void) -> i32;
    fn VirtualAlloc(address: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    fn VirtualProtect(address: *mut c_void, size: usize, protect: u32, old: *mut u32) -> i32;
    fn FlushInstructionCache(process: *mut c_void, address: *const c_void, size: usize) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
}

const ENTITY_REF: &core::ffi::CStr = c"56 48 83 EC 20 E8 ? ? ? ? 48 85 C0 74 1E 48 89 C6 48 8B 00 BA 59 16 82 94 48 89 F1 FF 50 08 84 C0 74 09 48 89 F0";
const SKELETON: &core::ffi::CStr = c"56 48 83 EC 20 48 89 CE E8 43 00 00 00 48 85 C0 74 1E 48 8B 88 70 01 00 00 48 8B 90 A0 01 00 00 E8 ? ? ? ? 48 85 C0 74 06 48 83 C4 20 5E C3 48 8B 8E F0 00 00 00";
const POSE_PASS: &core::ffi::CStr = c"41 57 41 56 41 55 41 54 56 57 55 53 48 81 EC 28 01 00 00 C5 78 29 9C 24 10 01 00 00 C5 78 29 94 24 00 01 00 00 C5 78 29 8C 24 F0 00 00 00 C5 78 29 84 24 E0 00 00 00 C5 F8 29 BC 24 D0 00 00 00 C5 F8 29 B4 24 C0 00 00 00 8B 41 14 4C 89 44 24 68 48 89 94 24 80 00 00 00 48 89 44 24 60 48 85 C0 0F 84 ? ? ? ? 8B 81 D8 01 00 00";
const POSE_LOCAL: &core::ffi::CStr = c"41 0F B7 40 02 C5 E1 76 DB 25 FF 7F 00 00 C5 F9 6F 04 82 41 0F B7 00 25 FF 7F 00 00 C5 F9 6F 0C 82 41 0F B7 40 04 C5 F9 76 E3 25 FF 7F 00 00";
/// Where in the pass the fetch is called.
const FETCH_CALL: usize = 0x251;

/// A bone's local pose: turn (x, y, z, w), position, scale, each in 16 bytes.
const WORDS: usize = 12;
type Bone = [f32; WORDS];
const MOST_BONES: usize = 1024;
const MOST_PARTS: usize = 8;
const RECORD_SIZE: usize = 0x50;
/// Seconds between recorded poses, and the longest recording.
const INTERVAL: f32 = 1.0 / 30.0;
const MOST_FRAMES: usize = 60 * 30 + 1;

const OFF: u8 = 0;
const WATCH: u8 = 1;
const WRITE: u8 = 2;

type PassFn = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void);
type LocalFn = unsafe extern "C" fn(*mut f32, *const c_void, *const u16, *const u8);

static ORIGINAL_PASS: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static FETCH: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static MODE: AtomicU8 = AtomicU8::new(OFF);
/// The skeleton being watched or written.
static TARGET: AtomicUsize = AtomicUsize::new(0);
/// For each part of the skeleton: where its bone records start, and how many.
static PART_BASE: [AtomicUsize; MOST_PARTS] = [const { AtomicUsize::new(0) }; MOST_PARTS];
static PART_BONES: [AtomicUsize; MOST_PARTS] = [const { AtomicUsize::new(0) }; MOST_PARTS];
/// The latest pose seen, or the one to write.
static LIVE: [AtomicU32; MOST_BONES * WORDS] = [const { AtomicU32::new(0) }; MOST_BONES * WORDS];
static SEEN: [AtomicU8; MOST_BONES] = [const { AtomicU8::new(0) }; MOST_BONES];
/// Counted for the log.
static PASSES: AtomicUsize = AtomicUsize::new(0);
static FETCHES: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Set while this thread is building the watched skeleton.
    static BUILDING: Cell<bool> = const { Cell::new(false) };
}

unsafe extern "C" fn pass_detour(skeleton: *mut c_void, output: *mut c_void, places: *mut c_void) {
    let original = ORIGINAL_PASS.load(Acquire);
    let ours = MODE.load(Acquire) != OFF && skeleton as usize == TARGET.load(Relaxed);
    if ours {
        PASSES.fetch_add(1, Relaxed);
    }
    BUILDING.with(|building| building.set(ours));
    core::mem::transmute::<*mut c_void, PassFn>(original)(skeleton, output, places);
    BUILDING.with(|building| building.set(false));
}

/// The bone's number across all parts, from the address of its record.
fn bone_index(record: usize, parts: impl Iterator<Item = (usize, usize)>) -> Option<usize> {
    let mut before = 0;
    for (base, bones) in parts {
        if record >= base && record < base + bones * RECORD_SIZE {
            return Some(before + (record - base) / RECORD_SIZE).filter(|&index| index < MOST_BONES);
        }
        before += bones;
    }
    None
}

unsafe extern "C" fn fetch_detour(out: *mut f32, output: *const c_void, places: *const u16, record: *const u8) {
    core::mem::transmute::<*mut c_void, LocalFn>(FETCH.load(Acquire))(out, output, places, record);
    if !BUILDING.with(Cell::get) {
        return;
    }
    let parts = PART_BASE.iter().zip(&PART_BONES).map(|(base, bones)| (base.load(Relaxed), bones.load(Relaxed)));
    let Some(index) = bone_index(record as usize, parts) else {
        return;
    };
    FETCHES.fetch_add(1, Relaxed);
    let words = out.cast::<u32>();
    let slots = &LIVE[index * WORDS..(index + 1) * WORDS];
    match MODE.load(Relaxed) {
        WATCH => {
            for (at, slot) in slots.iter().enumerate() {
                slot.store(words.add(at).read_unaligned(), Relaxed);
            }
            SEEN[index].store(1, Relaxed);
        }
        // Only bones the recording has.
        WRITE if SEEN[index].load(Relaxed) != 0 => {
            for (at, slot) in slots.iter().enumerate() {
                words.add(at).write_unaligned(slot.load(Relaxed));
            }
        }
        _ => {}
    }
}

#[derive(Default)]
struct Found {
    entity_ref: usize,
    skeleton: usize,
}

struct Pose {
    hooks: Option<Result<Found, &'static str>>,
    frames: Vec<Vec<Bone>>,
    bones: usize,
    since_frame: f32,
    since_log: f32,
}

static POSE: Mutex<Pose> =
    Mutex::new(Pose { hooks: None, frames: Vec::new(), bones: 0, since_frame: 0.0, since_log: 0.0 });

fn pose() -> MutexGuard<'static, Pose> {
    POSE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn log(message: &str) {
    vicehook::log(&format!("SCARLETT POSE: {message}"));
}

fn find(pattern: &core::ffi::CStr, name: &'static str) -> Result<usize, &'static str> {
    let mut count = 0;
    let at = unsafe { sys::patternFind(pattern.as_ptr(), &mut count) };
    log(&format!("{name}: {count} match(es) at {at:p}"));
    if at.is_null() || count != 1 {
        return Err("This game version is not one the pose code knows");
    }
    Ok(at as usize)
}

/// The 4-byte offset a call at `call` needs to reach `target`, if it can.
fn call_offset(call: usize, target: usize) -> Option<i32> {
    i32::try_from(target as i64 - (call as i64 + 5)).ok()
}

/// Points the pass's call of the fetch at our own function. The fetch itself
/// cannot be hooked in the usual way.
unsafe fn redirect_fetch(call: usize, fetch: usize) -> Result<(), &'static str> {
    let mut bytes = [0_u8; 5];
    if sys::memRead(call as *const c_void, bytes.as_mut_ptr().cast(), 5) == 0 {
        return Err("The pose code could not be read");
    }
    let offset = i32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
    if bytes[0] != 0xE8 || (call as i64 + 5 + i64::from(offset)) as usize != fetch {
        return Err("The pose code is changed already (another mod is using it)");
    }
    // A short jump to anywhere, placed close enough for the call to reach.
    let step = 0x10000;
    let mut near = (call & !(step - 1)) - step;
    let mut stub = core::ptr::null_mut::<u8>();
    for _ in 0..0x7000 {
        // Reserve and commit, readable, writable and executable.
        stub = VirtualAlloc(near as *mut c_void, 0x1000, 0x3000, 0x40).cast();
        if !stub.is_null() {
            break;
        }
        near -= step;
    }
    if stub.is_null() {
        return Err("No memory near the pose code");
    }
    let detour: LocalFn = fetch_detour;
    stub.write(0x48); // mov rax, imm64
    stub.add(1).write(0xB8);
    stub.add(2).cast::<u64>().write_unaligned(detour as usize as u64);
    stub.add(10).write(0xFF); // jmp rax
    stub.add(11).write(0xE0);
    FlushInstructionCache(GetCurrentProcess(), stub.cast(), 12);
    let relative = call_offset(call, stub as usize).ok_or("No memory near the pose code")?;

    // Written in one aligned store, so a running thread sees old or new.
    let word = (call + 1) & !7;
    let shift = call + 1 - word;
    if shift > 4 {
        return Err("The pose call is not where it can be changed safely");
    }
    let mut old = 0;
    if VirtualProtect(call as *mut c_void, 5, 0x40, &mut old) == 0 {
        return Err("The pose code could not be changed");
    }
    let slot = &*(word as *const AtomicI64);
    let mut value = slot.load(SeqCst).to_le_bytes();
    value[shift..shift + 4].copy_from_slice(&relative.to_le_bytes());
    slot.store(i64::from_le_bytes(value), SeqCst);
    VirtualProtect(call as *mut c_void, 5, old, &mut old);
    FlushInstructionCache(GetCurrentProcess(), call as *const c_void, 5);
    Ok(())
}

fn install() -> Result<Found, &'static str> {
    let entity_ref = find(ENTITY_REF, "entity_ref")?;
    let skeleton = find(SKELETON, "skeleton")?;
    let pass = find(POSE_PASS, "pose_pass")?;
    let fetch = find(POSE_LOCAL, "pose_local")?;
    FETCH.store(fetch as *mut c_void, Release);

    // Pinned, because the game's code will point into this module from now on.
    let mut module = core::ptr::null_mut();
    let here: PassFn = pass_detour;
    if unsafe { GetModuleHandleExA(1 | 4, here as usize as *const c_char, &mut module) } == 0 {
        return Err("Scarlett could not be kept loaded");
    }
    // The way back is written straight to where the detour reads it: the hook
    // is live before this call returns.
    let id = unsafe {
        sys::hookInstall(
            module.cast(),
            pass as *mut c_void,
            here as usize as *mut c_void,
            ORIGINAL_PASS.as_ptr(),
            core::ptr::null(),
            0,
        )
    };
    if id <= 0 {
        return Err("The pose code could not be hooked (another mod may be using it)");
    }
    unsafe { redirect_fetch(pass + FETCH_CALL, fetch) }?;
    log("hooks are in");
    Ok(Found { entity_ref, skeleton })
}

fn read<const N: usize>(address: usize) -> Option<[u8; N]> {
    let mut bytes = [0_u8; N];
    let ok = unsafe { sys::memRead(address as *const c_void, bytes.as_mut_ptr().cast(), N) };
    (ok != 0).then_some(bytes)
}

/// The game takes a pointer to the handle, on a 16-byte boundary.
#[repr(C, align(16))]
struct Handle(Entity);

/// Finds `ped`'s skeleton and points the hooks at it. Its bone count.
fn aim(found: &Found, ped: Entity) -> Option<usize> {
    type RefFn = unsafe extern "C" fn(*const Handle) -> *mut c_void;
    type SkeletonFn = unsafe extern "C" fn(*mut c_void) -> *mut u8;
    let handle = Handle(ped);
    let skeleton = unsafe {
        let entity = core::mem::transmute::<usize, RefFn>(found.entity_ref)(&handle);
        if entity.is_null() {
            return None;
        }
        core::mem::transmute::<usize, SkeletonFn>(found.skeleton)(entity) as usize
    };
    if skeleton == 0 {
        return None;
    }
    let parts = i32::from_le_bytes(read(skeleton + 0x14)?).clamp(0, MOST_PARTS as i32) as usize;
    let mut total = 0;
    for index in 0..MOST_PARTS {
        let (mut base, mut bones) = (0, 0);
        if index < parts {
            let part = u64::from_le_bytes(read(skeleton + 0x18 + index * 8)?) as usize;
            bones = usize::from(u16::from_le_bytes(read(part + 0x6C)?));
            base = u64::from_le_bytes(read(part + 0x28)?) as usize;
        }
        PART_BASE[index].store(base, Relaxed);
        PART_BONES[index].store(bones, Relaxed);
        total += bones;
    }
    TARGET.store(skeleton, Relaxed);
    Some(total.min(MOST_BONES))
}

/// Starts watching `ped`'s pose. Says why if it cannot.
pub fn start(ped: Entity) -> Result<(), &'static str> {
    let mut pose = pose();
    MODE.store(OFF, Release);
    pose.frames.clear();
    let hooks = pose.hooks.get_or_insert_with(install);
    let found = hooks.as_ref().map_err(|&reason| reason)?;
    for seen in &SEEN {
        seen.store(0, Relaxed);
    }
    let bones = aim(found, ped).ok_or("The character's skeleton was not found")?;
    log(&format!("recording a skeleton of {bones} bones"));
    pose.bones = bones;
    pose.since_frame = INTERVAL;
    PASSES.store(0, Relaxed);
    FETCHES.store(0, Relaxed);
    MODE.store(WATCH, Release);
    Ok(())
}

/// Call on every tick of a recording.
pub fn record(delta_seconds: f32, ped: Entity) {
    let mut pose = pose();
    if MODE.load(Relaxed) != WATCH {
        return;
    }
    if let Some(Ok(found)) = &pose.hooks {
        aim(found, ped);
    }
    pose.since_frame += delta_seconds;
    // Nothing to keep until the game has built the pose once.
    if FETCHES.load(Relaxed) == 0 {
        pose.since_frame = pose.since_frame.min(INTERVAL);
        return;
    }
    while pose.since_frame >= INTERVAL && pose.frames.len() < MOST_FRAMES {
        pose.since_frame -= INTERVAL;
        let frame = (0..pose.bones)
            .map(|bone| core::array::from_fn(|word| f32::from_bits(LIVE[bone * WORDS + word].load(Relaxed))))
            .collect();
        pose.frames.push(frame);
    }
}

pub fn stop_recording() {
    let pose = pose();
    MODE.store(OFF, Release);
    let seen = SEEN.iter().filter(|seen| seen.load(Relaxed) != 0).count();
    log(&format!(
        "kept {} poses; the game built this skeleton {} times and fetched {} bones; {seen} different bones",
        pose.frames.len(),
        PASSES.load(Relaxed),
        FETCHES.load(Relaxed),
    ));
}

/// Whether there is a pose to play back.
pub fn recorded() -> bool {
    !pose().frames.is_empty()
}

/// Between two bone poses, `along` from 0 to 1.
fn mix(a: &Bone, b: &Bone, along: f32) -> Bone {
    // A turn and its negative are the same turn; go the short way.
    let dot: f32 = (0..4).map(|i| a[i] * b[i]).sum();
    let side = if dot < 0.0 { -1.0 } else { 1.0 };
    let mut out: Bone =
        core::array::from_fn(|i| a[i] + (b[i] * if i < 4 { side } else { 1.0 } - a[i]) * along);
    let size = (0..4).map(|i| out[i] * out[i]).sum::<f32>().sqrt();
    if size > 1e-6 {
        out[..4].iter_mut().for_each(|value| *value /= size);
    }
    // Spare words are kept exactly as they were.
    (out[7], out[11]) = (a[7], a[11]);
    out
}

/// Holds `ped` in the pose recorded `seconds` in.
pub fn play(seconds: f32, ped: Entity, delta_seconds: f32) {
    let mut pose = pose();
    let Some(last) = pose.frames.len().checked_sub(1) else {
        return;
    };
    let Some(Ok(found)) = &pose.hooks else {
        return;
    };
    if aim(found, ped).is_none() {
        return;
    }
    let moment = (seconds / INTERVAL).clamp(0.0, last as f32);
    let index = (moment.floor() as usize).min(last);
    let along = moment - index as f32;
    for (bone, (a, b)) in pose.frames[index].iter().zip(&pose.frames[(index + 1).min(last)]).enumerate() {
        for (word, value) in mix(a, b, along).into_iter().enumerate() {
            LIVE[bone * WORDS + word].store(value.to_bits(), Relaxed);
        }
    }
    MODE.store(WRITE, Release);

    pose.since_log += delta_seconds;
    if pose.since_log >= 2.0 {
        pose.since_log = 0.0;
        log(&format!("replaying: {} passes, {} bones so far", PASSES.load(Relaxed), FETCHES.load(Relaxed)));
    }
}

/// Gives the character's animation back.
pub fn release() {
    MODE.store(OFF, Release);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bones_are_numbered_across_parts() {
        let parts = [(0x1000, 2), (0x8000, 3)];
        let index = |record| bone_index(record, parts.into_iter());
        assert_eq!(index(0x1000), Some(0));
        assert_eq!(index(0x1000 + RECORD_SIZE), Some(1));
        assert_eq!(index(0x8000 + 2 * RECORD_SIZE), Some(4));
        assert_eq!(index(0x1000 + 2 * RECORD_SIZE), None);
        assert_eq!(index(0x10), None);
    }

    #[test]
    fn poses_mix_the_short_way_round() {
        let a = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0];
        let mut b = a;
        (b[3], b[4]) = (-1.0, 2.0);
        let half = mix(&a, &b, 0.5);
        assert!((half[3] - 1.0).abs() < 1e-5);
        assert_eq!(half[4], 1.0);
    }

    #[test]
    fn a_call_reaches_only_what_is_close() {
        assert_eq!(call_offset(0x1000, 0x1005), Some(0));
        assert_eq!(call_offset(0x10000, 0x8000), Some(-0x8005));
        assert_eq!(call_offset(0x1000, 0x2_0000_0000), None);
    }
}
