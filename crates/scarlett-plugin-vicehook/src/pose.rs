//! Records and replays the full poses of the nearest characters, bone by bone.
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

use vicehook::natives::ENTITY;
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

const MOST_BONES: usize = 1024;
const MOST_PARTS: usize = 8;
const RECORD_SIZE: usize = 0x50;
/// Characters whose poses are kept, the player among them.
pub const SLOTS: usize = 8;
/// What is kept and written back: a bone's turn and position, never its scale.
const KEPT: usize = 7;
type Kept = [f32; KEPT];
/// Least seconds between recorded poses.
const INTERVAL: f32 = 1.0 / 30.0;

const OFF: u8 = 0;
const WATCH: u8 = 1;
const WRITE: u8 = 2;

type PassFn = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void);
type LocalFn = unsafe extern "C" fn(*mut f32, *const c_void, *const u16, *const u8);

static ORIGINAL_PASS: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static FETCH: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static MODE: AtomicU8 = AtomicU8::new(OFF);

/// One watched skeleton, shared with the hooks.
struct Slot {
    /// The skeleton's address, or 0.
    target: AtomicUsize,
    /// The bone records of its body; further parts are clothing and the like.
    body_base: AtomicUsize,
    body_bones: AtomicUsize,
    /// How many bones the last build fetched.
    fetched: AtomicUsize,
    /// Which record each fetch of a build was for, in order.
    records: [AtomicUsize; MOST_BONES],
    /// The latest pose seen, or the one to write.
    live: [AtomicU32; MOST_BONES * KEPT],
    passes: AtomicUsize,
}

static SLOT: [Slot; SLOTS] = [const {
    Slot {
        target: AtomicUsize::new(0),
        body_base: AtomicUsize::new(0),
        body_bones: AtomicUsize::new(0),
        fetched: AtomicUsize::new(0),
        records: [const { AtomicUsize::new(0) }; MOST_BONES],
        live: [const { AtomicU32::new(0) }; MOST_BONES * KEPT],
        passes: AtomicUsize::new(0),
    }
}; SLOTS];

thread_local! {
    /// The slot this thread is building, plus one; 0 for none.
    static BUILDING: Cell<usize> = const { Cell::new(0) };
    /// How many bones it has fetched so far.
    static CURSOR: Cell<usize> = const { Cell::new(0) };
}

unsafe extern "C" fn pass_detour(skeleton: *mut c_void, output: *mut c_void, places: *mut c_void) {
    let original = ORIGINAL_PASS.load(Acquire);
    let ours = (MODE.load(Acquire) != OFF)
        .then(|| SLOT.iter().position(|slot| slot.target.load(Relaxed) == skeleton as usize))
        .flatten();
    BUILDING.with(|building| building.set(ours.map_or(0, |index| index + 1)));
    CURSOR.with(|cursor| cursor.set(0));
    core::mem::transmute::<*mut c_void, PassFn>(original)(skeleton, output, places);
    if let Some(slot) = ours.and_then(|index| SLOT.get(index)) {
        slot.passes.fetch_add(1, Relaxed);
        slot.fetched.store(CURSOR.with(Cell::get).min(MOST_BONES), Relaxed);
    }
    BUILDING.with(|building| building.set(0));
}

/// Where a record is in the recorded order: at `expected` unless the game
/// fetched in another order this time.
fn place_of(records: &[AtomicUsize], record: usize, expected: usize) -> Option<usize> {
    let at = |index: usize| records.get(index).is_some_and(|slot| slot.load(Relaxed) == record);
    if at(expected) {
        return Some(expected);
    }
    (0..records.len()).find(|&index| at(index))
}

