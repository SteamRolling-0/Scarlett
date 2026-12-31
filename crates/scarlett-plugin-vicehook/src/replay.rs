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

/// Seconds between recorded moments, and the longest recording.
const INTERVAL: f32 = 0.1;
const LONGEST_SECONDS: f32 = 60.0;
const MOST_MOMENTS: usize = (LONGEST_SECONDS / INTERVAL) as usize + 1;
/// Only what is this close to the player is recorded, nearest first.
const RADIUS: f32 = 100.0;
const MOST_PEDS: usize = 20;
const MOST_VEHICLES: usize = 24;
/// How often newcomers are looked for.
const SCAN_SECONDS: f32 = 1.0;
/// Room for the game's list of peds or vehicles.
const LIST: usize = 512;
/// A walking character is steered at this far ahead, this often, and put back
/// in place when this far out.
const AHEAD_SECONDS: f32 = 0.75;
const STEER_SECONDS: f32 = 0.4;
const DRIFT: f32 = 1.5;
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
    /// How many moments have been recorded.
    moments: usize,
    recording: bool,
    since_sample: f32,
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
    /// The character whose full pose was recorded.
    posed: Option<Entity>,
}

static REPLAY: Mutex<Replay> = Mutex::new(Replay {
    tracks: Vec::new(),
    moments: 0,
    recording: false,
    since_sample: 0.0,
    since_scan: 0.0,
    active: false,
    playing: false,
    at: 0.0,
    in_shot: false,
    with_shot: true,
    stale: false,
    turn: 360.0,
    posed: None,
});

fn replay() -> MutexGuard<'static, Replay> {
    REPLAY.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn length(moments: usize) -> f32 {
    moments.saturating_sub(1) as f32 * INTERVAL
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
                first: replay.moments,
                samples: Vec::new(),
                held,
                until_steer: 0.0,
            });
        }
    }
}

fn take_moment(replay: &mut Replay) {
    let moment = replay.moments;
    for track in &mut replay.tracks {
        // A track stops at the moment its entity is first missed.
        if track.first + track.samples.len() == moment && exists(track.entity) {
            let sample = read(track);
            track.samples.push(sample);
        }
    }
    replay.moments += 1;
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
    replay.moments = 0;
    replay.at = 0.0;
    replay.recording = false;
    replay.posed = None;
    pose::release();
}

fn stop_recording(replay: &mut Replay) {
    replay.recording = false;
    if replay.posed.is_some() {
        pose::stop_recording();
    }
    // Degrees go well past a full turn in radians.
    let largest = replay
        .tracks
        .iter()
        .flat_map(|track| &track.samples)
        .flat_map(|sample| sample.rotation)
        .fold(0.0_f32, |largest, angle| largest.max(angle.abs()));
    replay.turn = if largest > 6.3 { 360.0 } else { std::f32::consts::TAU };
    replay.at = 0.0;
    vicehook::notify(&format!("SCARLETT: Recorded {:.0} s. Find it under Editor, Replay", length(replay.moments)));
}

fn start_recording(replay: &mut Replay, player: Entity, freecam: bool) {
    exit(replay, freecam);
    discard(replay);
    replay.recording = true;
    replay.since_sample = 0.0;
    replay.since_scan = 0.0;
    scan(replay, player);
    take_moment(replay);
    replay.posed = match pose::start(player) {
        Ok(()) => Some(player),
        Err(reason) => {
            vicehook::notify(&format!("SCARLETT: No body animation: {reason}"));
            None
        }
    };
    vicehook::notify("SCARLETT: Recording. Press Num * to stop");
}

fn lerp_angle(from: f32, to: f32, along: f32, turn: f32) -> f32 {
    let difference = (to - from + turn / 2.0).rem_euclid(turn) - turn / 2.0;
    from + difference * along
}

/// The track `at` seconds in, and how fast it moves there. Before it was first
/// seen or after it was lost, it stays where it was.
fn pose(first: usize, samples: &[Sample], at: f32, turn: f32) -> Option<(Sample, [f32; 3])> {
    let last = samples.len().checked_sub(1)?;
    let moment = (at / INTERVAL - first as f32).clamp(0.0, last as f32);
    let index = (moment.floor() as usize).min(last);
    let next = (index + 1).min(last);
    let along = moment - index as f32;
    let (a, b) = (samples[index], samples[next]);
    let mix = |axis: usize| a.position[axis] + (b.position[axis] - a.position[axis]) * along;
    let sample = Sample {
        position: [mix(0), mix(1), mix(2)],
        rotation: [0, 1, 2].map(|axis| lerp_angle(a.rotation[axis], b.rotation[axis], along, turn)),
        seat: a.seat,
    };
    Some((sample, [0, 1, 2].map(|axis| (b.position[axis] - a.position[axis]) / INTERVAL)))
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
            if vehicle_of(track.entity).is_none() {
                TASK::CLEAR_PED_TASKS(track.entity, true, false);
            }
        }
        track.until_steer = 0.0;
    }
    replay.active = held;
    replay.stale = held;
    if !held {
        pose::release();
    }
}

