//! The Scene page, after GTA V's Director Mode: actors and vehicles placed for
//! a shot, poses, and a few rules for the character. All of it stays after
//! freecam is turned off, until removed or switched off.

use std::sync::{Mutex, MutexGuard};

use vicehook::natives::{ENTITY, MISC, PLAYER, STREAMING, TASK};
use vicehook::{sys, Entity, Vector3};

/// (name shown, model)
const ACTORS: [(&str, &str); 7] = [
    ("Woman", "a_f_y_aa_genpop_casual_mixed_mid_00"),
    ("Man", "a_m_y_aa_genpop_casual_mixed_mid_00"),
    ("Woman 2", "a_f_y_kl_genpop_casual_mixed_mid_00"),
    ("Man 2", "a_m_y_kl_genpop_casual_mixed_mid_00"),
    ("Older Woman", "a_f_o_beach_00"),
    ("Older Man", "a_m_o_aa_genpopretireecasual_mixed_mixed_mid_00"),
    ("Officer", "s_m_m_dirtycops_00"),
];
const VEHICLES: [(&str, &str); 9] = [
    ("Banshee", "banshee"),
    ("Dominator", "dominator"),
    ("Stallion", "stallion"),
    ("Mesa", "mesa"),
    ("Sanchez", "sanchez"),
    ("Bicycle", "cruiser"),
    ("Ambulance", "ambulance"),
    ("Speedboat", "squalo"),
    ("Helicopter", "maverick"),
];

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Stand,
    Walk,
    /// One of the game's scenarios, by hash.
    Scenario(u32),
}

const ACTIONS: [(&str, Action); 12] = [
    ("Stand", Action::Stand),
    ("Walk Around", Action::Walk),
    ("On the Phone", Action::Scenario(0xA987_83F1)),
    ("Selfie", Action::Scenario(0x966B_6182)),
    ("Take a Photo", Action::Scenario(0x7A36_875A)),
    ("Arms Crossed", Action::Scenario(0x2409_64F6)),
    ("Cheer", Action::Scenario(0x739E_C644)),
    ("Dance", Action::Scenario(0x24B4_D1A8)),
    ("Latin Dance", Action::Scenario(0x562C_B17D)),
    ("Sit on Ground", Action::Scenario(0x74A7_0E3A)),
    ("Drink", Action::Scenario(0x68AA_60CB)),
    ("Yoga", Action::Scenario(0xEF7C_9ECA)),
];
const GRAVITY: [&str; 4] = ["Normal", "Low", "Very Low", "None"];

/// The most of each that can be placed, well under ViceHook's script limits.
const MOST_ACTORS: usize = 20;
const MOST_VEHICLES: usize = 10;
/// How far in front of the camera things are placed, in metres.
const DISTANCE: f32 = 6.0;

const ROW_ACTOR: usize = 0;
const ROW_ACTION: usize = 1;
const ROW_PLACE_ACTOR: usize = 2;
const ROW_VEHICLE: usize = 3;
const ROW_PLACE_VEHICLE: usize = 4;
const ROW_REMOVE_LAST: usize = 5;
const ROW_REMOVE_ALL: usize = 6;
const ROW_OWN_ACTION: usize = 7;
const ROW_INVINCIBLE: usize = 8;
const ROW_NO_POLICE: usize = 9;
const ROW_GRAVITY: usize = 10;
pub const ROWS: usize = 11;

#[derive(Clone, Copy)]
struct Order {
    vehicle: bool,
    model: &'static str,
    action: Action,
    position: Vector3,
    heading: f32,
}

struct Scene {
    actor: usize,
    action: usize,
    vehicle: usize,
    own_action: usize,
    invincible: bool,
    no_police: bool,
    gravity: usize,
    /// Waiting to be placed by `tick`.
    order: Option<Order>,
    /// (is a vehicle, entity), oldest first.
    placed: Vec<(bool, Entity)>,
}

static SCENE: Mutex<Scene> = Mutex::new(Scene {
    actor: 0,
    action: 0,
    vehicle: 0,
    own_action: 0,
    invincible: false,
    no_police: false,
    gravity: 0,
    order: None,
    placed: Vec::new(),
});

