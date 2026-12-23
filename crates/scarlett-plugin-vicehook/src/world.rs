//! Controls for the menu's Weather, Time and Visuals pages. These are
//! game-wide, so they stay as chosen when freecam is turned off.

use std::sync::{Mutex, MutexGuard};
use vicehook::natives::{CLOCK, GRAPHICS, MISC};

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
/// The game's own visual filters ("time-cycle modifiers"), by name shown and
/// game name. Position 0 in the menu is no filter, so these start at 1.
const FILTERS: [(&str, &str); 16] = [
    ("Black and white", "blackNwhite"),
    ("Cinema", "cinema"),
    ("Colour temp +", "PhotoMode_ColorTempMax"),
    ("Colour temp -", "PhotoMode_ColorTempMin"),
    ("Vivid", "PhotoMode_VibrancyMax"),
    ("Muted", "PhotoMode_VibrancyMin"),
    ("Bloom", "PhotoMode_BloomMax"),
    ("Colour fringe", "PhotoMode_ChromaticAberration"),
    ("Deep shadows", "PhotoMode_ShadowsDark"),
    ("Mirrored", "PhotoMode_TransformMirrorX"),
    ("Film look 1", "PhotoMode_FilterSpecial05"),
    ("Film look 2", "PhotoMode_FilterSpecial06"),
    ("Film look 3", "PhotoMode_FilterSpecial07"),
    ("Film look 4", "PhotoMode_FilterSpecial08"),
    ("Film look 5", "PhotoMode_FilterSpecial09"),
    ("Film look 6", "PhotoMode_FilterSpecial10"),
];
/// Filter strength is chosen in tenths, from 10% to 100%.
const FULL_STRENGTH: usize = 10;
/// Exposure moves in quarter steps either side of the game's own.
const EXPOSURE_STEPS: i32 = 8;
const EXPOSURE_STEP: f32 = 0.25;
const TIME_STEP_MINUTES: i32 = 30;
const DAY_MINUTES: i32 = 24 * 60;

#[derive(Clone, Copy)]
struct World {
    weather: usize,
    /// The weather before it was first changed, to go back to.
    original_weather: u32,
    weather_frozen: bool,
    clock_frozen: bool,
    filter: usize,
    filter_strength: usize,
    /// In steps of `EXPOSURE_STEP`; 0 is the game's own.
    exposure: i32,
}

static WORLD: Mutex<World> = Mutex::new(World {
    weather: 0,
    original_weather: 0,
    weather_frozen: false,
    clock_frozen: false,
    filter: 0,
    filter_strength: FULL_STRENGTH,
    exposure: 0,
});

fn world() -> MutexGuard<'static, World> {
    WORLD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

type Shown = (&'static str, String, f32);

fn switch(label: &'static str, on: bool) -> Shown {
    (label, if on { "On" } else { "Off" }.to_owned(), if on { 1.0 } else { 0.0 })
}

pub fn weather_rows() -> [Shown; 2] {
    let state = *world();
    let weather = state.weather.checked_sub(1).map_or("Game default", |index| WEATHERS[index].0);
    [
        ("Conditions", weather.to_owned(), state.weather as f32 / WEATHERS.len() as f32),
        switch("Freeze weather", state.weather_frozen),
    ]
}

pub fn visual_rows() -> [Shown; 3] {
    let state = *world();
    let filter = state.filter.checked_sub(1).map_or("None", |index| FILTERS[index].0);
    let exposure = if state.exposure == 0 {
        "Game default".to_owned()
    } else {
        format!("{:+.2}", state.exposure as f32 * EXPOSURE_STEP)
    };
    [
        ("Filter", filter.to_owned(), state.filter as f32 / FILTERS.len() as f32),
        (
            "Filter strength",
            format!("{}%", state.filter_strength * 10),
            state.filter_strength as f32 / FULL_STRENGTH as f32,
        ),
        ("Exposure", exposure, (state.exposure + EXPOSURE_STEPS) as f32 / (EXPOSURE_STEPS * 2) as f32),
    ]
}

pub fn time_rows() -> [Shown; 3] {
    let frozen = world().clock_frozen;
    let minutes = now_minutes();
    [
        ("Time of day", format_time(minutes), minutes as f32 / (DAY_MINUTES - 1) as f32),
        ("Minute", format!("{:02}", minutes % 60), (minutes % 60) as f32 / 59.0),
        switch("Freeze time", frozen),
    ]
}

/// One arrow step on the Weather page. `direction` is 1 or -1.
pub fn adjust_weather(row: usize, direction: i32) {
    match row {
        0 => change_weather(direction),
        _ => set_weather_frozen(direction > 0),
    }
}

/// One arrow step on the Visuals page.
pub fn adjust_visuals(row: usize, direction: i32) {
    let mut state = world();
    match row {
        0 => {
            let next = step_position(state.filter, direction, FILTERS.len());
            if next != state.filter {
                state.filter = next;
                apply_filter(*state);
            }
        }
        1 => {
            state.filter_strength = step_position(state.filter_strength, direction, FULL_STRENGTH).max(1);
            if state.filter != 0 {
                GRAPHICS::SET_TIMECYCLE_MODIFIER_STRENGTH(strength(*state));
            }
        }
        _ => {
            state.exposure = (state.exposure + direction).clamp(-EXPOSURE_STEPS, EXPOSURE_STEPS);
            apply_exposure(state.exposure);
        }
    }
}

fn strength(state: World) -> f32 {
    state.filter_strength as f32 / FULL_STRENGTH as f32
}

fn apply_filter(state: World) {
    match state.filter.checked_sub(1) {
        Some(index) => {
            let name = crate::joaat(FILTERS[index].1);
            GRAPHICS::SET_TRANSITION_TIMECYCLE_MODIFIER(name as i32, 0.0);
            GRAPHICS::SET_TIMECYCLE_MODIFIER_STRENGTH(strength(state));
        }
        None => {
            GRAPHICS::CLEAR_TIMECYCLE_MODIFIER();
            GRAPHICS::SET_TIMECYCLE_MODIFIER_STRENGTH(1.0);
        }
    }
}

fn apply_exposure(steps: i32) {
    let variable = crate::joaat("postfx_exposure");
    if steps == 0 {
        unsafe { vicehook::sys::timecycleVarClear(variable) };
    } else if unsafe { vicehook::sys::timecycleVarSet(variable, steps as f32 * EXPOSURE_STEP) } == 0 {
        vicehook::log("SCARLETT: Exposure is not available on this game build");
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
    if state.filter != 0 {
        apply_filter(World { filter: 0, ..state });
    }
    if state.exposure != 0 {
        apply_exposure(0);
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
