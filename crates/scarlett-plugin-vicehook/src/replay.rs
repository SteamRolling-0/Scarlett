//! Replay: records where the characters and vehicles around the player are,
//! many times a second, then moves them through it again so that the camera
//! can film the moment from anywhere.
//!
//! The game offers mods no replay of its own, so this one only carries what can
//! be read and set from outside: positions, turns and who sits where. Poses,
//! fighting, gunfire, damage and effects are not in it.

use std::sync::{Mutex, MutexGuard};

use vicehook::natives::{ENTITY, PED, TASK, VEHICLE};
use vicehook::{sys, Entity, Vector3};

use crate::pose;

/// Least seconds between recorded moments, and the longest recording.
const INTERVAL: f32 = 1.0 / 30.0;
const LONGEST_SECONDS: f32 = 60.0;
/// Only what is this close to the player is recorded, nearest first.
const RADIUS: f32 = 100.0;
const MOST_PEDS: usize = 20;
const MOST_VEHICLES: usize = 24;
/// How often newcomers are looked for.
const SCAN_SECONDS: f32 = 1.0;
/// Room for the game's list of peds or vehicles.
const LIST: usize = 512;
/// A walking character without a recorded pose is told where to head, this far
/// ahead and this often, so that its legs move.
const AHEAD_SECONDS: f32 = 0.75;
const STEER_SECONDS: f32 = 0.4;
/// How hard things are pulled back onto their recorded path, and how far out
/// they are moved there at once instead.
const PULL: f32 = 8.0;
const DRIFT: f32 = 4.0;
/// Slower than this counts as standing.
const STANDING: f32 = 0.3;
const ROTATION_ORDER: i32 = 2;
const WORLD_PEDS: i32 = 0;
const WORLD_VEHICLES: i32 = 1;
const SCRUB_SECONDS: f32 = 0.2;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample {
    position: [f32; 3],
    rotation: [f32; 3],
    /// The vehicle and seat a character is in.
    seat: Option<(Entity, i32)>,
}

struct Track {
    entity: Entity,
    is_ped: bool,
    /// The moment the first sample belongs to.
    first: usize,
    samples: Vec<Sample>,
    /// Kept from despawning by this module, so released by it too.
    held: bool,
    until_steer: f32,
}

struct Replay {
    tracks: Vec<Track>,
    /// When each moment was recorded, in seconds.
    times: Vec<f32>,
    /// Seconds since the recording began.
    clock: f32,
    recording: bool,
    since_scan: f32,
    /// The world is being driven from the recording.
    active: bool,
    playing: bool,
    /// Seconds into the recording.
    at: f32,
    /// A shot is moving `at` itself.
    in_shot: bool,
    /// Play the recording along with a shot.
    with_shot: bool,
    /// What has been applied needs applying again.
    stale: bool,
    /// A full turn: 360 or two pi, worked out from the recording.
    turn: f32,
}

static REPLAY: Mutex<Replay> = Mutex::new(Replay {
    tracks: Vec::new(),
    times: Vec::new(),
    clock: 0.0,
    recording: false,
    since_scan: 0.0,
    active: false,
    playing: false,
    at: 0.0,
    in_shot: false,
    with_shot: true,
    stale: false,
    turn: 360.0,
});

fn replay() -> MutexGuard<'static, Replay> {
    REPLAY.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn length(times: &[f32]) -> f32 {
    times.last().copied().unwrap_or(0.0)
}

fn exists(entity: Entity) -> bool {
    entity.valid() && ENTITY::DOES_ENTITY_EXIST(entity)
}

/// Every ped or vehicle the game has, nearest to `centre` first.
fn nearby(kind: i32, centre: Vector3) -> Vec<Entity> {
    let mut list = vec![Entity::default(); LIST];
    let count = unsafe { sys::worldGetAll(kind, list.as_mut_ptr(), LIST as i32) };
    list.truncate(usize::try_from(count).unwrap_or(0).min(LIST));
    let mut near: Vec<(f32, Entity)> = list
        .into_iter()
        .filter(|&entity| exists(entity))
        .map(|entity| {
            let at = ENTITY::GET_ENTITY_COORDS(entity, false);
            ((at.x - centre.x).hypot(at.y - centre.y), entity)
        })
        .filter(|&(distance, _)| distance <= RADIUS)
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.into_iter().map(|(_, entity)| entity).collect()
}

