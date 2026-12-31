//! The on-screen list of controls, shown with H.

use std::ffi::CString;
use vicehook::sys;

const LINES: [(&str, &str); 14] = [
    ("W A S D", "Move"),
    ("Space / Ctrl", "Up / Down"),
    ("Mouse, Arrows", "Look"),
    ("Q / E, R", "Roll, Level"),
    ("Z / C", "Zoom"),
    ("Shift / Alt", "Faster / Precise"),
    ("- / =", "Camera speed"),
    ("F", "Freeze the world"),
    ("K", "Take photo"),
    ("M, [ ]", "Add, step markers"),
    ("P", "Play or stop shot"),
    ("Num *", "Record replay"),
    ("Num Enter", "Menu"),
    ("Num Del", "Leave freecam"),
    ("H", "Close this list"),
];

fn text(content: &str, x: f32, y: f32, size: f32, rgba: u32, align: i32, font: i32) {
    if let Ok(content) = CString::new(content) {
        unsafe { sys::drawTextFont(content.as_ptr(), x, y, size, rgba, align, font) };
    }
}

/// Draws the list down the right side of the screen.
pub fn draw(aspect: f32) {
    let font = |weight| unsafe { sys::createFont(c"Segoe UI".as_ptr(), weight, 0) };
    let (regular, semibold) = (font(400), font(600));
    let (width, step) = (0.46 / aspect, 0.030);
    let (left, top) = (1.0 - width - 0.03 / aspect, 0.16);
    let height = 0.075 + step * LINES.len() as f32;
    unsafe { sys::drawGradient(left, top, width, height, 0x1A20_2BF2, 0x0F13_1BF2, 0, 0.024, 0.0) };
    text("Controls", left + 0.022 / aspect, top + 0.018, 0.024, 0xF4F7_F9FF, 0, semibold);
    for (index, (key, action)) in LINES.iter().enumerate() {
        let y = top + 0.062 + step * index as f32;
        text(key, left + 0.022 / aspect, y, 0.0165, 0xFF7A_6EFF, 0, semibold);
        text(action, left + width - 0.022 / aspect, y, 0.0165, 0xF4F7_F9FF, 2, regular);
    }
}
