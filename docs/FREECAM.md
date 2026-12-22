# First freecam proof of concept

## Status

The ViceHook Rust plugin compiles in Windows CI, and the shared movement/protocol tests pass. It has **not yet been proven stable in every GTA VI runtime/session**. Treat this as an experimental proof of concept, not a supported release.

The first test is deliberately on-foot only. Exit any vehicle before toggling freecam.

## Controls

| Input | Action |
|---|---|
| F7 | Enable or disable freecam |
| Mouse movement | Look / rotate the detached camera (captured and recentered while freecam is active) |
| W / S | Forward / backward |
| A / D | Strafe left / right |
| Space / Ctrl | Move up / down |
| Arrow keys | Keyboard look fallback |
| Q / E | Roll |
| Z / C | Decrease / increase FOV |
| Left Shift | 3x movement speed |

Mouse-look captures the game-window cursor, hides it, and recentres it each frame to produce relative movement without hitting the window edge. ViceHook mouse clicks and wheel input are blocked while freecam is active, and the game's look, attack, aim, weapon-wheel, weapon-cycle and weapon-slot actions are disabled. If the host layer already owns a pinned cursor, SCARLETT falls back to the game's look axes. Cursor clipping and visibility are restored when freecam ends or the game loses focus. Arrow keys remain available as a look fallback.

Base movement speed is 14 game-world units per second. The current movement controller normalizes diagonal input so diagonal flight is not faster than straight-line flight.

## Build

From the repository root on Windows with stable Rust and the MSVC target:

    cargo test --workspace
    cargo build --release -p scarlett-plugin-vicehook

Or run the PowerShell packaging script:

    .\crates\scarlett-plugin-vicehook\build.ps1

It copies the built plugin to dist/Scarlett.asi. Install it using the plugin location and loading instructions for the exact ViceHook release in use; do not assume a VISE plugin directory or another runtime's loader path is interchangeable.

## First in-game test

1. Use a backed-up, offline/single-player game session.
2. Confirm the installed ViceHook release supports the plugin SDK version used by this build.
3. Start in free roam on foot, away from cutscenes and scripted camera sequences.
4. Load Scarlett.asi through ViceHook and confirm the SCARLETT ready notification.
5. Press F7. Wait briefly for the scripted camera and world streaming to settle.
6. Test mouse look, keyboard movement, vertical movement, roll and FOV. Confirm mouse clicks no longer fire weapons and the weapon wheel no longer responds.
7. Press F7 again and confirm the gameplay camera returns and the player is unfrozen.
8. Test plugin reload and confirm the unload handler restores the camera state.

If the screen remains black, the camera is not restored, or the player stays frozen, stop testing and capture the ViceHook log before trying again.

## Known limitations

- ViceHook is the only implemented host adapter.
- VISE, modsdk and other runtime adapters are not implemented.
- Vehicle freecam is deliberately not enabled in this first test.
- The current implementation takes ownership of streaming focus while active and clears it on exit; it does not yet snapshot another plugin's previous focus target.
- Mouse capture and weapon/gameplay-input suppression require in-game verification across runtime versions. A host layer that already pins the cursor uses the native look-axis fallback.
- The desktop studio, screenshot management, bookmarks, camera paths, time and weather controls are not implemented.
- In-game behavior, native semantics and cleanup still require real-session validation.
