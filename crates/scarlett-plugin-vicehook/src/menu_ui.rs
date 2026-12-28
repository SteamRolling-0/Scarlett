//! The camera settings panel. The layout is built as a list of shapes and text,
//! then handed to ViceHook's overlay.
//!
//! All layout numbers are fractions of the window *height*, so the panel keeps
//! its proportions (and round things stay round) on any aspect ratio.

use std::ffi::CString;
use vicehook::sys;

const MARGIN: f32 = 0.035;
/// Overall size of the panel; the layout below is drawn at 1.0.
const SCALE: f32 = 0.82;
const FADE_SECONDS: f32 = 0.18;
const WIDTH: f32 = 0.355;
/// Where the first setting card starts, and the space below the key hints.
const ROWS_TOP: f32 = 0.100;
const FOOTER_SPACE: f32 = 0.056;
const PADDING: f32 = 0.022;
const ROW_HEIGHT: f32 = 0.088;
const ROW_GAP: f32 = 0.012;
const ACTION_HEIGHT: f32 = 0.056;
const HINT_ROW: f32 = 0.036;
pub const PAGES: [&str; 6] = ["Camera", "Tools", "Editor", "Photo", "World", "Scene"];
/// Pages where Backspace resets a setting.
const CAMERA_PAGE: usize = 0;
const VISUALS_PAGE: usize = 3;
const TEXT: u32 = 0xF4F7F9FF;
const MUTED: u32 = 0x8D99A8FF;
const ACCENT: u32 = 0xFF2B1CFF;
const ACCENT_END: u32 = 0xFF5A48FF;
const WARNING: u32 = 0xF2C57CFF;

#[derive(Clone, Copy)]
pub enum Align {
    Left = 0,
    Centre = 1,
    Right = 2,
}

#[derive(Clone, Copy)]
pub enum Weight {
    Regular,
    Semibold,
}

/// One thing to draw. `x`, `y`, `w`, `h` are already window fractions.
pub enum Shape {
    Box {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        from: u32,
        to: u32,
        across: bool,
        radius: f32,
        /// Zero fills the box; anything above draws only its outline.
        line: f32,
    },
    Text {
        text: String,
        x: f32,
        y: f32,
        size: f32,
        rgba: u32,
        align: Align,
        weight: Weight,
    },
}

pub struct Row {
    pub label: &'static str,
    pub value: String,
    /// Slider position, 0 to 1.
    pub ratio: f32,
    /// A typed value outside the slider's range.
    pub custom: bool,
    /// Actions have no slider and take a shorter card.
    pub slider: bool,
}

pub struct Menu<'a> {
    pub rows: Vec<Row>,
    /// An index into `PAGES`.
    pub page: usize,
    pub selected: usize,
    /// (selected row, row count), counting from 1, when the list scrolls.
    pub position: Option<(usize, usize)>,
    /// The text typed so far, while entering an exact value.
    pub typing: Option<&'a str>,
    /// A line about the selected row.
    pub help: Option<&'a str>,
}

struct Canvas {
    aspect: f32,
    shapes: Vec<Shape>,
}

impl Canvas {
    #[allow(clippy::too_many_arguments)]
    fn push_box(&mut self, x: f32, y: f32, w: f32, h: f32, from: u32, to: u32, across: bool, radius: f32, line: f32) {
        self.shapes.push(Shape::Box {
            x: x / self.aspect,
            y,
            w: w / self.aspect,
            h,
            from,
            to,
            across,
            radius,
            line,
        });
    }

    fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, rgba: u32, radius: f32) {
        self.push_box(x, y, w, h, rgba, rgba, false, radius, 0.0);
    }

    fn outline(&mut self, x: f32, y: f32, w: f32, h: f32, rgba: u32, radius: f32) {
        self.push_box(x, y, w, h, rgba, rgba, false, radius, 0.0012);
    }

    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, text: &str, x: f32, y: f32, size: f32, rgba: u32, align: Align, weight: Weight) {
        self.shapes.push(Shape::Text {
            text: text.to_owned(),
            x: x / self.aspect,
            y,
            size,
            rgba,
            align,
            weight,
        });
    }

    /// A small keycap followed by what the key does.
    fn hint(&mut self, x: f32, y: f32, key_width: f32, key: &str, action: &str) {
        self.fill(x, y, key_width, 0.028, 0xFFFFFF12, 0.008);
        self.outline(x, y, key_width, 0.028, 0xFFFFFF1C, 0.008);
        self.text(key, x + key_width / 2.0, y + 0.005, 0.015, TEXT, Align::Centre, Weight::Semibold);
        self.text(action, x + key_width + 0.009, y + 0.005, 0.015, MUTED, Align::Left, Weight::Regular);
    }
}

/// `aspect` is the window's width divided by its height.
pub fn layout(menu: &Menu, aspect: f32) -> Vec<Shape> {
    let mut canvas = Canvas { aspect, shapes: Vec::with_capacity(64) };
    let (x, y) = (MARGIN, MARGIN);
    let left = x + PADDING;
    let inner = WIDTH - PADDING * 2.0;
    let right = left + inner;
    // The panel is as tall as its page needs.
    let card_height = |row: &Row| if row.slider { ROW_HEIGHT } else { ACTION_HEIGHT };
    let cards: f32 = menu.rows.iter().map(|row| card_height(row) + ROW_GAP).sum();
    let footer = y + ROWS_TOP + cards + 0.008;
    // Pages with typing or reset have a second line of hints.
    let resets = menu.page == CAMERA_PAGE || menu.page == VISUALS_PAGE;
    let extra = if resets && menu.typing.is_none() { HINT_ROW } else { 0.0 };
    let about = if menu.help.is_some() && menu.typing.is_none() { HINT_ROW } else { 0.0 };
    let height = footer + FOOTER_SPACE + extra + about - y;

    // A soft shadow from a few faint, growing layers.
    for step in 1..=3 {
        let grow = step as f32 * 0.004;
        canvas.fill(x - grow, y - grow + 0.006, WIDTH + grow * 2.0, height + grow * 2.0, 0x00000018, 0.030 + grow);
    }
    canvas.push_box(x, y, WIDTH, height, 0x1A202BF2, 0x0F131BF2, false, 0.030, 0.0);
    canvas.outline(x, y, WIDTH, height, 0xFFFFFF1A, 0.030);

    // Header.
    canvas.text("SCARLETT", left, y + 0.027, 0.026, TEXT, Align::Left, Weight::Semibold);
    // Equal slots, so the names are evenly spread whatever their length.
    let slot = inner / PAGES.len() as f32;
    for (page, name) in PAGES.into_iter().enumerate() {
        let centre = left + slot * (page as f32 + 0.5);
        let active = page == menu.page;
        if active {
            canvas.fill(centre - slot / 2.0 + 0.002, y + 0.061, slot - 0.004, 0.028, 0xFF2B1C2E, 0.015);
        }
        canvas.text(name, centre, y + 0.068, 0.0132, if active { TEXT } else { MUTED }, Align::Centre, Weight::Semibold);
    }

    let pill = 0.124;
    canvas.fill(right - pill, y + 0.025, pill, 0.030, 0xFF2B1C2E, 0.015);
    canvas.text("Num Enter: Close", right - pill / 2.0, y + 0.0315, 0.013, 0xFF7A6EFF, Align::Centre, Weight::Semibold);

    // One card per setting.
    let mut next_top = y + ROWS_TOP;
    for (index, row) in menu.rows.iter().enumerate() {
        let top = next_top;
        let card = card_height(row);
        next_top += card + ROW_GAP;
        let selected = index == menu.selected;
        let card_x = left - 0.008;
        let card_w = inner + 0.016;
        canvas.fill(card_x, top, card_w, card, if selected { 0xFFFFFF12 } else { 0xFFFFFF07 }, 0.020);
        if selected {
            canvas.outline(card_x, top, card_w, card, 0xFF2B1C99, 0.020);
        }

        let text_left = left + 0.010;
        let text_right = right - 0.010;
        let track = text_right - text_left;
        let value_colour = if row.custom { WARNING } else { TEXT };
        canvas.text(row.label, text_left, top + 0.019, 0.0175, if selected { TEXT } else { MUTED }, Align::Left, Weight::Regular);
        canvas.text(&row.value, text_right, top + 0.016, 0.020, value_colour, Align::Right, Weight::Semibold);

        if !row.slider {
            continue;
        }
        let ratio = row.ratio.clamp(0.0, 1.0);
        let track_y = top + 0.060;
        canvas.fill(text_left, track_y, track, 0.006, 0xFFFFFF18, 0.003);
        if ratio > 0.0 {
            canvas.push_box(text_left, track_y, (track * ratio).max(0.006), 0.006, ACCENT, ACCENT_END, true, 0.003, 0.0);
        }

        // Round slider handle, with a glow when selected.
        let knob = 0.018;
        let centre_x = text_left + knob / 2.0 + (track - knob) * ratio;
        let centre_y = track_y + 0.003;
        if selected {
            let glow = 0.030;
            canvas.fill(centre_x - glow / 2.0, centre_y - glow / 2.0, glow, glow, 0xFF2B1C4D, glow / 2.0);
        }
        canvas.fill(centre_x - knob / 2.0, centre_y - knob / 2.0, knob, knob, 0xFFFFFFFF, knob / 2.0);
    }

    // Footer: key hints, or the value being typed.
    match menu.typing {
        Some(typed) => {
            canvas.fill(left, footer - 0.002, inner, 0.042, 0x00000050, 0.014);
            canvas.outline(left, footer - 0.002, inner, 0.042, 0xFF2B1CB0, 0.014);
            canvas.text(&format!("{typed}|"), left + 0.016, footer + 0.008, 0.021, TEXT, Align::Left, Weight::Semibold);
            let centre = left + inner / 2.0;
            canvas.text("Enter: Apply   Esc: Cancel", centre, footer + 0.052, 0.0145, MUTED, Align::Centre, Weight::Regular);
        }
        None => {
            if let Some(help) = menu.help {
                canvas.fill(left, footer, inner, 0.001, 0xFFFFFF18, 0.0);
                canvas.text(help, left, footer + 0.012, 0.0140, MUTED, Align::Left, Weight::Regular);
            }
            let footer = footer + about;
            // One line for moving around; a second for this page's extras.
            let third = inner / 3.0;
            canvas.hint(left, footer + 0.004, 0.040, "↑ ↓", "Select");
            canvas.hint(left + third + 0.006, footer + 0.004, 0.040, "← →", "Adjust");
            canvas.hint(left + third * 2.0 + 0.012, footer + 0.004, 0.040, "Tab", "Page");
            if resets {
                canvas.hint(left, footer + 0.040, 0.052, "Bksp", "Reset");
            }
            if menu.page == CAMERA_PAGE {
                canvas.hint(left + third + 0.006, footer + 0.040, 0.040, "T", "Type");
            }
        }
    }

    // A scroll bar beside a list that doesn't all fit.
    if let Some((row, count)) = menu.position.filter(|&(_, count)| count > menu.rows.len()) {
        let (top, track) = (y + ROWS_TOP, cards - ROW_GAP);
        let thumb = (track * menu.rows.len() as f32 / count.max(1) as f32).min(track);
        let along = row.saturating_sub(1) as f32 / count.saturating_sub(1).max(1) as f32;
        let bar = x + WIDTH - 0.009;
        canvas.fill(bar, top, 0.004, track, 0xFFFFFF10, 0.002);
        canvas.fill(bar, top + (track - thumb) * along, 0.004, thumb, 0xFF2B1CD0, 0.002);
    }

    canvas.shapes
}

