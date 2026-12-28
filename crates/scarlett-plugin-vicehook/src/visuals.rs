//! The menu's Photo page: taking stills, framing and looks drawn by Scarlett
//! over the picture, and the vehicle's visibility and lights.
//!
//! They are layers on the overlay, not changes to the game's rendering. The
//! game runs plugin code on only some frames, so anything that has to be renewed
//! every frame flickers; an overlay stays up until it is drawn again.

use std::sync::{Mutex, MutexGuard};
use vicehook::natives::{ENTITY, PLAYER, VEHICLE};
use vicehook::{sys, Entity};

/// A look with a slider.
struct Slider {
    label: &'static str,
    minimum: i32,
    maximum: i32,
}

const SLIDERS: [Slider; 5] = [
    Slider { label: "Exposure", minimum: -10, maximum: 10 },
    Slider { label: "Temperature", minimum: -10, maximum: 10 },
    Slider { label: "Tint", minimum: -10, maximum: 10 },
    Slider { label: "Vignette", minimum: 0, maximum: 10 },
    Slider { label: "Edge Blur", minimum: 0, maximum: 10 },
];
const EXPOSURE: usize = 0;
const TEMPERATURE: usize = 1;
const TINT: usize = 2;
const VIGNETTE: usize = 3;
const EDGE_BLUR: usize = 4;
const HEADLIGHTS: [&str; 3] = ["Off", "On", "High Beam"];
const INDICATORS: [&str; 3] = ["Left", "Right", "Hazards"];

/// Frame shapes, as width divided by height.
const FRAMES: [(&str, f32); 9] = [
    ("2.39:1", 2.39),
    ("2.35:1", 2.35),
    ("2:1", 2.0),
    ("1.85:1", 1.85),
    ("16:9", 16.0 / 9.0),
    ("4:3", 4.0 / 3.0),
    ("1:1", 1.0),
    ("4:5", 0.8),
    ("9:16", 9.0 / 16.0),
];
const GRIDS: [&str; 2] = ["Thirds", "Centre"];
/// (name, colour laid over the picture as 0xRRGGBBAA)
const WASHES: [(&str, u32); 3] = [("Sepia", 0x7A4A_1848), ("Night", 0x0818_4868), ("Rose", 0xFF3A_6E22)];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Item {
    TakePhoto,
    Vehicle,
    Headlights,
    Indicators,
    Frame,
    Grid,
    Wash,
    Slider(usize),
    ResetAll,
}

const ITEMS: [Item; 13] = [
    Item::TakePhoto,
    Item::Frame,
    Item::Grid,
    Item::Wash,
    Item::Slider(EXPOSURE),
    Item::Slider(TEMPERATURE),
    Item::Slider(TINT),
    Item::Slider(VIGNETTE),
    Item::Slider(EDGE_BLUR),
    Item::Vehicle,
    Item::Headlights,
    Item::Indicators,
    Item::ResetAll,
];

#[derive(Clone, Copy)]
struct State {
    frame: usize,
    grid: usize,
    wash: usize,
    steps: [i32; SLIDERS.len()],
    hide_vehicle: bool,
    /// Positions in the lists, one past; 0 is the game's own.
    headlights: usize,
    indicators: usize,
    /// The vehicle those were applied to.
    vehicle: Option<Entity>,
}

const OFF: State = State {
    frame: 0,
    grid: 0,
    wash: 0,
    steps: [0; SLIDERS.len()],
    hide_vehicle: false,
    headlights: 0,
    indicators: 0,
    vehicle: None,
};
static STATE: Mutex<State> = Mutex::new(OFF);

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl State {
    fn has_layers(&self) -> bool {
        self.frame != 0 || self.wash != 0 || self.steps.iter().any(|&steps| steps != 0)
    }
}

/// Whether anything of Scarlett's is drawn that belongs in a photo.
pub fn has_layers() -> bool {
    state().has_layers()
}

