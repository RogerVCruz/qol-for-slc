# Seamless Co-op QoL

An in-game overlay for Elden Ring **Seamless Co-op** that adds co-op quality-of-life helpers: friend markers with distance, a party HUD and teleport to a friend. Every feature lives in one menu with a built-in, searchable guide.

> **Status: early (v0.4.1).** The menu, settings, guide, friend markers and party HUD work, tested solo and with a friend. Since v0.4.0, friends are highlighted on the world map (tested with a friend next to you, zoomed in, zoomed out and scrolled away), and teleport reaches a friend in any area (dungeons, caves, catacombs, the underground). The grace warp to a friend in another area was tested in game (from the Roundtable Hold to the open world). In v0.4.0 the last step, the move from the grace to the friend, never ran; v0.4.1 fixes that, and the fix has not been tested in game yet.

<!-- GUIDE:BEGIN -->
## About and safety

> **Seamless Co-op only.** This mod is made for Elden Ring started through Seamless Co-op (ersc_launcher.exe), which runs the game without Easy Anti-Cheat and away from the official servers. Never use it with official online play: running modified files there can get your account flagged or banned.

- The mod adds cooperative quality-of-life helpers only. It does not give anyone an advantage over other players.
- Each player who wants the overlay installs it on their own PC.
- It locates game data by scanning for byte patterns, so a game update can break it until the mod is updated.

## Getting started

### Welcome
This overlay adds co-op helpers to Seamless Co-op. This short guide shows where everything is. You can skip it now and replay it at any time from the Guide tab.

### Open the menu
Press **F8** to open or close the menu. While the menu is open, a mouse cursor is shown so you can click the options, and your mouse and keyboard stop controlling the game until you close the menu. The cursor moves freely right away; you do not need to open the game's own menu first. A gamepad still controls the game.

### The tabs
- **Party**: a small HUD with your party members' HP and FP.
- **Teleport**: jump next to a friend, near or far.
- **Indicators**: markers that show where your friends are and how far away they are, in the world and on the world map.
- **Settings**: menu hotkey, corner hint, text size, save and reset.
- **Guide**: this guide, with search, hotkeys and troubleshooting.

### Your settings are saved
Changes are saved to **er_seamless_qol.toml** next to the mod's DLL when you close the menu, or right away when you press **Save** in the Settings tab. Hover over any **(?)** to see what an option does.

### Replay this guide
Open the **Guide** tab and press **Replay walkthrough** to see these steps again. Use the search box there to find a topic quickly.

## Hotkeys

- **F8**: open or close the menu. You can pick another key in Settings, under Menu hotkey.
- Inside the menu, the mouse works as usual. Text fields such as the guide search take keyboard input while they are selected.

## Menu tabs

### Party
A small panel in a screen corner (top right by default) lists your party members with an HP bar, an FP bar and their distance. A member at 0 HP is marked **DOWN** in red. The panel is click-through, so it never blocks the game.
- **Show party HUD**: turns the panel on or off.
- **Include myself**: also lists your own character.
- **Show FP bars**: the blue bar under each HP bar.
- **Show distance**: how far away each member is, in the units set in the Indicators tab.
- **HUD corner**: which corner it uses. If the "loaded" hint is in the same corner, the HUD moves out of its way.
- Only players the game has loaded near you are listed. Status effects and who is in a boss fight are not shown yet.

### Teleport
Moves you next to a friend, wherever they are. Press **Teleport** beside their name; with **Ask before teleporting** on, confirm with **Yes**.
- Up to 350 m away in the same area: you are moved straight next to your friend, on the side you came from.
- Farther away, or in another area: you warp to the Site of Grace nearest your friend (a loading screen, like fast travel), and once you arrive you are moved next to them. The line under their name shows which map that grace is in and how far it is from them.
- Every Site of Grace counts: the open world, the Realm of Shadow, legacy dungeons such as Stormveil, the underground, catacombs, caves and tunnels. It works from wherever you are, dungeons included.
- To tell whether your friend is in your area, the mod compares their position with where the game's world map shows them. A friend in another area is never moved to directly, only through a grace.
- If no grace lies right next to your friend, you arrive at the nearest one and may have to walk the rest.
- The button is greyed out, with the reason next to it, when: you are down, an invader or other hostile player is in the session, your friend's position cannot be worked out, the game data cannot be read, or you teleported less than 5 seconds ago.
- Get off Torrent first, and do not teleport into a boss arena or past a fog wall.

