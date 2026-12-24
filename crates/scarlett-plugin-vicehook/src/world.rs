//! Controls for the menu's World page: weather, time and crowds. These are
//! game-wide, so they stay as chosen when freecam is turned off.

use std::sync::{Mutex, MutexGuard};
use vicehook::natives::{CLOCK, MISC, PED, VEHICLE};

/// (name shown, game name). Position 0 in the menu is the game's own weather,
/// so these start at 1.
const WEATHERS: [(&str, &str); 33] = [
    ("Sunny", "AM_Sunny"),
    ("Clear", "AM_Clear"),
    ("Clear, Cool", "AM_Clear_cool"),
    ("High Pressure", "AM_HighPressure"),
    ("High Pressure, Cool", "AM_HighPressure_cool"),
    ("Scattered Clouds", "AM_Scattered_Clouds"),
    ("Cloudy", "AM_Clouds"),
    ("Bright Overcast", "AM_Overcast_Bright"),
    ("Light Overcast", "AM_OVERCAST_LIGHT"),
    ("Overcast", "AM_Overcast"),
    ("Mixed", "AM_Mixed"),
    ("Heavy Cloud", "AM_Mixed_Heavy"),
    ("Haze", "AM_Haze"),
    ("Haze, Cool", "AM_Haze_Cool"),
    ("Thick Haze", "AM_VeryHaze"),
    ("Patchy Mist", "AM_PatchyMist"),
    ("Mist", "AM_Misty"),
    ("Sea Fog", "AM_Seafog"),
    ("Fog", "AM_Fog"),
    ("Dense Fog", "AM_VeryFoggy"),
    ("Drizzle", "AM_Drizzle"),
    ("Showers", "AM_Shower"),
    ("Heavy Showers A", "AM_HeavyShowerA"),
    ("Heavy Showers B", "AM_HeavyShowerB"),
    ("Rain", "AM_Rain"),
    ("Heavy Rain", "AM_HeavyRain"),
    ("Convective", "AM_Convection"),
    ("Thunder", "AM_Thunder"),
    ("Lightning", "AM_Thunder_Lightning"),
    ("Thunderstorm", "AM_Thunder_Storm"),
    ("Tropical Storm", "AM_Tropical_Storm"),
    ("Hurricane", "AM_Hurricane"),
    ("Sandstorm", "SandStorm"),
];
/// (name shown, multiplier). Position 0 in the menu leaves the game alone,
/// so these start at 1.
const CROWDS: [(&str, f32); 6] = [("Empty", 0.0), ("0.5×", 0.5), ("1.5×", 1.5), ("2×", 2.0), ("3×", 3.0), ("5×", 5.0)];
const TIME_STEP_MINUTES: i32 = 30;
const DAY_MINUTES: i32 = 24 * 60;

#[derive(Clone, Copy)]
struct World {
    weather: usize,
    /// The weather before it was first changed, to go back to.
    original_weather: u32,
    weather_frozen: bool,
    clock_frozen: bool,
    /// Positions in `CROWDS`, one past; 0 is the game's own.
    traffic: usize,
    pedestrians: usize,
    /// Set when crowds were turned up, to fill the streets on the next tick.
    fill_traffic: bool,
    fill_pedestrians: bool,
}

static WORLD: Mutex<World> = Mutex::new(World {
    weather: 0,
    original_weather: 0,
    weather_frozen: false,
    clock_frozen: false,
    traffic: 0,
    pedestrians: 0,
    fill_traffic: false,
    fill_pedestrians: false,
});

fn world() -> MutexGuard<'static, World> {
    WORLD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