unsafe extern "C" fn fetch_detour(out: *mut f32, output: *const c_void, places: *const u16, record: *const u8) {
    core::mem::transmute::<*mut c_void, LocalFn>(FETCH.load(Acquire))(out, output, places, record);
    let Some(slot) = BUILDING.with(Cell::get).checked_sub(1).and_then(|index| SLOT.get(index)) else {
        return;
    };
    let order = CURSOR.with(|cursor| {
        let order = cursor.get();
        cursor.set(order + 1);
        order
    });
    if order >= MOST_BONES {
        return;
    }
    let record = record as usize;
    let words = out.cast::<u32>();
    // Turn is words 0 to 3, position 4 to 6.
    match MODE.load(Relaxed) {
        WATCH => {
            slot.records[order].store(record, Relaxed);
            for at in 0..KEPT {
                slot.live[order * KEPT + at].store(words.add(at).read_unaligned(), Relaxed);
            }
        }
        WRITE => {
            let Some(index) = place_of(&slot.records, record, order) else {
                return;
            };
            // Only the body's bones are moved; moving clothing's stretches it.
            let base = slot.body_base.load(Relaxed);
            let body = record >= base && record < base + slot.body_bones.load(Relaxed) * RECORD_SIZE;
            for at in 0..if body { KEPT } else { 4 } {
                words.add(at).write_unaligned(slot.live[index * KEPT + at].load(Relaxed));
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

struct Clip {
    ped: Entity,
    records: Vec<usize>,
    /// (seconds into the recording, a pose).
    frames: Vec<(f32, Vec<Kept>)>,
}

struct Pose {
    hooks: Option<Result<Found, &'static str>>,
    clips: Vec<Clip>,
    last_frame: f32,
    since_log: f32,
}

static POSE: Mutex<Pose> =
    Mutex::new(Pose { hooks: None, clips: Vec::new(), last_frame: -1.0, since_log: 0.0 });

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

/// Finds `ped`'s skeleton and points a slot at it. Its number of parts and bones.
fn aim(found: &Found, ped: Entity, slot: &Slot) -> Option<(usize, usize)> {
    type RefFn = unsafe extern "C" fn(*const Handle) -> *mut c_void;
    type SkeletonFn = unsafe extern "C" fn(*mut c_void) -> *mut u8;
    // The slot keeps its target while this runs: clearing it first would let a
    // build on another thread slip through with the game's own animation.
    if !ENTITY::DOES_ENTITY_EXIST(ped) {
        slot.target.store(0, Relaxed);
        return None;
    }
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
    for index in 0..parts {
        let part = u64::from_le_bytes(read(skeleton + 0x18 + index * 8)?) as usize;
        let bones = usize::from(u16::from_le_bytes(read(part + 0x6C)?));
        if index == 0 {
            slot.body_base.store(u64::from_le_bytes(read(part + 0x28)?) as usize, Relaxed);
            slot.body_bones.store(bones, Relaxed);
        }
        total += bones;
    }
    slot.target.store(skeleton, Relaxed);
    Some((parts, total))
}

/// Starts watching the poses of the first of `peds`. Says why if it cannot.
pub fn start(peds: &[Entity]) -> Result<(), &'static str> {
    let mut pose = pose();
    MODE.store(OFF, Release);
    pose.clips.clear();
    let pose = &mut *pose;
    let found = pose.hooks.get_or_insert_with(install).as_ref().map_err(|&reason| reason)?;
    for slot in &SLOT {
        slot.target.store(0, Relaxed);
        slot.fetched.store(0, Relaxed);
        slot.passes.store(0, Relaxed);
    }
    for &ped in peds.iter().take(SLOTS) {
        let Some((parts, bones)) = aim(found, ped, &SLOT[pose.clips.len()]) else {
            continue;
        };
        log(&format!("watching skeleton {}: {parts} parts, {bones} bones", pose.clips.len()));
        pose.clips.push(Clip { ped, records: Vec::new(), frames: Vec::new() });
    }
    if pose.clips.is_empty() {
        return Err("The character's skeleton was not found");
    }
    pose.last_frame = -1.0;
    MODE.store(WATCH, Release);
    Ok(())
}

/// Call on every tick of a recording, with the seconds into it.
pub fn record(time: f32) {
    let mut pose = pose();
    if MODE.load(Relaxed) != WATCH {
        return;
    }
    let pose = &mut *pose;
    let Some(Ok(found)) = &pose.hooks else {
        return;
    };
    let due = time - pose.last_frame >= INTERVAL;
    if due {
        pose.last_frame = time;
    }
    for (clip, slot) in pose.clips.iter_mut().zip(&SLOT) {
        aim(found, clip.ped, slot);
        let fetched = slot.fetched.load(Relaxed);
        if !due || fetched == 0 {
            continue;
        }
        if clip.records.is_empty() {
            clip.records = slot.records[..fetched].iter().map(|record| record.load(Relaxed)).collect();
        }
        let mut frame: Vec<Kept> = clip.frames.last().map_or_else(
            || vec![[0.0; KEPT]; clip.records.len()],
            |(_, frame)| frame.clone(),
        );
        // A bone the game did not fetch this time keeps its last value.
        for order in 0..fetched {
            let record = slot.records[order].load(Relaxed);
            let index = if clip.records.get(order) == Some(&record) {
                Some(order)
            } else {
                clip.records.iter().position(|&known| known == record)
            };
            if let Some(index) = index {
                frame[index] = core::array::from_fn(|at| f32::from_bits(slot.live[order * KEPT + at].load(Relaxed)));
            }
        }
        clip.frames.push((time, frame));
    }
}

pub fn stop_recording() {
    let pose = pose();
    MODE.store(OFF, Release);
    for (number, (clip, slot)) in pose.clips.iter().zip(&SLOT).enumerate() {
        log(&format!(
            "skeleton {number}: {} poses of {} bones; built {} times",
            clip.frames.len(),
            clip.records.len(),
            slot.passes.load(Relaxed),
        ));
    }
}

/// The characters there is a pose to play back for.
pub fn posed() -> Vec<Entity> {
    pose().clips.iter().filter(|clip| !clip.frames.is_empty()).map(|clip| clip.ped).collect()
}

/// Between two bone poses, `along` from 0 to 1.
fn mix(a: &Kept, b: &Kept, along: f32) -> Kept {
    // A turn and its negative are the same turn; go the short way.
    let dot: f32 = (0..4).map(|i| a[i] * b[i]).sum();
    let side = if dot < 0.0 { -1.0 } else { 1.0 };
    let mut out: Kept =
        core::array::from_fn(|i| a[i] + (b[i] * if i < 4 { side } else { 1.0 } - a[i]) * along);
    let size = (0..4).map(|i| out[i] * out[i]).sum::<f32>().sqrt();
    if size > 1e-6 {
        out[..4].iter_mut().for_each(|value| *value /= size);
    }
    out
}

/// Holds the characters in the poses recorded `seconds` in.
pub fn play(seconds: f32, delta_seconds: f32) {
    let mut pose = pose();
    let pose = &mut *pose;
    let Some(Ok(found)) = &pose.hooks else {
        return;
    };
    for (clip, slot) in pose.clips.iter().zip(&SLOT) {
        if clip.frames.is_empty() || aim(found, clip.ped, slot).is_none() {
            continue;
        }
        let next = clip.frames.partition_point(|frame| frame.0 <= seconds).min(clip.frames.len() - 1);
        let (from, to) = (&clip.frames[next.saturating_sub(1)], &clip.frames[next]);
        let along = if to.0 > from.0 { ((seconds - from.0) / (to.0 - from.0)).clamp(0.0, 1.0) } else { 0.0 };
        for (order, slot_record) in slot.records.iter().enumerate() {
            slot_record.store(clip.records.get(order).copied().unwrap_or(0), Relaxed);
        }
        for (bone, (a, b)) in from.1.iter().zip(&to.1).enumerate() {
            for (at, value) in mix(a, b, along).into_iter().enumerate() {
                slot.live[bone * KEPT + at].store(value.to_bits(), Relaxed);
            }
        }
    }
    MODE.store(WRITE, Release);

    pose.since_log += delta_seconds;
    if pose.since_log >= 2.0 {
        pose.since_log = 0.0;
        let built: usize = SLOT.iter().map(|slot| slot.passes.load(Relaxed)).sum();
        log(&format!("replaying: {built} skeleton builds so far"));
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
    fn a_bone_is_found_even_when_the_order_changes() {
        let records = [const { AtomicUsize::new(0) }; 3];
        for (slot, record) in records.iter().zip([10, 20, 30]) {
            slot.store(record, Relaxed);
        }
        assert_eq!(place_of(&records, 20, 1), Some(1));
        assert_eq!(place_of(&records, 30, 0), Some(2));
        assert_eq!(place_of(&records, 40, 0), None);
    }

    #[test]
    fn poses_mix_the_short_way_round() {
        let a = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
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