fn vehicle_of(ped: Entity) -> Option<Entity> {
    PED::IS_PED_IN_ANY_VEHICLE(ped, false, false, false)
        .then(|| PED::GET_VEHICLE_PED_IS_USING(ped, false))
        .filter(|&vehicle| exists(vehicle))
}

fn read(track: &Track) -> Sample {
    let entity = track.entity;
    let position = ENTITY::GET_ENTITY_COORDS(entity, false);
    let rotation = ENTITY::GET_ENTITY_ROTATION(entity, ROTATION_ORDER);
    let seat = track.is_ped.then(|| vehicle_of(entity)).flatten().and_then(|vehicle| {
        (-1..=6).find(|&seat| VEHICLE::GET_PED_IN_VEHICLE_SEAT(vehicle, seat) == entity).map(|seat| (vehicle, seat))
    });
    Sample { position: [position.x, position.y, position.z], rotation: [rotation.x, rotation.y, rotation.z], seat }
}

/// Starts following anything new near the player, the player and their
/// vehicle first.
fn scan(replay: &mut Replay, player: Entity) {
    let centre = ENTITY::GET_ENTITY_COORDS(player, false);
    let mut vehicles = nearby(WORLD_VEHICLES, centre);
    if let Some(own) = vehicle_of(player) {
        vehicles.insert(0, own);
    }
    let mut peds = nearby(WORLD_PEDS, centre);
    peds.insert(0, player);

    // Vehicles come first, so they are in place before those who sit in them.
    for (list, is_ped, most) in [(vehicles, false, MOST_VEHICLES), (peds, true, MOST_PEDS)] {
        for entity in list {
            let followed = replay.tracks.iter().filter(|track| track.is_ped == is_ped).count();
            if followed >= most || replay.tracks.iter().any(|track| track.entity == entity) {
                continue;
            }
            let held = entity != player && !ENTITY::IS_ENTITY_A_MISSION_ENTITY(entity);
            if held {
                ENTITY::SET_ENTITY_AS_MISSION_ENTITY(entity, true, true);
            }
            replay.tracks.push(Track {
                entity,
                is_ped,
                first: replay.times.len(),
                samples: Vec::new(),
                held,
                until_steer: 0.0,
            });
        }
    }
}

fn take_moment(replay: &mut Replay) {
    let moment = replay.times.len();
    for track in &mut replay.tracks {
        // A track stops at the moment its entity is first missed.
        if track.first + track.samples.len() == moment && exists(track.entity) {
            let sample = read(track);
            track.samples.push(sample);
        }
    }
    replay.times.push(replay.clock);
}

/// The game takes a pointer to the handle, on a 16-byte boundary.
#[repr(C, align(16))]
struct Handle(Entity);

fn discard(replay: &mut Replay) {
    for track in replay.tracks.drain(..) {
        if track.held && exists(track.entity) {
            let mut handle = Handle(track.entity);
            ENTITY::SET_ENTITY_AS_NO_LONGER_NEEDED((&mut handle.0 as *mut Entity) as u64);
        }
    }
    replay.times.clear();
    replay.clock = 0.0;
    replay.at = 0.0;
    replay.recording = false;
    pose::release();
}

fn stop_recording(replay: &mut Replay) {
    replay.recording = false;
    pose::stop_recording();
    // Degrees go well past a full turn in radians.
    let largest = replay
        .tracks
        .iter()
        .flat_map(|track| &track.samples)
        .flat_map(|sample| sample.rotation)
        .fold(0.0_f32, |largest, angle| largest.max(angle.abs()));
    replay.turn = if largest > 6.3 { 360.0 } else { std::f32::consts::TAU };
    replay.at = 0.0;
    vicehook::notify(&format!("SCARLETT: Recorded {:.0} s. Find it under Editor, Replay", length(&replay.times)));
}

fn start_recording(replay: &mut Replay, player: Entity, freecam: bool) {
    exit(replay, freecam);
    discard(replay);
    replay.recording = true;
    replay.since_scan = 0.0;
    scan(replay, player);
    take_moment(replay);
    // The player first, then the nearest others.
    let peds: Vec<Entity> =
        replay.tracks.iter().filter(|track| track.is_ped).map(|track| track.entity).collect();
    if let Err(reason) = pose::start(&peds) {
        vicehook::notify(&format!("SCARLETT: No body animation: {reason}"));
    }
    vicehook::notify("SCARLETT: Recording. Press Num * to stop");
}