/// Moves the fade (0 hidden, 1 fully shown) towards open or closed.
pub fn step_fade(fade: f32, open: bool, delta_seconds: f32) -> f32 {
    let step = delta_seconds.max(0.0) / FADE_SECONDS;
    (if open { fade + step } else { fade - step }).clamp(0.0, 1.0)
}

fn faded(rgba: u32, opacity: f32) -> u32 {
    let alpha = ((rgba & 0xFF) as f32 * opacity).round() as u32;
    (rgba & 0xFFFF_FF00) | alpha.min(0xFF)
}

/// Shrinks the panel towards its top left corner and applies the fade.
fn finish(shapes: &mut [Shape], aspect: f32, fade: f32) {
    // Ease in and out, so the fade does not start or stop abruptly.
    let opacity = fade * fade * (3.0 - 2.0 * fade);
    let (left, top) = (MARGIN / aspect, MARGIN);
    for shape in shapes {
        match shape {
            Shape::Box { x, y, w, h, from, to, radius, line, .. } => {
                *x = left + (*x - left) * SCALE;
                *y = top + (*y - top) * SCALE;
                *w *= SCALE;
                *h *= SCALE;
                *radius *= SCALE;
                *line *= SCALE;
                *from = faded(*from, opacity);
                *to = faded(*to, opacity);
            }
            Shape::Text { x, y, size, rgba, .. } => {
                *x = left + (*x - left) * SCALE;
                *y = top + (*y - top) * SCALE;
                *size *= SCALE;
                *rgba = faded(*rgba, opacity);
            }
        }
    }
}