fn scene() -> MutexGuard<'static, Scene> {
    SCENE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Forgets anything the game has removed, so it no longer counts to the limit.
fn prune(scene: &mut Scene) {
    scene.placed.retain(|&(_, entity)| ENTITY::DOES_ENTITY_EXIST(entity));
}

/// A row for the menu: (label, value).
pub fn rows() -> Vec<(&'static str, String)> {
    let mut scene = scene();
    prune(&mut scene);
    let count = |vehicle| scene.placed.iter().filter(|placed| placed.0 == vehicle).count();
    let on_off = |on: bool| if on { "On" } else { "Off" }.to_owned();
    let pick = |name: &str| format!("‹ {name} ›");
    vec![
        ("Actor", pick(ACTORS[scene.actor].0)),
        ("Actor Action", pick(ACTIONS[scene.action].0)),
        ("Place Actor", format!("{} / {MOST_ACTORS}", count(false))),
        ("Vehicle", pick(VEHICLES[scene.vehicle].0)),
        ("Place Vehicle", format!("{} / {MOST_VEHICLES}", count(true))),
        ("Remove Last", "→".to_owned()),
        ("Remove All", "→".to_owned()),
        ("My Character", pick(ACTIONS[scene.own_action].0)),
        ("Invincible", on_off(scene.invincible)),
        ("No Police", on_off(scene.no_police)),
        ("Gravity", pick(GRAVITY[scene.gravity])),
    ]
}

pub fn help(row: usize) -> &'static str {
    match row {
        ROW_ACTOR => "Who to place next",
        ROW_ACTION => "What the last placed actor does",
        ROW_PLACE_ACTOR => "Puts an actor in front of the camera",
        ROW_VEHICLE => "Which vehicle to place next",
        ROW_PLACE_VEHICLE => "Puts it in front of the camera",
        ROW_REMOVE_LAST => "Removes the newest actor or vehicle",
        ROW_REMOVE_ALL => "Removes everything you placed",
        ROW_OWN_ACTION => "Poses your own character",
        ROW_INVINCIBLE => "Your character can't be hurt",
        ROW_NO_POLICE => "Clears and stops any wanted level",
        _ => "Changes gravity for the whole world",
    }
}

fn perform(ped: Entity, action: Action) {
    if !ped.valid() || !ENTITY::DOES_ENTITY_EXIST(ped) {
        return;
    }
    TASK::CLEAR_PED_TASKS(ped, true, false);
    match action {
        Action::Stand => {}
        Action::Walk => TASK::TASK_WANDER_STANDARD(ped, 10.0, 10),
        Action::Scenario(hash) => {
            let heading = ENTITY::GET_ENTITY_HEADING(ped);
            TASK::TASK_START_SCENARIO_IN_PLACE_HASH(ped, hash, -1, true, 0, heading, false);
        }
    }
}

/// The game takes a pointer to the handle, on a 16-byte boundary.
#[repr(C, align(16))]
struct Handle(Entity);

fn delete(entity: Entity) {
    if entity.valid() && ENTITY::DOES_ENTITY_EXIST(entity) {
        ENTITY::SET_ENTITY_AS_MISSION_ENTITY(entity, true, true);
        let mut handle = Handle(entity);
        ENTITY::DELETE_ENTITY((&mut handle.0 as *mut Entity) as u64);
    }
}

/// Where a new actor or vehicle goes: on the ground ahead of the camera.
fn spot_ahead(camera: Vector3, yaw: f32) -> Option<Vector3> {
    let point = Vector3::new(camera.x - yaw.sin() * DISTANCE, camera.y + yaw.cos() * DISTANCE, camera.z + 1.0);
    crate::tools::ground_below(point).map(|ground| Vector3::new(point.x, point.y, ground + 1.0))
}