### Indicators
Markers over party members with their name and distance, plus arrows at the screen edge when a friend is off-screen or behind you.
- Markers appear only for players the game has loaded near you. A friend in another area, a legacy dungeon or a different map is not shown.
- **Show friend markers**: turns the markers on or off.
- **Marker color**: color of the markers and arrows.
- **Max range**: friends further away than this get no marker.
- **Distance units**: meters or feet.
- **Off-screen arrows**: arrows at the screen edge pointing to friends you cannot see.
- **Show names**: the player's name above the marker.
- Seamless Co-op has its own overhead name display (overhead_player_display in ersc_settings.ini). These markers are separate from it.
- **Highlight friends on the world map**: while the world map is open, each party member gets a pulsing ring with their name and distance from you. A friend outside the part of the map you are looking at gets an arrow at the edge of the map pointing to them. This works wherever they are, dungeons included, because it uses the position the game itself keeps for them on the map. A party member whose name the mod cannot tell is shown as "Party member".
- **Highlight color**, **Names and distance**, **Arrows at the map edge**, **Pulse** and **Highlight size** change how the highlights look.
- While the world map is open, the in-world markers are hidden so they do not cover the map.
- **Diagnostics** (bottom of the tab) shows what the mod reads from the game: your character, the other players it sees, the camera and the world map. **Mark my own character** puts a marker over you, to check that markers line up; it should float just above your head. **Mark me on the world map** does the same on the map: the ring should sit on the game's own arrow for you. **Map research mode** is a development aid: while it is on, it records how the game's map stores its position and zoom in er_seamless_qol.log. It only reads game memory and is off every time the game starts.

### Settings
- **Menu hotkey**: the key that opens and closes the menu.
- **Show corner hint**: the small "loaded" note in a screen corner while the menu is closed.
- **Corner**: which screen corner the hint uses.
- **Text size**: size of all overlay text.
- **Save**, **Reload from file** and **Reset to defaults**.
- **Check for updates when the game starts**: see Updates below. The installed version and the last check's result are shown under it.

### Guide
This guide. The search box shows only the sections that contain all the words you type.

## Settings file

- The file is **er_seamless_qol.toml**, in the same folder as **er_seamless_qol.dll**.
- It is created with default values the first time the mod runs.
- You can edit it with a text editor while the game is closed. Any entry you leave out takes its default value.
- If the file has a mistake, the mod uses the defaults, shows the error in the Settings tab and leaves your file alone until you press Save.
- To start over, press **Reset to defaults** and then **Save**, or delete the file while the game is closed.
- The log file is **er_seamless_qol.log**, next to the DLL. It is rewritten each time the game starts.

## Updates

- Each time the game starts, dinput8.dll looks for a newer version of the mod in the project's GitHub repository (RogerVCruz/qol-for-slc) and installs it before the mod loads. You never need to replace files by hand for a mod update.
- It installs a file only if it carries a valid signature from the mod's author and matches the signed size and checksum. It never installs an older version.
- The previous version is kept as SeamlessQoL\er_seamless_qol.dll.bak.
- Without internet, or if anything goes wrong, the game starts with the version you already have.
- Settings > Updates shows the installed version and the result of the last check, and has the switch to turn the check off.
- After an update, the corner hint says "Updated from version ... to ..." for the first minute.

## Troubleshooting

### The menu does not open
- Check that er_seamless_qol.log exists next to the DLL. If it does not, the mod was not loaded (see the next entry).
- If the log exists, look for lines that contain ERROR.
- Check menu_hotkey in er_seamless_qol.toml in case the key was changed.
- Click the game window so it has focus, then press the key again.

### There is no log file
The DLL was not loaded, or its folder cannot be written to. Check the Install section of the README and that the folder is not read-only.

### The game crashes at start
Remove the mod (see Uninstall in the README) and start the game again to confirm the mod is the cause. When you report the problem, include er_seamless_qol.log.

### The Teleport button is greyed out
The reason is shown next to it. "Their position could not be worked out" means the mod cannot tell where your friend is: open the world map once, or wait until they move; with two or more friends in other areas at once the mod cannot tell them apart. "Hostile player" means an invader is in the session; teleport stays off until they leave.

