# First freecam proof of concept

## Status

The ViceHook Rust plugin compiles in Windows CI, but live-game stability still requires in-game validation. Treat this as an experimental proof of concept, not a supported release.

The first test is deliberately on-foot only. Exit any vehicle before toggling freecam.

## Controls

| Input | Action |
|---|---|
| Num Delete | Enable or disable freecam |
| Mouse movement | Look / rotate the detached camera |
| W / S | Forward / backward |
| A / D | Strafe left / right |
| Space / Ctrl | Move up / down |
| Arrow keys | Slow keyboard look |
| Q / E | Roll |
| Z / C | Decrease / increase FOV |
| Left Shift | 3x movement speed |

**Num Delete** means the decimal/delete key on the numeric keypad. It is recognized both with Num Lock on (VK_DECIMAL) and Num Lock off (the non-extended keypad Delete scan code).

Mouse-look uses a dedicated Windows low-level mouse hook. While freecam is active, physical mouse-move events over the game window are converted to relative deltas and withheld from the game. In cursor-pinned mode, deltas are measured from the host's fixed cursor position; otherwise consecutive event positions are compared. Synthetic cursor warps are ignored. SCARLETT does not move or recenter the Windows cursor. Mouse sensitivity is 0.001 radians per pixel, with per-update movement capped to reject input spikes.

While freecam is active, SCARLETT blocks the game's keyboard and mouse-button/wheel input through ViceHook and disables the GTA control-action range each frame. SCARLETT still reads its own keyboard-handler state for freecam movement and camera controls. This is intended to prevent player movement, weapon use, aiming, menus and controller actions from leaking through while the detached camera is active.

Arrow-key look is intentionally slower at 20 degrees per second. Hold an arrow key for a gradual adjustment; use the mouse for normal camera aiming.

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
2. Start in free roam on foot, away from cutscenes and scripted camera sequences.
3. Load Scarlett.asi through ViceHook and confirm the SCARLETT ready notification and the mouse-hook-ready entry in ViceHook.log.
4. Press Num Delete. Check that the player does not walk, turn, aim, fire, switch weapons or respond to the weapon wheel while freecam is active.
5. Leave the mouse still briefly and confirm the camera does not rotate by itself.
6. Move the mouse gently in each direction and confirm only the detached camera moves. Test arrow keys separately; they should rotate slowly.
7. Test WASD, vertical movement, roll and FOV.
8. Press Num Delete again and confirm the gameplay camera returns and the player is unfrozen.
9. Test plugin reload and confirm the camera and mouse hook are cleaned up.

If the screen remains black, the camera is not restored, gameplay input leaks through, the camera moves while the mouse is still, or the player stays frozen, stop testing and capture the ViceHook log before trying again.

## Known limitations

- ViceHook is the only implemented host adapter.
- VISE, modsdk and other runtime adapters are not implemented.
- Vehicle freecam is deliberately not enabled in this first test.
- The current implementation takes ownership of streaming focus while active and clears it on exit; it does not yet snapshot another plugin's previous focus target.
- The mouse hook blocks normal Windows mouse-move messages for the foreground game process; unusual raw-input paths or host-specific input handling still require in-game verification.
- The current all-control-action suppression uses one native call per control id each tick and may need optimization after functionality is confirmed.
- The desktop studio, screenshot management, bookmarks, camera paths, time and weather controls are not implemented.
- In-game behavior, native semantics and cleanup still require real-session validation.