fn lerp_angle(from: f32, to: f32, along: f32, turn: f32) -> f32 {
    let difference = (to - from + turn / 2.0).rem_euclid(turn) - turn / 2.0;
    from + difference * along
}

/// The track `at` seconds in, and how fast it moves there. Before it was first
/// seen or after it was lost, it stays where it was. `times` are those of every
/// moment; the track's first sample belongs to moment `first`.
fn pose_at(times: &[f32], first: usize, samples: &[Sample], at: f32, turn: f32) -> Option<(Sample, [f32; 3])> {
    let last = samples.len().checked_sub(1)?;
    let times = times.get(first..=first + last)?;
    let next = times.partition_point(|&time| time <= at).min(last);
    let index = next.saturating_sub(1);
    let gap = times[next] - times[index];
    let along = if gap > 0.0 { ((at - times[index]) / gap).clamp(0.0, 1.0) } else { 0.0 };
    let (a, b) = (samples[index], samples[next]);
    let mix = |axis: usize| a.position[axis] + (b.position[axis] - a.position[axis]) * along;
    let sample = Sample {
        position: [mix(0), mix(1), mix(2)],
        rotation: [0, 1, 2].map(|axis| lerp_angle(a.rotation[axis], b.rotation[axis], along, turn)),
        seat: a.seat,
    };
    let velocity = [0, 1, 2].map(|axis| if gap > 0.0 { (b.position[axis] - a.position[axis]) / gap } else { 0.0 });
    Some((sample, velocity))
}

fn vector(values: [f32; 3]) -> Vector3 {
    Vector3::new(values[0], values[1], values[2])
}

fn place(entity: Entity, sample: &Sample) {
    ENTITY::SET_ENTITY_COORDS_NO_OFFSET(entity, vector(sample.position), false, false, false, 0.0);
    ENTITY::SET_ENTITY_ROTATION(entity, vector(sample.rotation), ROTATION_ORDER, true);
}

/// Takes the world over, or hands it back.
fn hold(replay: &mut Replay, held: bool) {
    for track in &mut replay.tracks {
        if !exists(track.entity) {
            continue;
        }
        ENTITY::FREEZE_ENTITY_POSITION(track.entity, false);
        if track.is_ped {
            PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS(track.entity, held);
            // Drivers too, or they steer against the replay.
            TASK::CLEAR_PED_TASKS(track.entity, true, false);
        }
        track.until_steer = 0.0;
    }
    replay.active = held;
    replay.stale = held;
    if !held {
        pose::release();
    }
}

/// Keeps something on its recorded path by steering its speed, which the game
/// then moves smoothly on every frame. Only something far out is moved at once.
fn follow(entity: Entity, sample: &Sample, velocity: [f32; 3]) {
    let here = ENTITY::GET_ENTITY_COORDS(entity, false);
    let out = [sample.position[0] - here.x, sample.position[1] - here.y, sample.position[2] - here.z];
    if out.iter().map(|axis| axis * axis).sum::<f32>() > DRIFT * DRIFT {
        place(entity, sample);
        ENTITY::SET_ENTITY_VELOCITY(entity, vector(velocity));
    } else {
        ENTITY::SET_ENTITY_ROTATION(entity, vector(sample.rotation), ROTATION_ORDER, true);
        ENTITY::SET_ENTITY_VELOCITY(entity, vector([0, 1, 2].map(|axis| velocity[axis] + out[axis] * PULL)));
    }
    ENTITY::SET_ENTITY_ANGULAR_VELOCITY(entity, Vector3::new(0.0, 0.0, 0.0));
}