### My friend is not highlighted on the world map
Check that Indicators > Highlight friends on the world map is on. Indicators > Diagnostics shows how many other players the game places on the world map; if it says 0, the game has no position for them right now (for example during their loading screen).

### The party HUD or a marker is missing for a friend
Only players the game has loaded near you appear. Move closer; a friend in another area or dungeon is not shown. Indicators > Diagnostics lists the players the mod can see.

### Clicks in the menu also move my character
- Open er_seamless_qol.log and look for "input blocking ready". If it says "input blocking unavailable" instead, the reason follows on the same line; include it when you report the problem.
- A gamepad is not blocked while the menu is open. Put it down while you use the menu.

### The overlay conflicts with another overlay
Other programs that draw over DirectX 12 games can conflict with this overlay, for example the Steam overlay, MSI Afterburner / RivaTuner, Discord or ReShade. Turn them off one at a time to find the conflict.

## Known limits

- Friend markers and the party HUD only see players loaded near you. Markers may be off during cutscenes or special camera modes. The world map highlight and teleport also reach friends in other areas.
- Teleport to a friend in another area while you are in the Realm of Shadow works only when they are in the Realm of Shadow's open world.
- Teleport to a far friend lands at the Site of Grace nearest them; inside a big dungeon that can still be a walk.
- The party HUD shows FP only when the game provides it; for other players it usually does not.
- The world map highlight was tested with one friend in the same area. Teleport to a friend in another area was tested up to the grace warp; the move from the grace to the friend (fixed in v0.4.1) has not been tested in game yet.
- A friend in another area has no position in your world: the in-world marker is hidden for them, and the party HUD shows the distance on the world map ("other area").
- Tested on eldenring.exe file version 2.4.0.0 with Seamless Co-op 1.9.8, solo and with one friend.
- While the menu is open, mouse and keyboard input is kept from the game, but a gamepad is not.
<!-- GUIDE:END -->

## Install

The game loads the mod through a small `dinput8.dll` loader. `eldenring.exe` imports `DINPUT8.dll`, and Windows looks in the game folder first. The loader passes DirectInput through to the real Windows DLL, keeps the mod up to date (see Updates in the guide), then loads it.

You install once; later versions arrive automatically.

1. Close the game.
2. Copy `dinput8.dll` into the game folder, next to `eldenring.exe`.
3. Create a folder named `SeamlessQoL` in the game folder and copy `er_seamless_qol.dll` into it (or the one from this repository's `update` folder).
4. Start the game with `ersc_launcher.exe` as usual. The "loaded" note appears in the top-left corner.

If another mod already uses `dinput8.dll`, the two cannot both be installed this way.

## Uninstall

Delete `dinput8.dll` (and `dinput8_loader.log`) from the game folder, and the `SeamlessQoL` folder. The game then starts exactly as before.

## Build from source

Requirements: Rust stable for `x86_64-pc-windows-msvc`, and Visual Studio 2022 Build Tools with the C++ workload.

```
cargo build --release
cargo test
```

The DLL is written to `target\release\er_seamless_qol.dll`. The C runtime is linked statically, so the DLL does not need the Visual C++ redistributable.

The in-game Guide tab is built from the part of this README between the `GUIDE:BEGIN` and `GUIDE:END` markers. Edit the guide here and rebuild; `cargo test` checks that the required sections are still present.

### Publishing an update (maintainer)

1. Bump `version` under `[workspace.package]` in `Cargo.toml`.
2. Run `powershell -ExecutionPolicy Bypass -File tools\release.ps1`. It builds, tests, and writes `update\er_seamless_qol.dll` plus `update\manifest.txt` signed with the maintainer's private key.
3. Commit and push `update\`. Installed copies pick it up at their next game start.

The signing key is created once with `tools\new-signing-key.ps1`. The private half is stored outside the repository (`%USERPROFILE%\.qol-for-slc\signing-key.bin`, protected with Windows DPAPI); its public half is `crates\dinput8_loader\src\update_key.rs`.

## Credits and licenses

- [hudhook](https://github.com/veeenu/hudhook) by Andrea Venuta (MIT): overlay hooking and the DirectX 12 ImGui renderer.
- [Dear ImGui](https://github.com/ocornut/imgui) by Omar Cornut (MIT) and [imgui-rs](https://github.com/imgui-rs/imgui-rs) (MIT / Apache-2.0).
