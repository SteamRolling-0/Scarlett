//! Initial host-side probe. Camera calls are intentionally not enabled until
//! the complete create/activate/focus/restore sequence is validated.

vicehook::plugin!(main);

fn main() {
    vicehook::log("SCARLETT: ViceHook Rust adapter loaded");
    vicehook::notify("SCARLETT adapter loaded");

    loop {
        // ViceHook requires script callbacks to yield every game frame.
        vicehook::wait(0);
    }
}
