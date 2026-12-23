//! Weather and clock controls for the menu's Weather and Time pages. These are
//! game-wide, so they stay as chosen when freecam is turned off.

use std::sync::{Mutex, MutexGuard};
use vicehook::natives::{CLOCK, MISC};

/// (name shown, game name). Position 0 in the menu is the game's own weather,
/// so these start at 1.
const WEATHERS: [(&str, &str); 33] = [
    ("Sunny", "AM_Sunny"),
    ("Clear", "AM_Clear"),
    ("Clear, cool", "AM_Clear_cool"),
    ("High pressure", "AM_HighPressure"),
    ("High pressure, cool", "AM_HighPressure_cool"),
    ("Scattered clouds", "AM_Scattered_Clouds"),
    ("Cloudy", "AM_Clouds"),
    ("Bright overcast", "AM_Overcast_Bright"),
    ("Light overcast", "AM_OVERCAST_LIGHT"),
    ("Overcast", "AM_Overcast"),
    ("Mixed", "AM_Mixed"),
    ("Heavy cloud", "AM_Mixed_Heavy"),
    ("Haze", "AM_Haze"),
    ("Haze, cool", "AM_Haze_Cool"),
    ("Thick haze", "AM_VeryHaze"),
    ("Patchy mist", "AM_PatchyMist"),
    ("Mist", "AM_Misty"),
    ("Sea fog", "AM_Seafog"),
    ("Fog", "AM_Fog"),
    ("Dense fog", "AM_VeryFoggy"),
    ("Drizzle", "AM_Drizzle"),
    ("Showers", "AM_Shower"),
    ("Heavy showers A", "AM_HeavyShowerA"),
    ("Heavy showers B", "AM_HeavyShowerB"),
    ("Rain", "AM_Rain"),
    ("Heavy rain", "AM_HeavyRain"),
    ("Convective", "AM_Convection"),
    ("Thunder", "AM_Thunder"),
    ("Lightning", "AM_Thunder_Lightning"),
    ("Thunderstorm", "AM_Thunder_Storm"),
    ("Tropical storm", "AM_Tropical_Storm"),
    ("Hurricane", "AM_Hurricane"),
    ("Sandstorm", "SandStorm"),
];
/// Rain is chosen in tenths, wind in whole metres per second. Position 0 of
/// each is the game's own.
const RAIN_POSITIONS: usize = 11;
const WIND_POSITIONS: usize = 13;
const TIME_STEP_MINUTES: i32 = 30;
const DAY_MINUTES: i32 = 24 * 60;

#[derive(Clone, Copy)]
struct World {
    weather: usize,
    /// The weather before it was first changed, to go back to.
    original_weather: u32,
    rain: usize,
    wind: usize,
    clock_frozen: bool,
}

static WORLD: Mutex<World> =
    Mutex::new(World { weather: 0, original_weather: 0, rain: 0, wind: 0, clock_frozen: false });

fn world() -> MutexGuard<'static, World> {
    WORLD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

type Shown = (&'static str, String, f32);

pub fn weather_rows() -> [Shown; 3] {
    let state = *world();
    let weather = state.weather.checked_sub(1).map_or("Game default", |index| WEATHERS[index].0);
    let rain = state.rain.checked_sub(1).map_or("Game default".to_owned(), |tenths| format!("{}%", tenths * 10));
    let wind = state.wind.checked_sub(1).map_or("Game default".to_owned(), |speed| format!("{speed} m/s"));
    [
        ("Conditions", weather.to_owned(), state.weather as f32 / WEATHERS.len() as f32),
        ("Rain intensity", rain, state.rain as f32 / RAIN_POSITIONS as f32),
        ("Wind speed", wind, state.wind as f32 / WIND_POSITIONS as f32),
    ]
}

pub fn time_rows() -> [Shown; 3] {
    let frozen = world().clock_frozen;
    let minutes = now_minutes();
    [
        ("Time of day", format_time(minutes), minutes as f32 / (DAY_MINUTES - 1) as f32),
        ("Minute", format!("{:02}", minutes % 60), (minutes % 60) as f32 / 59.0),
        ("Freeze time", if frozen { "On" } else { "Off" }.to_owned(), if frozen { 1.0 } else { 0.0 }),
    ]
}

/// One arrow step on the Weather page. `direction` is 1 or -1.
pub fn adjust_weather(row: usize, direction: i32) {
    match row {
        0 => change_weather(direction),
        1 => {
            let mut state = world();
            state.rain = step_position(state.rain, direction, RAIN_POSITIONS);
            // -1 gives rain back to the weather.
            MISC::SET_RAIN(state.rain.checked_sub(1).map_or(-1.0, |tenths| tenths as f32 / 10.0));
        }
        _ => {
            let mut state = world();
            state.wind = step_position(state.wind, direction, WIND_POSITIONS);
            MISC::SET_WIND_SPEED(state.wind.checked_sub(1).map_or(-1.0, |speed| speed as f32));
        }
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

/// Lets go of the clock, rain and wind, for when the plugin is about to stop.
pub fn release() {
    let state = *world();
    if state.clock_frozen {
        set_clock_frozen(false);
    }
    if state.rain != 0 {
        MISC::SET_RAIN(-1.0);
    }
    if state.wind != 0 {
        MISC::SET_WIND_SPEED(-1.0);
    }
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