/// Puts everything as it was at `replay.at`. `rate` is how many recorded
/// seconds pass in one, so zero holds the picture still.
fn apply(replay: &mut Replay, rate: f32, delta_seconds: f32) {
    let (at, turn) = (replay.at, replay.turn);
    let still = rate <= 0.0;
    let posed = replay.posed.filter(|&ped| exists(ped) && pose::recorded());
    if let Some(ped) = posed {
        pose::play(at, ped, delta_seconds);
    }
    for track in &mut replay.tracks {
        let entity = track.entity;
        let Some((sample, velocity)) = pose(track.first, &track.samples, at, turn) else {
            continue;
        };
        if !exists(entity) {
            continue;
        }
        let velocity = velocity.map(|axis| if still { 0.0 } else { axis });
        if let Some((vehicle, seat)) = sample.seat.filter(|seat| exists(seat.0)) {
            if vehicle_of(entity) != Some(vehicle) {
                PED::SET_PED_INTO_VEHICLE(entity, vehicle, seat);
            }
            continue;
        }
        let speed = velocity[0].hypot(velocity[1]);
        if !track.is_ped || still || speed < STANDING || Some(entity) == posed {
            // A character's own animation carries on when not frozen.
            ENTITY::FREEZE_ENTITY_POSITION(entity, still);
            place(entity, &sample);
            ENTITY::SET_ENTITY_VELOCITY(entity, vector(velocity));
            continue;
        }
        // Walking is left to the game, so that legs move.
        ENTITY::FREEZE_ENTITY_POSITION(entity, false);
        let here = ENTITY::GET_ENTITY_COORDS(entity, false);
        let out = (here.x - sample.position[0]).hypot(here.y - sample.position[1]);
        if out > DRIFT || vehicle_of(entity).is_some() {
            place(entity, &sample);
        }
        track.until_steer -= delta_seconds;
        if track.until_steer <= 0.0 {
            track.until_steer = STEER_SECONDS;
            if let Some((ahead, _)) = pose(track.first, &track.samples, at + AHEAD_SECONDS, turn) {
                // 1 walks, 2 runs, 3 sprints.
                let gait = if speed < 2.2 { 1.0 } else if speed < 5.0 { 2.0 } else { 3.0 };
                let [x, y, z] = ahead.position;
                TASK::TASK_GO_STRAIGHT_TO_COORD(entity, x, y, z, gait, 5000, 0, 0, ahead.rotation[2], 0.0, 0);
            }
        }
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
    replay.at = length(replay.moments);
    apply(replay, 1.0, STEER_SECONDS);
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
    if replay.recording || replay.moments < 2 || !replay.with_shot {
        return;
    }
    if !replay.active {
        hold(&mut replay, true);
    }
    // From the start again if it had run out.
    if replay.at >= length(replay.moments) {
        replay.at = 0.0;
    }
    replay.in_shot = true;
    replay.playing = false;
}

/// Moves the recording on by as much as the shot has moved.
pub fn advance(seconds: f32) {
    let mut replay = replay();
    if replay.in_shot && seconds > 0.0 {
        replay.at = (replay.at + seconds).min(length(replay.moments));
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
    replay.recording.then(|| length(replay.moments))
}

/// Call on every tick.
pub fn tick(delta_seconds: f32, player: Entity) {
    let mut replay = replay();
    if replay.recording {
        replay.since_scan += delta_seconds;
        if let Some(ped) = replay.posed.filter(|&ped| exists(ped)) {
            pose::record(delta_seconds, ped);
        }
        if replay.since_scan >= SCAN_SECONDS && exists(player) {
            replay.since_scan = 0.0;
            scan(&mut replay, player);
        }
        // More than one moment after a stall, so that time stays true.
        replay.since_sample += delta_seconds;
        while replay.since_sample >= INTERVAL && replay.moments < MOST_MOMENTS {
            replay.since_sample -= INTERVAL;
            take_moment(&mut replay);
        }
        if replay.moments >= MOST_MOMENTS {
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
        if replay.at >= length(replay.moments) {
            replay.at = length(replay.moments);
            replay.playing = false;
            replay.stale = true;
        }
    }
    if replay.playing {
        apply(&mut replay, 1.0, delta_seconds);
    } else if std::mem::take(&mut replay.stale) {
        apply(&mut replay, 0.0, delta_seconds);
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
    let total = length(replay.moments);
    let ready = |text: &str| if replay.moments < 2 { "No Recording".to_owned() } else { text.to_owned() };
    match control {
        Control::Record => (if replay.recording { format!("Stop · {total:.0} s") } else { "→".to_owned() }, None),
        Control::Moment if replay.moments >= 2 && !replay.recording => {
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
    if replay.recording || replay.moments < 2 {
        return;
    }
    let total = length(replay.moments);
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
    fn a_track_is_smooth_between_moments_and_holds_outside_them() {
        let samples = [at(0.0, 0.0), at(2.0, 0.0)];
        // First seen at the third moment.
        let (half, velocity) = pose(2, &samples, 2.5 * INTERVAL, 360.0).unwrap();
        assert!((half.position[0] - 1.0).abs() < 1e-4);
        assert!((velocity[0] - 2.0 / INTERVAL).abs() < 1e-3);
        assert_eq!(pose(2, &samples, 0.0, 360.0).unwrap().0.position[0], 0.0);
        assert_eq!(pose(2, &samples, 99.0, 360.0).unwrap().0.position[0], 2.0);
        assert!(pose(0, &[], 0.0, 360.0).is_none());
    }

    #[test]
    fn turns_take_the_short_way_round() {
        assert!((lerp_angle(170.0, -170.0, 0.5, 360.0) - 180.0).abs() < 1e-3);
        let tau = std::f32::consts::TAU;
        assert!((lerp_angle(0.1, tau - 0.1, 0.5, tau)).abs() < 1e-4);
    }
}
