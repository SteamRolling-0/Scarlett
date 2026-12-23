//! The menu's Visuals page: photo-mode style effects, applied while freecam is on.
//!
//! Framing, grid and tint are drawn by Scarlett itself. The rest change single
//! values of the game's time cycle through ViceHook. Which names a game build
//! accepts is checked at run time, and only those effects are listed.

use std::sync::{Mutex, MutexGuard};
use vicehook::sys;

/// One game value an effect changes. The first name the game accepts is used.
struct Variable {
    names: &'static [&'static str],
    /// How far one step moves it; negative moves it the other way.
    step: f32,
}

struct Effect {
    label: &'static str,
    variables: &'static [Variable],
    minimum: i32,
    maximum: i32,
    /// The value is never taken below this.
    floor: f32,
}

const fn one(names: &'static [&'static str], step: f32) -> Variable {
    Variable { names, step }
}

const NO_FLOOR: f32 = f32::MIN;
const EFFECTS: [Effect; 9] = [
    Effect { label: "Exposure", variables: &[one(&["postfx_exposure"], 0.25)], minimum: -12, maximum: 12, floor: NO_FLOOR },
    Effect { label: "Saturation", variables: &[one(&["postfx_desaturation"], 0.1)], minimum: -10, maximum: 10, floor: 0.0 },
    Effect { label: "Bloom", variables: &[one(&["postfx_intensity_bloom"], 0.5)], minimum: -5, maximum: 10, floor: 0.0 },
    Effect {
        label: "Temperature",
        variables: &[one(&["postfx_correct_col_r"], 0.03), one(&["postfx_correct_col_b"], -0.03)],
        minimum: -10,
        maximum: 10,
        floor: 0.0,
    },
    Effect { label: "Tint", variables: &[one(&["postfx_correct_col_g"], 0.03)], minimum: -10, maximum: 10, floor: 0.0 },
    Effect {
        label: "Vignette",
        variables: &[one(&["postfx_vignette_intensity", "postfx_vignetting_intensity"], 0.1)],
        minimum: -10,
        maximum: 10,
        floor: 0.0,
    },
    Effect { label: "Film Grain", variables: &[one(&["postfx_noise"], 0.1)], minimum: -10, maximum: 10, floor: 0.0 },
    Effect {
        label: "Chromatic Aberration",
        variables: &[one(&["chrom_aberration_coeff", "postfx_chrom_aberration_coeff"], 0.05)],
        minimum: -10,
        maximum: 10,
        floor: NO_FLOOR,
    },
    Effect {
        label: "Motion Blur",
        variables: &[one(&["postfx_motionblurlength", "postfx_motion_blur_length"], 0.1)],
        minimum: -10,
        maximum: 10,
        floor: 0.0,
    },
];
const MAX_VARIABLES: usize = 2;

/// Frame shapes, as width divided by height.
const FRAMES: [(&str, f32); 6] =
    [("2.39:1", 2.39), ("2:1", 2.0), ("1.85:1", 1.85), ("4:3", 4.0 / 3.0), ("1:1", 1.0), ("9:16", 9.0 / 16.0)];
const GRIDS: [&str; 2] = ["Thirds", "Centre"];
/// (name, colour laid over the picture as 0xRRGGBBAA)
const TINTS: [(&str, u32); 5] =
    [("Warm", 0xFF8A_2A24), ("Cool", 0x2A7C_FF24), ("Sepia", 0x7A4A_1848), ("Night", 0x0818_4868), ("Rose", 0xFF3A_6E22)];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Item {
    Frame,
    Grid,
    Tint,
    Effect(usize),
    ResetAll,
}

#[derive(Clone, Copy)]
struct State {
    frame: usize,
    grid: usize,
    tint: usize,
    steps: [i32; EFFECTS.len()],
    /// The game's own values from before each effect was first changed.
    bases: [[f32; MAX_VARIABLES]; EFFECTS.len()],
    /// The game's variables for each effect it accepts; empty until looked up.
    found: Option<[Option<[u32; MAX_VARIABLES]>; EFFECTS.len()]>,
}

