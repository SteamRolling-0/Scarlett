# SCARLETT

**A live-game freecam and virtual photography studio for Grand Theft Auto VI.**

SCARLETT is a Rust-first project for exploring and photographing the GTA VI world through the game's own renderer. It is designed around a runtime-agnostic architecture so different compatible community runtimes can be supported through independent adapters.

> **Development status:** The first ViceHook freecam proof of concept is implemented and builds in Windows CI. It has not yet been tested in a live game session.

## Current workspace

- scarlett-core: shared camera state and capability identifiers.
- scarlett-runtime: runtime adapter contracts and capability reporting.
- scarlett-camera: renderer-independent movement math, including RAGE world-axis handling.
- scarlett-bridge: versioned desktop/plugin message protocol.
- scarlett-plugin-vicehook: initial in-game Rust plugin.

## First freecam proof of concept

- Num Delete toggles the detached camera.
- Mouse movement rotates the camera through a dedicated relative-input hook.
- WASD moves; Space/Ctrl ascends and descends.
- Arrow keys provide slower camera rotation; Q/E roll.
- Z/C adjusts FOV; Left Shift boosts movement speed.
- Gameplay keyboard/mouse input and player control actions are suppressed while freecam is active.
- The player is frozen and streaming focus follows the camera.
- Toggle exit, panic handling and ViceHook plugin reload restore camera/player state and stop the mouse hook.

The initial test is restricted to on-foot sessions. See [docs/FREECAM.md](docs/FREECAM.md) for controls and test instructions.

## Build

On Windows with stable Rust and the MSVC target:

    cargo test --workspace
    cargo build --release -p scarlett-plugin-vicehook

Or package the plugin:

    .\crates\scarlett-plugin-vicehook\build.ps1

The resulting plugin is written to dist/Scarlett.asi. Install it using the loader instructions for the exact ViceHook release you use.

## Runtime compatibility

ViceHook is the first adapter because it provides a Rust plugin SDK and documents compatibility across multiple community runner families. SCARLETT itself is not yet validated on any runner. VISE, modsdk and other host interfaces require separate adapters.

See [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md) and [docs/RUNTIME-RESEARCH.md](docs/RUNTIME-RESEARCH.md).

## Project principles

1. Rust-first implementation.
2. Live game renderer; no offline world reconstruction.
3. Independent host adapters; no VODKA-specific assumptions in shared code.
4. Explicit capability and compatibility status based on tests.
5. Offline/single-player use through documented extension interfaces.

## License

MIT. See [LICENSE](LICENSE).
