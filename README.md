# SCARLETT

**A live-game freecam and virtual photography studio for Grand Theft Auto VI.**

SCARLETT is a Rust-first project for exploring and photographing the GTA VI world through the game's own renderer. It is designed around a runtime-agnostic architecture so that different compatible community runtimes can be supported through adapters rather than hard-coded assumptions.

> **Development status:** Early architecture stage. No runtime or game-plugin compatibility is claimed yet. The first milestone is validating a supported in-game extension interface and establishing a safe camera-control proof of concept.

## Project goals

- Detached freecam with movement, orbit, pan, tilt, zoom and speed controls.
- Live-game rendering; no offline world reconstruction.
- Runtime adapters with explicit capability detection and compatibility status.
- Time and weather controls where the target runtime exposes safe, verified interfaces.
- Camera presets, location bookmarks and cinematic camera paths.
- A desktop photography workflow with clean capture controls.

## Architecture principles

1. **Runtime-agnostic core:** keep camera state, commands and capability models independent of any one compatibility layer.
2. **Explicit adapters:** integrate each runtime behind a documented interface; never assume APIs or binary compatibility are interchangeable.
3. **Verified capabilities:** report features as supported, unsupported or unverified based on actual evidence and testing.
4. **Safe scope:** focus on offline/single-player use and supported extension interfaces. Do not bypass access controls or anti-cheat systems.
5. **Rust-first:** use Rust for the shared core, desktop application, bridge and plugin components wherever the host ABI permits. Use a minimal C-compatible boundary only where required by a documented host interface.

## Initial workspace plan

```text
crates/
  scarlett-core/       Shared types, camera state and capability model
  scarlett-runtime/    Runtime adapter interfaces and detection
  scarlett-bridge/     Local desktop-to-plugin protocol
  scarlett-camera/     Camera math and movement controller
  scarlett-plugin/     Host-facing plugin entry point (ABI TBD)
  scarlett-desktop/    Desktop photography studio
```

The exact plugin crate type, desktop UI framework and transport will be selected after validating the target runtime interfaces, rather than guessed in advance.

## First milestone: camera proof of concept

1. Document the actual extension/loading interface for the initial test runtime.
2. Confirm the supported ABI, lifecycle and native-call boundary.
3. Implement a minimal Rust plugin skeleton and runtime adapter.
4. Establish a read-only camera-state path, then add controlled camera updates.
5. Verify that the camera is detached while the game continues rendering and streaming the live world.

## Build

The workspace is under active development. Build instructions will be added with the first compilable workspace commit.

## Compatibility

See [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md) for the current evidence and verification status.

## License

License selection is pending.
