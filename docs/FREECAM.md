# First freecam proof of concept

## Status

The ViceHook Rust plugin compiles in Windows CI, but live-game stability still requires in-game validation. Treat this as an experimental proof of concept, not a supported release.

The first test is deliberately on-foot only. Exit any vehicle before toggling freecam.

## Controls

| Input | Action |
|---|---|
| Num Delete | Enable or disable freecam |
| P | Play or stop the camera path |
| Num Enter | Stop the camera path; otherwise open or close the SCARLETT camera settings menu (while freecam is active) |
| Menu: Tab | Switch between the Camera, Tools, Path, Visuals and World pages |
| Menu: Up / Down | Move to the setting above or below |
| Menu: Left / Right | Adjust the selected slider; hold to keep going |
| Menu: T, number keys, Enter, Escape | Type an exact value, apply it or cancel (roll also accepts a minus sign) |
| Menu: Backspace | Reset the selected Camera or Visuals setting |
| Mouse movement / right stick | Look / rotate the detached camera |
| R | Remove roll (tilt); keeps the view direction |
| W / S | Forward / backward along the camera's viewing direction, including pitch |
| A / D | Strafe left / right |
| Space / Ctrl | Move up / down |
| Arrow keys | Slow keyboard look |
| Q / E | Roll |
| Z / C | Decrease / increase FOV |
| Left Shift | Apply the adjustable Shift boost multiplier |

On ViceHook 0.29.2 the navigation-cluster Delete key also toggles freecam, because the host reports it the same way as keypad Delete.

**Num Delete** means the decimal/delete key on the numeric keypad. It is recognized both with Num Lock on (VK_DECIMAL) and Num Lock off (the non-extended keypad Delete scan code).

Mouse-look reads the game's own Windows Raw Input messages by subclassing the existing `sgaWindowClass` window procedure. It does not replace the process-wide Raw Input registration or swallow the game's input messages: SCARLETT reads the relative mouse deltas and then forwards each message to the original game window procedure. This avoids relying on a low-level mouse hook, which produced no callbacks in the tested VODKA session. Default mouse sensitivity is 0.0024 radians per count and can be adjusted live in the SCARLETT menu. The sensitivity slider spans 0.2x–5.0x; press T on the selected setting to type a custom value outside the slider range. The game's INPUT_LOOK_LR and INPUT_LOOK_UD controls remain available as a right-stick fallback. If another plugin hooks the same window after SCARLETT, SCARLETT stays in the chain and keeps its DLL loaded; restart the game to reload it. Mouse-look eases toward its target using a 0.14-second smoothing constant. Live-game behavior still needs confirmation with this new capture path.

While freecam is active, SCARLETT selectively blocks its camera-control keys with ViceHook's per-key block, alongside mouse clicks and pad navigation. Unrelated keyboard hotkeys such as F9 remain available to the game. It disables the hashed GTA VI movement, attack, aim, reload, enter/exit and vehicle-control actions, calls the verified PLAYER::SET_PLAYER_CONTROL(false) native every frame, and retains PLAYER::DISABLE_PLAYER_FIRING as a second firing guard. The control-action list uses GTA VI control-name hashes rather than numeric indices. SCARLETT's own keyboard-handler state remains available for freecam movement and camera controls. Num Enter is detected from the game's actual WM_KEYDOWN/WM_SYSKEYDOWN message and its keypad extended-key bit; ViceHook's generic key callback does not preserve that bit.

The game's global HUD-enable flag and minimap visibility override are disabled when freecam starts and restored when it exits. These are the verified GTA VI 1.0.2.1 natives HUD::_SET_HUD_ENABLED (0xE51744387071BD00) and MAP::_SET_SHOW_MINIMAP_OVERRIDE (0xA1EA197B49682366).

Arrow-key look is 12 degrees per second, Q/E roll is 24 degrees per second. Look, movement and FOV changes are smoothed, so the camera eases in and out. Mouse-look uses the same eased orientation path for steadier motion. Hold an arrow key for a gradual adjustment; use the mouse for normal camera aiming.

