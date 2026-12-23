//! Weather and clock controls for the menu's World page. These are game-wide,
//! so they stay as chosen when freecam is turned off.

use std::sync::{Mutex, MutexGuard};
use vicehook::natives::{CLOCK, MISC};

/// Weather types by (name shown, game name). Position 0 in the menu is the
/// game's own weather, so these start at 1.
const WEATHERS: [(&str, &str); 11] = [
    ("Sunny", "sunny"),
    ("Clear", "am_clear"),
    ("High Pressure", "highpressure"),
    ("Mixed", "am_mixed"),
    ("Fog", "fog"),
    ("Heavy Fog", "am_fog"),
    ("Heavy Rain", "am_heavyrain"),
    ("Thunderstorm", "am_thunder_storm"),
    ("Lightning", "am_thunder_lightning_au"),
    ("Tropical Storm", "am_tropical_storm"),
    ("Hurricane", "hurricane"),
];
const TIME_STEP_MINUTES: i32 = 30;
const DAY_MINUTES: i32 = 24 * 60;

#[derive(Clone, Copy)]
struct World {
    weather: usize,
    /// The weather before it was first changed, to go back to.
    original_weather: u32,
    clock_frozen: bool,
}

static WORLD: Mutex<World> = Mutex::new(World { weather: 0, original_weather: 0, clock_frozen: false });

fn world() -> MutexGuard<'static, World> {
    WORLD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What the menu shows: a value and a slider position for each row.
pub fn rows() -> [(&'static str, String, f32); 3] {
    let state = *world();
    let minutes = now_minutes();
    let weather = state.weather.checked_sub(1).map_or("Game Default", |index| WEATHERS[index].0);
    [
        ("Weather", weather.to_owned(), state.weather as f32 / WEATHERS.len() as f32),
        ("Time of day", format_time(minutes), minutes as f32 / (DAY_MINUTES - 1) as f32),
        (
            "Freeze time",
            if state.clock_frozen { "On" } else { "Off" }.to_owned(),
            if state.clock_frozen { 1.0 } else { 0.0 },
        ),
    ]
}

/// One arrow step on a row of the World page. `direction` is 1 or -1.
pub fn adjust(row: usize, direction: i32) {
    match row {
        0 => change_weather(direction),
        1 => {
            let minutes = step_time(now_minutes(), direction);
            CLOCK::SET_CLOCK_TIME(minutes / 60, minutes % 60, 0, false);
        }
        _ => set_clock_frozen(direction > 0),
    }
}

/// Lets the clock run again, for when the plugin is about to stop.
pub fn release_clock() {
    if world().clock_frozen {
        set_clock_frozen(false);
    }
}

fn set_clock_frozen(frozen: bool) {
    CLOCK::PAUSE_CLOCK(frozen, false);
    world().clock_frozen = frozen;
}

fn change_weather(direction: i32) {
    let mut state = world();
    let next = step_weather(state.weather, direction);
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

fn step_weather(current: usize, direction: i32) -> usize {
    current.saturating_add_signed(direction as isize).min(WEATHERS.len())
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
    fn weather_choice_stops_at_both_ends() {
        assert_eq!(step_weather(0, -1), 0);
        assert_eq!(step_weather(0, 1), 1);
        assert_eq!(step_weather(WEATHERS.len(), 1), WEATHERS.len());
    }
}