type Shown = (&'static str, String, f32);

fn switch(label: &'static str, on: bool) -> Shown {
    (label, if on { "On" } else { "Off" }.to_owned(), if on { 1.0 } else { 0.0 })
}

pub const WEATHER_ROWS: usize = 2;
pub const TIME_ROWS: usize = 3;
pub const CROWD_ROWS: usize = 2;

pub fn crowd_rows() -> [Shown; CROWD_ROWS] {
    let state = *world();
    let shown = |label, position: usize| {
        let value = position.checked_sub(1).map_or("Game Default", |index| CROWDS[index].0);
        (label, value.to_owned(), position as f32 / CROWDS.len() as f32)
    };
    [shown("Traffic", state.traffic), shown("Pedestrians", state.pedestrians)]
}

/// One arrow step on a crowd row.
pub fn adjust_crowd(row: usize, direction: i32) {
    let mut state = world();
    let current = if row == 0 { state.traffic } else { state.pedestrians };
    let next = step_position(current, direction, CROWDS.len());
    if next == current {
        return;
    }
    let fill = next.checked_sub(1).is_some_and(|index| CROWDS[index].1 > 1.0);
    if row == 0 {
        state.traffic = next;
        state.fill_traffic = fill;
    } else {
        state.pedestrians = next;
        state.fill_pedestrians = fill;
    }
}

/// Renews the crowd settings, which the game forgets after each frame.
pub fn tick() {
    let mut state = world();
    if let Some(index) = state.traffic.checked_sub(1) {
        let amount = CROWDS[index].1;
        VEHICLE::SET_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME(amount);
        VEHICLE::SET_RANDOM_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME(amount);
        VEHICLE::SET_PARKED_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME(amount);
    }
    if let Some(index) = state.pedestrians.checked_sub(1) {
        let amount = CROWDS[index].1;
        PED::SET_PED_DENSITY_MULTIPLIER_THIS_FRAME(amount);
        PED::SET_SCENARIO_PED_DENSITY_MULTIPLIER_THIS_FRAME(amount);
    }
    if std::mem::take(&mut state.fill_traffic) {
        VEHICLE::INSTANTLY_FILL_VEHICLE_POPULATION();
    }
    if std::mem::take(&mut state.fill_pedestrians) {
        PED::INSTANTLY_FILL_PED_POPULATION();
    }
}

pub fn weather_rows() -> [Shown; WEATHER_ROWS] {
    let state = *world();
    let weather = state.weather.checked_sub(1).map_or("Game Default", |index| WEATHERS[index].0);
    [
        ("Conditions", weather.to_owned(), state.weather as f32 / WEATHERS.len() as f32),
        switch("Freeze Weather", state.weather_frozen),
    ]
}

pub fn time_rows() -> [Shown; TIME_ROWS] {
    let frozen = world().clock_frozen;
    let minutes = now_minutes();
    [
        ("Time of Day", format_time(minutes), minutes as f32 / (DAY_MINUTES - 1) as f32),
        ("Minute", format!("{:02}", minutes % 60), (minutes % 60) as f32 / 59.0),
        switch("Freeze Time", frozen),
    ]
}

/// One arrow step on the Weather page. `direction` is 1 or -1.
pub fn adjust_weather(row: usize, direction: i32) {
    match row {
        0 => change_weather(direction),
        _ => set_weather_frozen(direction > 0),
    }
}

/// One arrow step on the Time page.
pub fn adjust_time(row: usize, direction: i32) {
    let set = |minutes: i32| CLOCK::SET_CLOCK_TIME(minutes / 60, minutes % 60, 0, false);
    match row {
        0 => set(step_time(now_minutes(), direction)),
        1 => set((now_minutes() + direction).rem_euclid(DAY_MINUTES)),
        _ => set_clock_frozen(direction > 0),
    }
}

/// Undoes everything that would otherwise be held, for when the plugin is
/// about to stop.
pub fn release() {
    let state = *world();
    if state.clock_frozen {
        set_clock_frozen(false);
    }
    if state.weather_frozen {
        set_weather_frozen(false);
    }
}

fn set_weather_frozen(frozen: bool) {
    MISC::_SET_WEATHER_TYPE_FROZEN(frozen);
    world().weather_frozen = frozen;
}

fn set_clock_frozen(frozen: bool) {
    CLOCK::PAUSE_CLOCK(frozen, false);
    world().clock_frozen = frozen;
}

fn change_weather(direction: i32) {
    let mut state = world();
    let next = step_position(state.weather, direction, WEATHERS.len());
    if next == state.weather {
        return;
    }
    if state.weather == 0 {
        state.original_weather = MISC::GET_PREV_WEATHER_TYPE_HASH_NAME();
    }
    state.weather = next;

    let (hash, keep) = match next.checked_sub(1) {
        Some(index) => (crate::joaat(WEATHERS[index].1), true),
        None => (state.original_weather, false),
    };
    MISC::CLEAR_OVERRIDE_WEATHER();
    // All three flags: with only the first, most types do not take.
    MISC::SET_WEATHER_TYPE(hash, true, true, true, 0.0, true, false);
    if !keep {
        // Hand the weather back to the game.
        MISC::CLEAR_WEATHER_TYPE_PERSIST();
    }
}

fn step_position(current: usize, direction: i32, last: usize) -> usize {
    current.saturating_add_signed(direction as isize).min(last)
}

fn now_minutes() -> i32 {
    (CLOCK::GET_CLOCK_HOURS() * 60 + CLOCK::GET_CLOCK_MINUTES()).rem_euclid(DAY_MINUTES)
}

/// The next half hour in that direction, wrapping around midnight.
fn step_time(minutes: i32, direction: i32) -> i32 {
    let slot = if direction > 0 {
        minutes / TIME_STEP_MINUTES + 1
    } else {
        (minutes + TIME_STEP_MINUTES - 1) / TIME_STEP_MINUTES - 1
    };
    (slot * TIME_STEP_MINUTES).rem_euclid(DAY_MINUTES)
}

fn format_time(minutes: i32) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_steps_by_half_hours_and_wraps() {
        assert_eq!(step_time(12 * 60 + 7, 1), 12 * 60 + 30);
        assert_eq!(step_time(12 * 60 + 7, -1), 12 * 60);
        assert_eq!(step_time(12 * 60, -1), 11 * 60 + 30);
        assert_eq!(step_time(23 * 60 + 45, 1), 0);
        assert_eq!(step_time(0, -1), 23 * 60 + 30);
        assert_eq!(format_time(9 * 60 + 5), "09:05");
    }

    #[test]
    fn choices_stop_at_both_ends() {
        assert_eq!(step_position(0, -1, WEATHERS.len()), 0);
        assert_eq!(step_position(0, 1, WEATHERS.len()), 1);
        assert_eq!(step_position(WEATHERS.len(), 1, WEATHERS.len()), WEATHERS.len());
    }
}