/// A row for the menu: (label, value, slider position or `None` for a list).
pub type Shown = (&'static str, String, Option<f32>);

fn choice(label: &'static str, position: usize, name: impl FnOnce(usize) -> &'static str) -> Shown {
    let value = position.checked_sub(1).map_or("Off", name);
    (label, value.to_owned(), None)
}

pub fn rows() -> Vec<Shown> {
    let state = *state();
    ITEMS
        .into_iter()
        .map(|item| match item {
            Item::TakePhoto => ("Take Photo", "Press →".to_owned(), None),
            Item::Vehicle => ("Vehicle", if state.hide_vehicle { "Hidden" } else { "Visible" }.to_owned(), None),
            Item::Headlights => (
                "Headlights",
                state.headlights.checked_sub(1).map_or("Game Default", |i| HEADLIGHTS[i]).to_owned(),
                None,
            ),
            Item::Indicators => choice("Indicators", state.indicators, |i| INDICATORS[i]),
            Item::Frame => choice("Frame", state.frame, |i| FRAMES[i].0),
            Item::Grid => choice("Grid", state.grid, |i| GRIDS[i]),
            Item::Wash => choice("Colour Wash", state.wash, |i| WASHES[i].0),
            Item::Slider(index) => {
                let (steps, range) = (state.steps[index], &SLIDERS[index]);
                let value = if steps == 0 { "Off".to_owned() } else { format!("{steps:+}") };
                let ratio = (steps - range.minimum) as f32 / (range.maximum - range.minimum) as f32;
                (range.label, value, Some(ratio))
            }
            Item::ResetAll => ("Reset All", "Press →".to_owned(), None),
        })
        .collect()
}

pub fn row_count() -> usize {
    ITEMS.len()
}

/// Whether a row is a short list, which should repeat slowly when held.
pub fn is_list(row: usize) -> bool {
    !matches!(ITEMS.get(row), Some(Item::Slider(_)))
}

fn cycle(position: usize, direction: i32, last: usize) -> usize {
    position.saturating_add_signed(direction as isize).min(last)
}

/// Left or Right on a row. `direction` is 1 or -1. Returns true when a photo was
/// asked for.
pub fn adjust(row: usize, direction: i32, fresh_right: bool) -> bool {
    let mut state = state();
    match ITEMS.get(row).copied() {
        Some(Item::TakePhoto) => return fresh_right,
        Some(Item::Frame) => state.frame = cycle(state.frame, direction, FRAMES.len()),
        Some(Item::Grid) => state.grid = cycle(state.grid, direction, GRIDS.len()),
        Some(Item::Wash) => state.wash = cycle(state.wash, direction, WASHES.len()),
        Some(Item::Slider(index)) => {
            let range = &SLIDERS[index];
            state.steps[index] = (state.steps[index] + direction).clamp(range.minimum, range.maximum);
        }
        Some(Item::Vehicle) => {
            state.hide_vehicle = direction > 0;
            apply_vehicle(&mut state);
        }
        Some(Item::Headlights) => {
            state.headlights = cycle(state.headlights, direction, HEADLIGHTS.len());
            apply_vehicle(&mut state);
        }
        Some(Item::Indicators) => {
            state.indicators = cycle(state.indicators, direction, INDICATORS.len());
            apply_vehicle(&mut state);
        }
        Some(Item::ResetAll) if fresh_right => reset_all(&mut state),
        _ => {}
    }
    false
}

/// Backspace on a row.
pub fn reset(row: usize) {
    let mut state = state();
    match ITEMS.get(row).copied() {
        Some(Item::Frame) => state.frame = 0,
        Some(Item::Grid) => state.grid = 0,
        Some(Item::Wash) => state.wash = 0,
        Some(Item::Slider(index)) => state.steps[index] = 0,
        Some(Item::Vehicle) => {
            state.hide_vehicle = false;
            apply_vehicle(&mut state);
        }
        Some(Item::Headlights) => {
            state.headlights = 0;
            apply_vehicle(&mut state);
        }
        Some(Item::Indicators) => {
            state.indicators = 0;
            apply_vehicle(&mut state);
        }
        _ => {}
    }
}

/// Puts the vehicle back as the game had it, for when freecam ends.
pub fn restore_vehicle() {
    let mut state = state();
    if let Some(vehicle) = state.vehicle.take() {
        dress(vehicle, false, 0, 0);
    }
    (state.hide_vehicle, state.headlights, state.indicators) = (false, 0, 0);
}

fn reset_all(state: &mut State) {
    if let Some(vehicle) = state.vehicle {
        dress(vehicle, false, 0, 0);
    }
    *state = OFF;
}

/// Applies the choices to the vehicle the player last used.
fn apply_vehicle(state: &mut State) {
    let vehicle = PLAYER::GET_PLAYERS_LAST_VEHICLE();
    if !vehicle.valid() || !ENTITY::DOES_ENTITY_EXIST(vehicle) {
        vicehook::notify("SCARLETT: Use a vehicle, get out, then try again");
        (state.hide_vehicle, state.headlights, state.indicators) = (false, 0, 0);
        return;
    }
    state.vehicle = Some(vehicle);
    dress(vehicle, state.hide_vehicle, state.headlights, state.indicators);
}

fn dress(vehicle: Entity, hidden: bool, headlights: usize, indicators: usize) {
    if !ENTITY::DOES_ENTITY_EXIST(vehicle) {
        return;
    }
    ENTITY::SET_ENTITY_VISIBLE(vehicle, !hidden);
    // 0 leaves the lights to the game, 1 forces them off and 2 on.
    let lights = match headlights {
        0 => 0,
        1 => 1,
        _ => 2,
    };
    VEHICLE::SET_VEHICLE_LIGHTS(vehicle, lights);
    VEHICLE::SET_VEHICLE_FULLBEAM(vehicle, headlights == 3);
    // The second argument picks the side: true for the left.
    VEHICLE::SET_VEHICLE_INDICATOR_LIGHTS(vehicle, true, matches!(indicators, 1 | 3));
    VEHICLE::SET_VEHICLE_INDICATOR_LIGHTS(vehicle, false, matches!(indicators, 2 | 3));
}

/// A full-screen colour for a slider either side of zero: 0xRRGGBBAA, or
/// `None` at zero. `strongest` is the opacity at ten steps.
fn layer(steps: i32, down: u32, up: u32, strongest: f32) -> Option<u32> {
    let colour = if steps < 0 { down } else { up };
    let alpha = (steps.unsigned_abs().min(10) as f32 / 10.0 * strongest * 255.0).round() as u32;
    (steps != 0).then_some((colour << 8) | alpha)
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

fn gradient((x, y, width, height): (f32, f32, f32, f32), from: u32, to: u32, across: bool) {
    unsafe { sys::drawGradient(x, y, width, height, from, to, i32::from(across), 0.0, 0.0) };
}

/// Blurs the top and bottom of the picture, a stand-in for depth of field.
/// Needs ViceHook's overlay drawn in the game's frame, which is its default.
fn edge_blur(steps: i32) {
    let strength = steps.clamp(0, 10) as f32 * 0.002;
    if strength == 0.0 {
        return;
    }
    // Two bands each side, so the blur eases in.
    for (y, height, share) in [(0.0, 0.12, 1.0), (0.12, 0.14, 0.45), (0.74, 0.14, 0.45), (0.88, 0.12, 1.0)] {
        unsafe { sys::drawBlur(0.0, y, 1.0, height, strength * share, 0) };
    }
}

/// Darkens towards the edges of the screen.
fn vignette(steps: i32) {
    let dark = (steps.clamp(0, 10) as f32 * 20.0) as u32;
    if dark == 0 {
        return;
    }
    let (deep, wide) = (0.35, 0.28);
    gradient((0.0, 0.0, 1.0, deep), dark, 0, false);
    gradient((0.0, 1.0 - deep, 1.0, deep), 0, dark, false);
    gradient((0.0, 0.0, wide, 1.0), dark, 0, true);
    gradient((1.0 - wide, 0.0, wide, 1.0), 0, dark, true);
}

pub fn wash_count() -> usize {
    WASHES.len()
}

pub fn wash_name(wash: usize) -> &'static str {
    wash.checked_sub(1).and_then(|index| WASHES.get(index)).map_or("Off", |wash| wash.0)
}

/// A marker's own look, under the Photo page's.
pub fn draw_marker_look(wash: usize, blur: i32) {
    edge_blur(blur);
    if let Some(&(_, colour)) = wash.checked_sub(1).and_then(|index| WASHES.get(index)) {
        fill((0.0, 0.0, 1.0, 1.0), colour);
    }
}

/// Draws the looks, bars and grid. The grid is a guide, so it is left out while
/// the path plays.
pub fn draw(window_aspect: f32, playing: bool) {
    let state = *state();
    let screen = (0.0, 0.0, 1.0, 1.0);
    edge_blur(state.steps[EDGE_BLUR]);
    let layers = [
        layer(state.steps[EXPOSURE], 0x00_0000, 0xFF_FFFF, 0.6),
        layer(state.steps[TEMPERATURE], 0x1E_78FF, 0xFF_8A1E, 0.3),
        layer(state.steps[TINT], 0x2E_C850, 0xE0_32C8, 0.25),
        state.wash.checked_sub(1).map(|i| WASHES[i].1),
    ];
    for colour in layers.into_iter().flatten() {
        fill(screen, colour);
    }
    vignette(state.steps[VIGNETTE]);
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
    fn sliders_make_no_layer_at_zero_and_stronger_ones_further_out() {
        assert_eq!(layer(0, 0x00_0000, 0xFF_FFFF, 0.6), None);
        assert_eq!(layer(10, 0x00_0000, 0xFF_FFFF, 0.6), Some(0xFFFF_FF99));
        assert_eq!(layer(-5, 0x00_0000, 0xFF_FFFF, 0.6), Some(0x0000_004D));
        assert_eq!(cycle(0, -1, 3), 0);
        assert_eq!(cycle(3, 1, 3), 3);
    }
}
