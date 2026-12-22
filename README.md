# SCARLETT

**A live-game freecam and virtual photography studio for Grand Theft Auto VI.**

SCARLETT is a Rust-first project for exploring and photographing the GTA VI world through the game's own renderer. It is designed around a runtime-agnostic architecture so that different compatible community runtimes can be supported through independent adapters.

> **Development status:** Foundation underway. The shared Rust crates and initial ViceHook adapter scaffold are in place. SCARLETT itself has not yet been validated in-game.

## Project goals

- Detached freecam with movement, orbit, pan, tilt, zoom and speed controls.
- Live-game rendering; no offline world reconstruction.
- Runtime adapters with explicit capability detection and compatibility status.
- Time and weather controls where the target runtime exposes safe, verified interfaces.
- Camera presets, location bookmarks and cinematic camera paths.
- A desktop photography workflow with clean capture controls.

## Rust workspace

- scarlett-core: shared types, camera state and capability model.
- scarlett-runtime: runtime adapter interfaces and capability reporting.
- scarlett-camera: renderer-independent camera movement math.
- scarlett-bridge: versioned desktop/plugin message protocol.
- scarlett-plugin-vicehook: initial in-game host adapter.
- scarlett-desktop: planned desktop photography studio.

Rust is used throughout. Where a host exposes a C ABI, SCARLETT will call it through a small, explicit FFI boundary rather than moving the implementation to C++.

## Architecture principles

1. Runtime-independent camera state, commands and capabilities.
2. Independent adapters for each host; no VODKA-specific assumptions in shared code.
3. Capability status is based on evidence and testing.
4. Offline/single-player photography using documented extension interfaces.
5. Camera and environment changes must be restored when disabled or unloaded.

## First milestone: detached-camera proof of concept

1. Load a minimal Rust plugin through the initial runtime adapter.
2. Read the active gameplay camera pose.
3. Create and activate a detached script camera.
4. Drive its position and orientation from input.
5. Update streaming focus around the free camera and verify world rendering.
6. Restore the original camera and streaming focus on exit/unload.

The camera native catalogue is a research lead, not proof that the full detached-camera sequence works in-game. Each operation will be validated before being exposed as supported.

## Build

Requires stable Rust and the x86_64-pc-windows-msvc target for the initial Windows plugin.

PowerShell commands:

    cargo test --workspace
    cargo build --release -p scarlett-plugin-vicehook

The plugin packaging script is at crates/scarlett-plugin-vicehook/build.ps1.

## Compatibility

See docs/COMPATIBILITY.md and docs/RUNTIME-RESEARCH.md.

## License

MIT. See LICENSE.
