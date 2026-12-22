# Runtime integration research

Research snapshot: 2026-12-22. These are upstream claims and documentation, not SCARLETT test results. Re-check revisions before each integration release.

## ViceHook — first Rust adapter candidate

Repository: https://github.com/0x000NULL/vicehook

- ViceHook documents compatibility with VODKA, LarpCity/Larp forks and VIctory-family runners for the Xbox Series 1.0.2.1 build.
- It ships a Rust crate at sdk/rust/vicehook. The plugin! macro provides the script entry point; typed native wrappers and wait, log, notify, key_down and key_pressed are exposed.
- A Rust plugin is built as a Windows x64 DLL and renamed to .asi. ViceHook is linked by name, so no import library is needed.
- The plugin callback runs on the game's script fiber. Native calls must remain on that fiber and the loop must yield with wait.
- ViceHook documents per-plugin fault isolation and unload handling. SCARLETT must still restore camera state when disabled or unloaded.

Useful upstream docs:
- https://github.com/0x000NULL/vicehook/blob/main/docs/rust.md
- https://github.com/0x000NULL/vicehook/blob/main/docs/PLUGINS.md
- https://github.com/0x000NULL/vicehook/blob/main/docs/COMPAT.md
- https://github.com/0x000NULL/vicehook/tree/main/template-rust

## VISE — future independent adapter

Repository: https://github.com/letilav0/VISE

VISE documents an independent plugin ABI and broad Windows runner support. ViceHook also documents loading VISE ABI plugins through a compatibility table, but that does not make ViceHook's own Rust SDK interchangeable with VISE's host API. Implement a distinct Rust FFI adapter only after reviewing the exact VISE header, lifecycle and callback rules.

VISE also ships a built-in freecam/photo mode. SCARLETT's value should therefore be its dedicated desktop photography workflow, saved camera rigs, composition tools, capture management and consistent adapter model—not simply another in-game trainer freecam.

Useful upstream docs:
- https://github.com/letilav0/VISE/blob/main/docs/getting-started.md
- https://github.com/letilav0/VISE

## modsdk — additional candidate

Repository: https://git.gtahub.st/jack/mod-sdk

modsdk provides a stable plain-C ABI, C++ helpers and host identifiers for VODKA, LarpCity and Darner. Its README currently says VODKA support has not yet been played in-game. It may be useful as another adapter, but should not be treated as the primary initial target until its current VODKA support is validated.

Useful upstream docs:
- https://git.gtahub.st/jack/mod-sdk
- https://git.gtahub.st/jack/mod-sdk/wiki

## Camera research leads

The ViceHook native catalogue includes CREATE_CAMERA_WITH_PARAMS, SET_CAM_COORD, SET_CAM_ROT, SET_CAM_FOV, SET_CAM_ACTIVE, RENDER_SCRIPT_CAMS and SET_FOCUS_POS_AND_VEL. Their presence and catalogue confidence are not sufficient proof of a safe freecam sequence. Before implementation, establish:

1. How to snapshot and restore the gameplay camera.
2. Whether the game expects camera creation, activation and rendering in a particular order.
3. Whether player controls must be disabled or intercepted.
4. Whether streaming focus can follow the detached camera without moving the player.
5. How to restore focus and camera state if the plugin is disabled, faults or unloads.

Native catalogue: https://projects.ethanaldrich.net/vicehook/natives.html

## Decision

Start with a minimal Rust plugin using the ViceHook Rust SDK because it has a first-party Rust crate and documented compatibility across multiple Windows runner families. Keep the adapter boundary narrow so VISE, modsdk and other compatible hosts can be integrated separately.