Default movement speed is 14 game-world units per second and can be adjusted live in the SCARLETT menu. The movement-speed slider spans 2–100 units per second, and the Shift-boost slider spans 1x–10x (default 3x). Hold Left Shift to apply the configured boost. To exceed any slider range, select that setting, press T, type a number using the number row or numpad (use the period or keypad decimal key for decimals), then press Enter to apply; Escape cancels. Typed values must be above 0 and are limited to 0.05x–20x sensitivity, 0.1–1000 units per second and 0.1x–50x boost. The camera can still be flown with the menu open; only the arrow keys are taken over by the menu. W/S follow camera pitch: looking down and pressing W moves the camera down, while looking up and pressing W moves it up. A/D strafing stays horizontal; Space/Ctrl remain world-vertical controls. The movement controller normalizes diagonal input so diagonal flight is not faster than straight-line flight.

When freecam exits, the player stays frozen for at least half a second while ground collision is requested, and is released once it reports loaded or after five seconds. The player is released at once if the plugin unloads.

ViceHook does not send key releases to plugins while its console is open. A key released there can keep moving the camera until it is pressed again.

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
3. Load Scarlett.asi through ViceHook and confirm the SCARLETT ready notification.
4. Press Num Delete. Confirm the game HUD and minimap disappear, and the player cannot move, aim, fire, switch weapons or open gameplay menus.
5. Leave the mouse still briefly and confirm the camera does not rotate by itself.
6. Move the mouse gently in each direction and confirm only the detached camera moves. Test arrow keys separately; they should rotate slowly.
7. Test WASD, vertical movement, roll and FOV; these should affect only the detached camera.
8. Press Num Delete again and confirm the HUD/minimap and normal player control are restored, the gameplay camera returns, and the player is unfrozen.
9. Test plugin reload and confirm the camera is cleaned up.

If the screen remains black, the camera is not restored, gameplay input leaks through, the camera moves while the mouse is still, or the player stays frozen, stop testing and capture the ViceHook log before trying again.

## Known limitations

- ViceHook is the only implemented host adapter.
- VISE, modsdk and other runtime adapters are not implemented.
- Vehicle freecam is deliberately not enabled in this first test.
- The current implementation takes ownership of streaming focus while active and clears it on exit; it does not yet snapshot another plugin's previous focus target.
- Right-stick look depends on the game's look controls staying readable while player control is disabled.
- The camera moves once per script tick, which can be slower than the frame rate and show as judder.
- HUD and minimap visibility use the verified global HUD-enable and minimap-override natives and are restored on exit.
- Player control is disabled every frame, backed by hashed control-action suppression and a separate firing guard. The final guarantee still requires live in-game validation on the exact VODKA/ViceHook combination.
- The in-game settings menu exposes live sensitivity, movement-speed and Shift-boost sliders, plus numeric entry for custom values. Sensitivity, speed, boost and the five camera spots are saved to `%APPDATA%\Scarlett\settings.txt`, so they survive a game restart. Field of view and roll start from the gameplay camera each time.

The Tools page saves and returns to five camera spots, hides the character until freecam is turned off, and teleports the character to the ground below the camera (refused if no ground is found or there is water there). On that page, actions run with Right. Spot, teleport and hide behaviour still need confirmation in game. The Weather page sets and can freeze the conditions; the Time page sets the time of day and can freeze the clock. These stay as chosen after freecam is turned off, and "Game default" hands each back to the game. Frozen weather and time are released when the plugin reloads. Map marker icons are hidden while freecam is on. The desktop studio, screenshot management are not implemented.
- In-game behavior, native semantics and cleanup still require real-session validation.

## Camera paths

On the **Editor** page, fly to a view and run **Add Marker** (Right), up to 20 times. **Play Path** or **P** closes the menu, waits on the first marker for the start delay, then moves through them. P or Num Enter stops it. Markers are saved with the other settings.

