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

Mouse-look uses one dedicated Windows low-level mouse hook. Its callback only reads cached state and updates atomic deltas; foreground-process and cursor-pin checks run once per game tick rather than inside every mouse event. In cursor-pinned mode, SCARLETT measures the event point from the cached lock point and accepts host-injected movement events, which compatibility layers may use for real mouse motion. With an unpinned cursor, it compares successive physical event positions and ignores synthetic cursor warps. SCARLETT does not move or recenter the cursor. Mouse sensitivity is 0.001 radians per pixel, with per-update movement capped to reject input spikes. Mouse move, click and wheel messages are withheld from the game while freecam owns input.

While freecam is active, SCARLETT blocks ViceHook's keyboard, mouse-pointer and pad-navigation paths every frame (VH_BLOCK_KEYBOARD | VH_BLOCK_MOUSE_POINTER | VH_BLOCK_PAD_NAV). It disables mapped GTA control actions every frame and separately calls PLAYER::DISABLE_PLAYER_FIRING to prevent a leaked attack input from firing the equipped weapon. SCARLETT still reads its own keyboard-handler state for freecam movement and camera controls.

**HUD limitation:** the pinned ViceHook GTA VI native catalogue does not expose a verified general hide-all-HUD native. SCARLETT does not yet disable every HUD component. This build therefore does not meet the HUD-free requirement; a build-specific GTA VI HUD-manager integration must be verified before that can be claimed.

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
4. Press Num Delete. Confirm the player cannot walk, turn, aim, fire, switch weapons or respond to the weapon wheel while freecam is active.
5. Leave the mouse still briefly and confirm the camera does not rotate by itself.
6. Move the mouse gently in each direction and confirm only the detached camera moves. Test arrow keys separately; they should rotate slowly.
7. Expect the game's HUD to remain visible in this build; full HUD suppression is not implemented yet.
7. Test WASD, vertical movement, roll and FOV.
8. Press Num Delete again and confirm the gameplay camera returns and the player is unfrozen.
9. Test plugin reload and confirm the camera and mouse hook are cleaned up.

If the screen remains black, the camera is not restored, gameplay input leaks through, the camera moves while the mouse is still, or the player stays frozen, stop testing and capture the ViceHook log before trying again.

## Known limitations

- ViceHook is the only implemented host adapter.
- VISE, modsdk and other runtime adapters are not implemented.
- Vehicle freecam is deliberately not enabled in this first test.
- The current implementation takes ownership of streaming focus while active and clears it on exit; it does not yet snapshot another plugin's previous focus target.
- The mouse hook blocks low-level mouse movement, button and wheel messages for the foreground game process; a host path that bypasses WH_MOUSE_LL through raw-input delivery still requires in-game verification.
- The native catalogue currently has no verified general HUD-hide native. Full HUD suppression is not implemented; do not claim all HUD components are hidden.
- Player firing is additionally disabled at the player level each frame; actual-game testing is still required to verify all movement, combat and controller paths are isolated.
- The desktop studio, screenshot management, bookmarks, camera paths, time and weather controls are not implemented.
- In-game behavior, native semantics and cleanup still require real-session validation.