/// Puts everything as it was at `replay.at`, moving if `running` and held still
/// if not.
fn apply(replay: &mut Replay, running: bool, delta_seconds: f32) {
    let (at, turn) = (replay.at, replay.turn);
    let posed = pose::posed();
    pose::play(at, delta_seconds);
    let times = &replay.times;
    for track in &mut replay.tracks {
        let entity = track.entity;
        let Some((sample, velocity)) = pose_at(times, track.first, &track.samples, at, turn) else {
            continue;
        };
        if !exists(entity) {
            continue;
        }
        if let Some((vehicle, seat)) = sample.seat.filter(|seat| exists(seat.0)) {
            if vehicle_of(entity) != Some(vehicle) {
                PED::SET_PED_INTO_VEHICLE(entity, vehicle, seat);
            }
            continue;
        }
        // A recorded passenger who is still in a vehicle is taken out.
        let seated = track.is_ped && vehicle_of(entity).is_some();
        if !running || seated {
            // Characters are only frozen in mid air, where they would fall.
            ENTITY::FREEZE_ENTITY_POSITION(entity, !running && (!track.is_ped || velocity[2].abs() > 0.5));
            place(entity, &sample);
            ENTITY::SET_ENTITY_VELOCITY(entity, Vector3::new(0.0, 0.0, 0.0));
            continue;
        }
        ENTITY::FREEZE_ENTITY_POSITION(entity, false);
        // Without a recorded pose the game has to be asked to move the legs.
        let speed = velocity[0].hypot(velocity[1]);
        if track.is_ped && speed >= STANDING && !posed.contains(&entity) {
            track.until_steer -= delta_seconds;
            if track.until_steer <= 0.0 {
                track.until_steer = STEER_SECONDS;
                if let Some((ahead, _)) = pose_at(times, track.first, &track.samples, at + AHEAD_SECONDS, turn) {
                    // 1 walks, 2 runs, 3 sprints.
                    let gait = if speed < 2.2 { 1.0 } else if speed < 5.0 { 2.0 } else { 3.0 };
                    let [x, y, z] = ahead.position;
                    TASK::TASK_GO_STRAIGHT_TO_COORD(entity, x, y, z, gait, 5000, 0, 0, ahead.rotation[2], 0.0, 0);
                }
            }
        }
        follow(entity, &sample, velocity);
    }
}

/// Stops driving the world. `freecam` keeps the player where freecam wants
/// them, frozen.
fn exit(replay: &mut Replay, freecam: bool) {
    replay.playing = false;
    replay.in_shot = false;
    if !replay.active {
        return;
    }
    // Everything ends up where the recording ended, moving as it did.
    replay.at = length(&replay.times);
    apply(replay, false, 0.0);
    hold(replay, false);
    replay.at = 0.0;
    let player = vicehook::natives::PLAYER::PLAYER_PED_ID();
    if freecam && exists(player) {
        ENTITY::FREEZE_ENTITY_POSITION(player, true);
    }
}

/// Called when freecam is turned off.
pub fn close() {
    exit(&mut replay(), false);
}

/// Stops or starts recording.
pub fn toggle_recording(player: Entity, freecam: bool) {
    let mut replay = replay();
    if replay.recording {
        stop_recording(&mut replay);
    } else if exists(player) {
        start_recording(&mut replay, player, freecam);
    }
}

/// Plays the recording from where it is held, along with a shot.
pub fn begin_shot() {
    let mut replay = replay();
    if replay.recording || replay.times.len() < 2 || !replay.with_shot {
        return;
    }
    if !replay.active {
        hold(&mut replay, true);
    }
    // From the start again if it had run out.
    if replay.at >= length(&replay.times) {
        replay.at = 0.0;
    }
    replay.in_shot = true;
    replay.playing = false;
}

/// Moves the recording on by as much as the shot has moved.
pub fn advance(seconds: f32) {
    let mut replay = replay();
    if replay.in_shot && seconds > 0.0 {
        replay.at = (replay.at + seconds).min(length(&replay.times));
        replay.playing = true;
    }
}

/// The shot is over: hold the last picture.
pub fn end_shot() {
    let mut replay = replay();
    if replay.in_shot {
        replay.in_shot = false;
        replay.playing = false;
        replay.stale = true;
    }
}

pub fn recorded_seconds() -> Option<f32> {
    let replay = replay();
    replay.recording.then(|| length(&replay.times))
}

/// Call on every tick.
pub fn tick(delta_seconds: f32, player: Entity) {
    let mut replay = replay();
    if replay.recording {
        replay.since_scan += delta_seconds;
        if replay.since_scan >= SCAN_SECONDS && exists(player) {
            replay.since_scan = 0.0;
            scan(&mut replay, player);
        }
        // Each moment is stamped with when it was taken, so that uneven ticks
        // do not show as uneven movement.
        replay.clock += delta_seconds;
        pose::record(replay.clock);
        if replay.clock - length(&replay.times) >= INTERVAL {
            take_moment(&mut replay);
        }
        if replay.clock >= LONGEST_SECONDS {
            stop_recording(&mut replay);
        }
        return;
    }
    if !replay.active {
        return;
    }
    // Newcomers would drive through the recorded traffic.
    VEHICLE::SET_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME(0.0);
    VEHICLE::SET_RANDOM_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME(0.0);
    PED::SET_PED_DENSITY_MULTIPLIER_THIS_FRAME(0.0);

    if replay.playing && !replay.in_shot {
        replay.at += delta_seconds;
        if replay.at >= length(&replay.times) {
            replay.at = length(&replay.times);
            replay.playing = false;
            replay.stale = true;
        }
    }
    if replay.playing {
        apply(&mut replay, true, delta_seconds);
    } else if std::mem::take(&mut replay.stale) {
        apply(&mut replay, false, delta_seconds);
    }
}