**Export to CSV** writes `%APPDATA%\Scarlett\camera_path.csv` at 30 rows per second: position in game coordinates (Z up), pitch, roll and yaw in degrees, and field of view. With **Video** set to a size and frame rate, playing the path also saves `%USERPROFILE%\Videos\Scarlett\scarlett_<date>_<time>.mp4` (H.264, no sound), from the end of the start delay until the path finishes or is stopped. While recording, the game and camera run at quarter speed and the video is timed to play at normal speed, so a 10-second path takes 40 seconds. A size above the monitor's resolution is recorded at the monitor's. The first captured frame is also saved as a `.bmp` beside the video. It copies the whole monitor the game is on, so use borderless mode and keep the game in front; anything drawn over it, such as other overlays, is recorded too. Closing the game mid-recording leaves an unplayable file. Playback has not yet been confirmed in game.

## Quick keys

**H** shows the list of controls on screen. **F** freezes or unfreezes the world (the **Tools** page also offers slow speeds), **K** takes a photo, **-** and **=** change camera speed, and holding **Alt** moves and looks at a quarter of the speed. **Return to Character** on the Tools page brings the camera back.

## Replay (experimental)

Press **Num \*** to record, play, and press it again to stop (60 s at most). It works with freecam off. Then turn freecam on and open **Editor**, section **Replay**: **Moment** winds back and forth and **Play Recording** runs it while you fly. With **Play With Shot** on, **P** plays your camera markers and the recording together from the moment shown, and the marker speeds slow both.

The game has no replay for mods, so Scarlett records positions and moves things back through them. It covers up to 20 characters and 24 vehicles within 100 m. Poses, jumping, fighting, gunfire, damage and effects are not reproduced, and something that has despawned or changed since stays as it is now. **Test branch:** the full body poses of your character and the 7 nearest others are recorded and replayed too, by hooking the game's pose code (build 1.0.2.1 only, nothing is touched until the first recording). This can crash the game, so save first. Lines starting `SCARLETT POSE` in ViceHook.log say what happened.

**Exit Replay** puts everything where the recording ended. The recording is lost when the game closes.

## Scene

The **Scene** page covers part of GTA V's Director Mode. **Place Actor** and **Place Vehicle** put one on the ground about 6 m ahead of the camera; **Actor Action** poses the last actor, and **My Character** poses your own. **Invincible**, **No Police** and **Gravity** are rules that stay until switched off. **Remove All** deletes what was placed; it only knows what was placed since the mod loaded. Playing as another character is not included.

## Editor

The **Editor** page works like the camera side of GTA V's Rockstar Editor. It films the live game: it cannot record gameplay and replay it, add music, or join recorded clips.

Keys while flying: **M** adds a marker, **[** and **]** step between markers, **P** plays or stops. With the page open, markers and the route are drawn in the world and a timeline runs along the bottom. The first row switches section, and a line under the list explains the selected row.

- **Timeline:** add markers, step between them, scrub, play, undo.
- **Marker:** update or delete the chosen marker, and set Time to Next, Transition (Smooth, Linear, Cut, Fade to Black), Game Speed, Look at Character, Camera Shake, Filter and Edge Blur.
- **Shot & Style:** quick shots (Orbit Character, Push In, Rise Up, Pan Across; they need an empty timeline), Auto Duration, Start Delay, smoothing, fades, Title Text and Video.
- **Project:** five project slots (`%APPDATA%\Scarlett\project1.txt` and so on), clear all, and CSV export.

## Photo

- **Take Photo** closes the menu and saves a PNG to `Pictures\Scarlett`. With no looks on, it saves the game's picture alone. With looks on, other mods' overlays can appear too. Open the menu again with Num Enter.
- **Frame** (crop bars), **Grid**, **Colour Wash**, **Exposure**, **Temperature**, **Tint**, **Vignette** and **Edge Blur** are layers drawn over the picture. They are not true colour grading or depth of field. The grid is left out of photos and videos. Bars are drawn into the image, so a photo keeps the screen's size.
- **Vehicle**, **Headlights** and **Indicators** act on the vehicle you last used, and are restored when you exit.

Weather and time are now both on the **World** page. **Traffic** and **Pedestrians** there run from Empty to 5×, or Game Default; turning one above 1× also asks the game to fill the streets at once. Like weather, they stay after freecam is turned off.