/// Left or Right on a row. Actions run on a fresh press of Right only.
pub fn adjust(row: usize, direction: i32, fresh_right: bool, player: Entity, camera: Vector3, yaw: f32) {
    let mut scene = scene();
    prune(&mut scene);
    let step = |current: usize, count: usize| current.saturating_add_signed(direction as isize).min(count - 1);
    match row {
        ROW_ACTOR => scene.actor = step(scene.actor, ACTORS.len()),
        ROW_VEHICLE => scene.vehicle = step(scene.vehicle, VEHICLES.len()),
        // At either end of a list, a held key must not restart the pose.
        ROW_ACTION => {
            let action = step(scene.action, ACTIONS.len());
            if action != scene.action {
                scene.action = action;
                if let Some(&(_, actor)) = scene.placed.iter().rev().find(|placed| !placed.0) {
                    perform(actor, ACTIONS[action].1);
                }
            }
        }
        ROW_OWN_ACTION => {
            let action = step(scene.own_action, ACTIONS.len());
            if action != scene.own_action {
                scene.own_action = action;
                perform(player, ACTIONS[action].1);
            }
        }
        // Rules are only touched when they change, so "Off" leaves alone
        // whatever the game itself has set.
        ROW_INVINCIBLE if scene.invincible != (direction > 0) => {
            scene.invincible = direction > 0;
            ENTITY::SET_ENTITY_INVINCIBLE(player, scene.invincible);
        }
        ROW_NO_POLICE if scene.no_police != (direction > 0) => {
            scene.no_police = direction > 0;
            if scene.no_police {
                PLAYER::CLEAR_PLAYER_WANTED_LEVEL(player);
                PLAYER::SET_MAX_WANTED_LEVEL(0);
            } else {
                PLAYER::SET_MAX_WANTED_LEVEL(5);
            }
        }
        ROW_GRAVITY => {
            let gravity = step(scene.gravity, GRAVITY.len());
            if gravity != scene.gravity {
                scene.gravity = gravity;
                MISC::SET_GRAVITY_LEVEL(gravity as i32);
            }
        }
        _ if !fresh_right => {}
        ROW_PLACE_ACTOR | ROW_PLACE_VEHICLE => {
            let vehicle = row == ROW_PLACE_VEHICLE;
            let most = if vehicle { MOST_VEHICLES } else { MOST_ACTORS };
            if scene.placed.iter().filter(|placed| placed.0 == vehicle).count() >= most {
                vicehook::notify("SCARLETT: That's the most; remove some first");
                return;
            }
            let Some(position) = spot_ahead(camera, yaw) else {
                vicehook::notify("SCARLETT: No ground in front of the camera");
                return;
            };
            // Actors face the camera; vehicles stand side on.
            let turn = if vehicle { 90.0 } else { 180.0 };
            scene.order = Some(Order {
                vehicle,
                model: if vehicle { VEHICLES[scene.vehicle].1 } else { ACTORS[scene.actor].1 },
                action: ACTIONS[scene.action].1,
                position,
                heading: (yaw.to_degrees() + turn).rem_euclid(360.0),
            });
        }
        ROW_REMOVE_LAST => {
            if let Some((_, entity)) = scene.placed.pop() {
                delete(entity);
            }
        }
        ROW_REMOVE_ALL => {
            for (_, entity) in scene.placed.drain(..) {
                delete(entity);
            }
        }
        _ => {}
    }
}

/// Places what was asked for. Spawning waits some frames, so this is called
/// from the script loop with nothing locked.
pub fn tick() {
    let Some(order) = scene().order.take() else {
        return;
    };
    STREAMING::REQUEST_COLLISION_AT_COORD(order.position);
    let entity = if order.vehicle {
        vicehook::spawn_vehicle(order.model, order.position, order.heading)
    } else {
        let mut ped = Entity::default();
        let key = vicehook::model_key(order.model);
        let made = unsafe { sys::spawnPed(key, order.position, order.heading, &mut ped) };
        (made != 0).then_some(ped)
    };
    let Some(entity) = entity else {
        vicehook::notify("SCARLETT: The game refused it; see ViceHook.log");
        return;
    };
    if !order.vehicle {
        perform(entity, order.action);
    }
    scene().placed.push((order.vehicle, entity));
}