/// The rows of the Editor's Replay section.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Control {
    Record,
    Moment,
    Play,
    WithShot,
    Exit,
    Discard,
}

/// A row's value, and how far along its slider is if it has one.
pub fn value(control: Control) -> (String, Option<f32>) {
    let replay = replay();
    let total = length(&replay.times);
    let ready = |text: &str| if replay.times.len() < 2 { "No Recording".to_owned() } else { text.to_owned() };
    match control {
        Control::Record => (if replay.recording { format!("Stop · {total:.0} s") } else { "→".to_owned() }, None),
        Control::Moment if replay.times.len() >= 2 && !replay.recording => {
            (format!("{:.1} / {total:.1} s", replay.at), Some(replay.at / total.max(INTERVAL)))
        }
        Control::Moment => (ready("Recording"), None),
        Control::Play => (ready(if replay.playing { "Pause" } else { "→" }), None),
        Control::WithShot => (if replay.with_shot { "On" } else { "Off" }.to_owned(), None),
        Control::Exit => (if replay.active { "→" } else { "Not in Replay" }.to_owned(), None),
        Control::Discard => (ready("→"), None),
    }
}

/// Left or Right on a row. Actions run on a fresh press of Right only.
pub fn adjust(control: Control, direction: i32, fresh_right: bool, player: Entity) {
    if control == Control::Record {
        if fresh_right {
            // The menu is only there with freecam on.
            toggle_recording(player, true);
        }
        return;
    }
    let mut replay = replay();
    if control == Control::WithShot {
        replay.with_shot = direction > 0;
        return;
    }
    if replay.recording || replay.times.len() < 2 {
        return;
    }
    let total = length(&replay.times);
    match control {
        Control::Moment => {
            if !replay.active {
                hold(&mut replay, true);
            }
            replay.playing = false;
            replay.at = (replay.at + direction as f32 * SCRUB_SECONDS).clamp(0.0, total);
            replay.stale = true;
        }
        _ if !fresh_right => {}
        Control::Play => {
            if !replay.active {
                hold(&mut replay, true);
                replay.at = 0.0;
            }
            if replay.at >= total {
                replay.at = 0.0;
            }
            replay.playing = !replay.playing;
            replay.stale = true;
        }
        Control::Exit => exit(&mut replay, true),
        Control::Discard => {
            exit(&mut replay, true);
            discard(&mut replay);
        }
        Control::Record | Control::WithShot => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, yaw: f32) -> Sample {
        Sample { position: [x, 0.0, 0.0], rotation: [0.0, 0.0, yaw], seat: None }
    }

    #[test]
    fn a_track_follows_the_times_it_was_recorded_at() {
        let samples = [at(0.0, 0.0), at(2.0, 0.0), at(3.0, 0.0)];
        // Uneven gaps: first seen at the third moment.
        let times = [0.0, 0.05, 0.1, 0.3, 0.35];
        let (half, velocity) = pose_at(&times, 2, &samples, 0.2, 360.0).unwrap();
        assert!((half.position[0] - 1.0).abs() < 1e-4);
        assert!((velocity[0] - 10.0).abs() < 1e-3);
        assert_eq!(pose_at(&times, 2, &samples, 0.0, 360.0).unwrap().0.position[0], 0.0);
        assert_eq!(pose_at(&times, 2, &samples, 9.0, 360.0).unwrap().0.position[0], 3.0);
        assert!(pose_at(&times, 0, &[], 0.0, 360.0).is_none());
    }

    #[test]
    fn turns_take_the_short_way_round() {
        assert!((lerp_angle(170.0, -170.0, 0.5, 360.0) - 180.0).abs() < 1e-3);
        let tau = std::f32::consts::TAU;
        assert!((lerp_angle(0.1, tau - 0.1, 0.5, tau)).abs() < 1e-4);
    }
}
