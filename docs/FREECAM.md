# First freecam proof of concept

## Status

The ViceHook Rust plugin compiles in Windows CI, but live-game stability still requires in-game validation. Treat this as an experimental proof of concept, not a supported release.

The first test is deliberately on-foot only. Exit any vehicle before toggling freecam.

## Controls

| Input | Action |
|---|---|
| F7 | Enable or disable freecam |
| W / S | Forward / backward |
| A / D | Strafe left / right |
| Space / Ctrl | Move up / down |
| Arrow keys | Look around |
| Q / E | Roll |
| Z / C | Decrease / increase FOV |
| Left Shift | 3x movement speed |

**Mouse-look is temporarily disabled.** The previous cursor-warp/recentre implementation produced unstable deltas in some hosts and could rotate the camera without intentional input. SCARLETT no longer reads mouse coordinates, warps or clips the system cursor, or falls back to the game's look axes. Mouse clicks and wheel input remain blocked while freecam is active, and gameplay look, attack, aim, weapon-wheel, weapon-cycle and weapon-slot actions are disabled. Mouse-look will return only after a proper relative-input path is implemented and validated.

Base movement speed is 14 game-world units per second. The current movement controller normalizes diagonal input so diagonal flight is not faster than straight-line flight.

## Build

From the repository root on Windows with stable Rust and the MSVC target:

    cargo test --workspace
    cargo build --release -p scarlett-plugin-vicehook

Or run the PowerShell packaging script:

    .\\crates\\scarlett-plugin-vicehook\\build.ps1

It copies the built plugin to dist/Scarlett.asi. Install it using the plugin location and loading instructions for the exact ViceHook release in use; do not assume a VISE plugin directory or another runtime's loader path is interchangeable.

## First in-game test

1. Use a backed-up, offline/single-player game session.
2. Confirm the installed ViceHook release supports the plugin SDK version used by this build.
3. Start in free roam on foot, away from cutscenes and scripted camera sequences.
4. Load Scarlett.asi through ViceHook and confirm the SCARLETT ready notification.
5. Press F7. Confirm the camera remains stationary without movement/look input.
6. Test keyboard movement, vertical movement, arrow-key look, roll and FOV. Do not expect mouse-look in this build.
7. Confirm mouse clicks do not fire weapons and the weapon wheel does not respond.
8. Press F7 again and confirm the gameplay camera returns and the player is unfrozen.
9. Test plugin reload and confirm the unload handler restores the camera state.

If the screen remains black, the camera is not restored, or the player stays frozen, stop testing and capture the ViceHook log before trying again.

## Known limitations

- ViceHook is the only implemented host adapter.
- VISE, modsdk and other runtime adapters are not implemented.
- Vehicle freecam is deliberately not enabled in this first test.
- The current implementation takes ownership of streaming focus while active and clears it on exit; it does not yet snapshot another plugin's previous focus target.
- Mouse-look is disabled pending a reliable relative-input implementation. The previous cursor capture was removed rather than left active in an unstable state.
- The desktop studio, screenshot management, bookmarks, camera paths, time and weather controls are not implemented.
- In-game behavior, native semantics and cleanup still require real-session validation.
