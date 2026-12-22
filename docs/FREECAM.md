# First freecam proof of concept

## Status

The ViceHook Rust plugin compiles in Windows CI, but live-game stability still requires in-game validation. Treat this as an experimental proof of concept, not a supported release.

The first test is deliberately on-foot only. Exit any vehicle before toggling freecam.

## Controls

| Input | Action |
|---|---|
| F7 | Enable or disable freecam |
| Mouse movement | Look / rotate the detached camera |
| W / S | Forward / backward |
| A / D | Strafe left / right |
| Space / Ctrl | Move up / down |
| Arrow keys | Slow keyboard look |
| Q / E | Roll |
| Z / C | Decrease / increase FOV |
| Left Shift | 3x movement speed |

Mouse-look uses ViceHook's mouse-pointer blocking mode. When the host pins or hides the cursor for its own camera, ViceHook supplies a virtual pointer driven by physical mouse movement and keeps those moves from the game's camera. SCARLETT compares each sample with the previous sample to obtain a delta; it does not repeatedly apply the pointer's distance from the screen centre. It does not warp, clip or recenter the Windows cursor. Mouse sensitivity is 0.001 radians per pixel, with per-update movement capped to reject input spikes.

Arrow-key look is intentionally slower at 20 degrees per second. Hold an arrow key for a gradual adjustment; use the mouse for normal camera aiming.

Mouse clicks and the wheel are blocked while freecam is active, and gameplay look, attack, aim, weapon-wheel, weapon-cycle and weapon-slot actions are disabled.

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
2. Confirm the installed ViceHook release supports the plugin SDK version used by this build, including \`VH_BLOCK_MOUSE_POINTER\`.
3. Start in free roam on foot, away from cutscenes and scripted camera sequences.
4. Load Scarlett.asi through ViceHook and confirm the SCARLETT ready notification.
5. Press F7. Leave the mouse still briefly and confirm the camera does not rotate by itself.
6. Move the mouse a little in each direction and confirm the camera follows smoothly. Test arrow keys separately; they should rotate slowly.
7. Test keyboard movement, vertical movement, roll and FOV. Confirm mouse clicks do not fire weapons and the weapon wheel does not respond.
8. Press F7 again and confirm the gameplay camera returns and the player is unfrozen.
9. Test plugin reload and confirm the unload handler restores the camera state.

If the screen remains black, the camera is not restored, the camera moves while the mouse is still, or the player stays frozen, stop testing and capture the ViceHook log before trying again.

## Known limitations

- ViceHook is the only implemented host adapter.
- VISE, modsdk and other runtime adapters are not implemented.
- Vehicle freecam is deliberately not enabled in this first test.
- The current implementation takes ownership of streaming focus while active and clears it on exit; it does not yet snapshot another plugin's previous focus target.
- Mouse movement on a non-cursor-pinning host uses ordinary window coordinates and is limited by the visible window bounds; VODKA/larp cursor-pinned mode uses ViceHook's virtual pointer path.
- The desktop studio, screenshot management, bookmarks, camera paths, time and weather controls are not implemented.
- In-game behavior, native semantics and cleanup still require real-session validation.