static STATE: Mutex<State> = Mutex::new(State {
    frame: 0,
    grid: 0,
    tint: 0,
    steps: [0; EFFECTS.len()],
    bases: [[0.0; MAX_VARIABLES]; EFFECTS.len()],
    found: None,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn read(variable: u32) -> Option<f32> {
    let mut value = 0.0;
    (unsafe { sys::timecycleVarGet(variable, &mut value) } != 0 && value.is_finite()).then_some(value)
}

/// Asks the game, once, which effects it has.
fn look_up(state: &mut State) -> [Option<[u32; MAX_VARIABLES]>; EFFECTS.len()] {
    if let Some(found) = state.found {
        return found;
    }
    let found: [_; EFFECTS.len()] = std::array::from_fn(|effect| {
        let mut hashes = [0; MAX_VARIABLES];
        for (slot, variable) in hashes.iter_mut().zip(EFFECTS[effect].variables) {
            *slot = variable.names.iter().map(|name| crate::joaat(name)).find(|&hash| read(hash).is_some())?;
        }
        Some(hashes)
    });
    let names = |present: bool| {
        let list: Vec<&str> =
            (0..EFFECTS.len()).filter(|&i| found[i].is_some() == present).map(|i| EFFECTS[i].label).collect();
        list.join(", ")
    };
    vicehook::log(&format!("SCARLETT: Visual effects found: {}; not found: {}", names(true), names(false)));
    state.found = Some(found);
    found
}

fn items(found: &[Option<[u32; MAX_VARIABLES]>]) -> Vec<Item> {
    let effects = (0..found.len()).filter(|&i| found[i].is_some()).map(Item::Effect);
    [Item::Frame, Item::Grid, Item::Tint].into_iter().chain(effects).chain([Item::ResetAll]).collect()
}

fn held(base: f32, steps: i32, step: f32, floor: f32) -> f32 {
    (base + steps as f32 * step).max(floor.min(base))
}

/// Holds an effect at its chosen strength, or lets go of it at zero.
fn apply_effect(state: &State, effect: usize, variables: [u32; MAX_VARIABLES]) {
    let steps = state.steps[effect];
    for (slot, variable) in EFFECTS[effect].variables.iter().enumerate() {
        unsafe {
            if steps == 0 {
                sys::timecycleVarClear(variables[slot]);
            } else {
                let value = held(state.bases[effect][slot], steps, variable.step, EFFECTS[effect].floor);
                sys::timecycleVarSet(variables[slot], value);
            }
        }
    }
}

fn set_steps(state: &mut State, effect: usize, steps: i32) {
    let Some(variables) = look_up(state)[effect] else {
        return;
    };
    // Read the game's value before the first change hides it.
    if state.steps[effect] == 0 && steps != 0 {
        for (slot, &variable) in variables.iter().enumerate().take(EFFECTS[effect].variables.len()) {
            state.bases[effect][slot] = read(variable).unwrap_or(0.0);
        }
    }
    state.steps[effect] = steps;
    apply_effect(state, effect, variables);
}

/// A row for the menu: (label, value, slider position or `None` for a list).
pub type Shown = (&'static str, String, Option<f32>);

fn choice(label: &'static str, position: usize, name: impl FnOnce(usize) -> &'static str) -> Shown {
    let value = position.checked_sub(1).map_or("Off", name);
    (label, value.to_owned(), None)
}

pub fn rows() -> Vec<Shown> {
    let mut state = state();
    let found = look_up(&mut state);
    items(&found)
        .into_iter()
        .map(|item| match item {
            Item::Frame => choice("Frame", state.frame, |i| FRAMES[i].0),
            Item::Grid => choice("Grid", state.grid, |i| GRIDS[i]),
            Item::Tint => choice("Colour Wash", state.tint, |i| TINTS[i].0),
            Item::Effect(effect) => {
                let (steps, range) = (state.steps[effect], &EFFECTS[effect]);
                let value = if steps == 0 { "Default".to_owned() } else { format!("{steps:+}") };
                let ratio = (steps - range.minimum) as f32 / (range.maximum - range.minimum) as f32;
                (range.label, value, Some(ratio))
            }
            Item::ResetAll => ("Reset All", "Press →".to_owned(), None),
        })
        .collect()
}

pub fn row_count() -> usize {
    let mut state = state();
    let found = look_up(&mut state);
    items(&found).len()
}

fn item(state: &mut State, row: usize) -> Option<Item> {
    let found = look_up(state);
    items(&found).get(row).copied()
}

/// Whether a row is a short list, which should repeat slowly when held.
pub fn is_list(row: usize) -> bool {
    !matches!(item(&mut state(), row), Some(Item::Effect(_)))
}

fn cycle(position: usize, direction: i32, last: usize) -> usize {
    position.saturating_add_signed(direction as isize).min(last)
}

/// Left or Right on a row. `direction` is 1 or -1.
pub fn adjust(row: usize, direction: i32, fresh_right: bool) {
    let mut state = state();
    match item(&mut state, row) {
        Some(Item::Frame) => state.frame = cycle(state.frame, direction, FRAMES.len()),
        Some(Item::Grid) => state.grid = cycle(state.grid, direction, GRIDS.len()),
        Some(Item::Tint) => state.tint = cycle(state.tint, direction, TINTS.len()),
        Some(Item::Effect(effect)) => {
            let range = &EFFECTS[effect];
            let steps = (state.steps[effect] + direction).clamp(range.minimum, range.maximum);
            set_steps(&mut state, effect, steps);
        }
        Some(Item::ResetAll) if fresh_right => reset_all(&mut state),
        _ => {}
    }
}

fn reset_all(state: &mut State) {
    (state.frame, state.grid, state.tint) = (0, 0, 0);
    for effect in 0..EFFECTS.len() {
        if state.steps[effect] != 0 {
            set_steps(state, effect, 0);
        }
    }
}

/// Backspace on a row.
pub fn reset(row: usize) {
    let mut state = state();
    match item(&mut state, row) {
        Some(Item::Frame) => state.frame = 0,
        Some(Item::Grid) => state.grid = 0,
        Some(Item::Tint) => state.tint = 0,
        Some(Item::Effect(effect)) => set_steps(&mut state, effect, 0),
        _ => {}
    }
}

/// Brings back the chosen effects when freecam turns on.
pub fn resume() {
    let mut state = state();
    for effect in 0..EFFECTS.len() {
        let steps = state.steps[effect];
        if steps != 0 {
            // Start from zero so the game's current value is read afresh.
            state.steps[effect] = 0;
            set_steps(&mut state, effect, steps);
        }
    }
}

/// Gives the game its own look back, keeping the choices for next time.
pub fn suspend() {
    let state = state();
    let Some(found) = state.found else {
        return;
    };
    for (effect, variables) in found.iter().enumerate() {
        if let (Some(variables), true) = (variables, state.steps[effect] != 0) {
            for &variable in variables.iter().take(EFFECTS[effect].variables.len()) {
                unsafe { sys::timecycleVarClear(variable) };
            }
        }
    }
}

/// The two black bars that crop a window to `frame`, as fractions of it:
/// (x, y, width, height).
fn bars(window: f32, frame: f32) -> [(f32, f32, f32, f32); 2] {
    if frame >= window {
        let height = (1.0 - window / frame) / 2.0;
        [(0.0, 0.0, 1.0, height), (0.0, 1.0 - height, 1.0, height)]
    } else {
        let width = (1.0 - frame / window) / 2.0;
        [(0.0, 0.0, width, 1.0), (1.0 - width, 0.0, width, 1.0)]
    }
}

fn fill((x, y, width, height): (f32, f32, f32, f32), rgba: u32) {
    unsafe { sys::drawGradient(x, y, width, height, rgba, rgba, 0, 0.0, 0.0) };
}

/// Draws the tint, bars and grid. The grid is a guide, so it is left out while
/// the path plays.
pub fn draw(window_aspect: f32, playing: bool) {
    let state = *state();
    if let Some((_, colour)) = state.tint.checked_sub(1).map(|i| TINTS[i]) {
        fill((0.0, 0.0, 1.0, 1.0), colour);
    }
    let frame = state.frame.checked_sub(1).map(|i| FRAMES[i].1);
    if let Some(frame) = frame {
        for bar in bars(window_aspect, frame) {
            fill(bar, 0x0000_00FF);
        }
    }
    if playing || state.grid == 0 {
        return;
    }
    // The grid divides the picture inside the bars.
    let [first, second] = bars(window_aspect, frame.unwrap_or(window_aspect));
    let (left, top) = if first.2 < 1.0 { (first.2, 0.0) } else { (0.0, first.3) };
    let (width, height) = (1.0 - left - if first.2 < 1.0 { second.2 } else { 0.0 }, 1.0 - 2.0 * top);
    let (thin, narrow) = (0.0015, 0.0015 / window_aspect);
    let places: &[f32] = if state.grid == 1 { &[1.0 / 3.0, 2.0 / 3.0] } else { &[0.5] };
    for place in places {
        fill((left + width * place, top, narrow, height), 0xFFFF_FF70);
        fill((left, top + height * place, width, thin), 0xFFFF_FF70);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_crop_to_the_chosen_shape() {
        let [top, bottom] = bars(16.0 / 9.0, 2.39);
        assert!(top.2 == 1.0 && (1.0 - top.3 - bottom.3 - (16.0 / 9.0) / 2.39).abs() < 1e-5);
        let [left, right] = bars(16.0 / 9.0, 1.0);
        assert!(left.3 == 1.0 && (1.0 - left.2 - right.2 - 9.0 / 16.0).abs() < 1e-5);
    }

    #[test]
    fn effects_move_from_the_games_value_and_stop_at_the_floor() {
        assert_eq!(held(1.0, 2, 0.25, NO_FLOOR), 1.5);
        assert_eq!(held(0.5, -10, 0.1, 0.0), 0.0);
        // A game value already under the floor is not forced up to it.
        assert_eq!(held(-1.0, -1, 0.5, 0.0), -1.0);
        assert_eq!(cycle(0, -1, 3), 0);
        assert_eq!(cycle(3, 1, 3), 3);
    }

    #[test]
    fn only_accepted_effects_are_listed() {
        let mut found = [None; EFFECTS.len()];
        found[0] = Some([1, 0]);
        assert_eq!(items(&found), [Item::Frame, Item::Grid, Item::Tint, Item::Effect(0), Item::ResetAll]);
    }
}
