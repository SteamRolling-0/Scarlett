//! The game calls behind the menu's Tools page.

use vicehook::natives::{ENTITY, MISC, STREAMING, WATER};
use vicehook::{Entity, Vector3};

/// How far a character's position is above their feet.
const PED_HEIGHT: f32 = 1.0;

/// The game writes through these with aligned stores.
#[repr(C, align(16))]
struct Buffer([f32; 4]);

/// The height of the ground under `point`, if the game has any there.
pub fn ground_below(point: Vector3) -> Option<f32> {
    let mut ground = Buffer([f32::NAN; 4]);
    let mut normal = Buffer([0.0; 4]);
    let found = MISC::GET_GROUND_Z_AND_NORMAL_FOR_3D_COORD(
        point,
        (&mut ground as *mut Buffer) as u64,
        (&mut normal as *mut Buffer) as u64,
    );
    let ground = ground.0[0];
    (found && ground.is_finite() && ground <= point.z).then_some(ground)
}

/// Moves the character to the ground below `camera`. On failure, says why.
pub fn teleport_below(player: Entity, camera: Vector3) -> Result<(), &'static str> {
    let ground = ground_below(camera).ok_or("No ground found below the camera")?;
    let mut water = Buffer([f32::NAN; 4]);
    if WATER::GET_WATER_HEIGHT_NO_WAVES(camera, (&mut water as *mut Buffer) as u64) && water.0[0] > ground + 0.5 {
        return Err("There is water below the camera");
    }
    let target = Vector3::new(camera.x, camera.y, ground + PED_HEIGHT);
    STREAMING::REQUEST_COLLISION_AT_COORD(target);
    ENTITY::SET_ENTITY_COORDS_NO_OFFSET(player, target, false, false, false, 0.0);
    Ok(())
}