pub fn draw(menu: &Menu, aspect: f32, fade: f32) {
    // ViceHook hands back the same number for a font it has already made, and
    // -1 (drawn with its default font) if Windows has no such family.
    let font = |weight| unsafe { sys::createFont(c"Segoe UI".as_ptr(), weight, 0) };
    let regular = font(400);
    let semibold = font(600);

    let mut shapes = layout(menu, aspect);
    finish(&mut shapes, aspect, fade);
    for shape in shapes {
        match shape {
            Shape::Box { x, y, w, h, from, to, across, radius, line } => unsafe {
                sys::drawGradient(x, y, w, h, from, to, i32::from(across), radius, line);
            },
            Shape::Text { text, x, y, size, rgba, align, weight } => {
                let Ok(text) = CString::new(text) else {
                    continue;
                };
                let font = match weight {
                    Weight::Regular => regular,
                    Weight::Semibold => semibold,
                };
                unsafe { sys::drawTextFont(text.as_ptr(), x, y, size, rgba, align as i32, font) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(typing: Option<&str>) -> Menu<'_> {
        let row = |label, value: &str, ratio| Row { label, value: value.into(), ratio, custom: false, slider: true };
        Menu {
            rows: vec![
                row("Look Sensitivity", "1.00x", 0.17),
                row("Movement Speed", "14.0 u/s", 0.12),
                row("Shift Boost", "3.00x", 0.22),
            ],
            page: 0,
            selected: 0,
            position: None,
            typing,
            help: None,
        }
    }

    #[test]
    fn fade_runs_from_hidden_to_shown_and_back() {
        assert_eq!(step_fade(0.0, true, 1.0), 1.0);
        assert_eq!(step_fade(1.0, false, 1.0), 0.0);
        let halfway = step_fade(0.0, true, FADE_SECONDS / 2.0);
        assert!((halfway - 0.5).abs() < 1e-6);
        assert_eq!(faded(0x1234_56FF, 0.0), 0x1234_5600);
        assert_eq!(faded(0x1234_5680, 1.0), 0x1234_5680);
    }

    #[test]
    fn panel_stays_on_screen_at_common_aspect_ratios() {
        for aspect in [4.0 / 3.0, 16.0 / 9.0, 32.0 / 9.0] {
            for typing in [None, Some("12.5")] {
                for shape in layout(&menu(typing), aspect) {
                    if let Shape::Box { x, y, w, h, .. } = shape {
                        assert!(x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0);
                        assert!(x + w <= 1.0 && y + h <= 1.0);
                    }
                }
            }
        }
    }
}
