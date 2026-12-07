# Reverse-engineering finding ledger

Target: `eldenring.exe`, file version **2.4.0.0** (Practice Tool's `V2_04_0`; which in-game patch number this is has not been checked).

| Fact | Value |
|---|---|
| SHA-256 | `5e168646d33f10d797479ca47843eff7ff21e69e4df369f6e06c701767538874` |
| Size | 87,013,912 bytes |
| PE link timestamp | 2024-08-27 14:30:34 UTC |
| Image base | `0x140000000` |
| Executable sections | `.text` (RVA `0x1000`, 43.6 MB), `.interpr` (`0x29a3000`), second `.text` (`0x4c0e000`, 18.8 MB; likely Arxan/GuardIT anti-tamper code, an inference) |

**Evidence types used below**
- **file-scan**: observed by `tools/re/aobscan.js` / `rtti.js` reading the exe bytes (SHA-256 above). Deterministic and re-runnable: `node tools/re/aobscan.js <exe> tools/re/signatures-2.4.0.json`.
- **community**: taken from a third-party project (source named). Not trusted until corroborated.
- **REA**: an REA Evidence ID from Ghidra analysis. **None yet**: Ghidra auto-analysis has not run (see Open items).
- **runtime**: observed in the running game, through the mod's log (`SeamlessQoL\er_seamless_qol.log`) and what the user saw. See "Runtime observations".

All RVAs are relative to the image base. "Static" means the address of a global variable in `.data` that holds a pointer to the object at runtime (its value in the file is not meaningful).

## Signatures (AOB), verified 2026-11-04 on 2.4.0.0

`rip` = target is `match + insn_len + int32(match + disp_off)`; all `rip` signatures here use `disp_off = 3`, `insn_len = 7`.

| Name | Pattern | Kind | Matches | Resolves to | Agrees with Practice Tool `V2_04_0` | Confidence |
|---|---|---|---|---|---|---|
| WorldChrMan static | `48 8B 05 ?? ?? ?? ?? 48 85 C0 74 0F 48 39 88` | rip | 1 | `0x3d65f88` (.data) | yes | high (file-scan + community) |
| WorldChrMan static (alt) | `48 8B 35 ?? ?? ?? ?? 48 85 F6 ?? ?? BB 01 00 00 00 89 5C 24 20 48 8B B6` | rip | 1 | `0x3d65f88` | yes | high |
| FieldArea static | `48 8B 0D ?? ?? ?? ?? 48 ?? ?? ?? 44 0F B6 61 ?? E8 ?? ?? ?? ?? 48 63 87 ?? ?? ?? ?? 48 ?? ?? ?? 48 85 C0` | rip | 1 | `0x3d691d8` | yes | high |
| FieldArea static (fromsoftware-rs) | `48 8B 05 ?? ?? ?? ?? 48 85 C0 48 0F 44 C6` | rip | 1 | `0x3d691d8` | yes | high |
| GameDataMan static | `48 8B 05 ?? ?? ?? ?? 48 85 C0 74 05 48 8B 40 58 C3 C3` | rip | 1 | `0x3d5df38` | yes | high |
| GameMan static | `48 8B 1D ?? ?? ?? ?? 48 8B F8 48 85 DB 74 18 4C 8B 03` | rip | 1 | `0x3d69918` | yes | high |
| CSLuaEventManager static | `48 8B 05 ?? ?? ?? ?? 48 85 C0 74 ?? 41 BE 01 00 00 00 44 89 75 83` | rip | 1 | `0x3d67e48` | yes | high |
| CSSessionManager static | `48 8B 05 ?? ?? ?? ?? 33 F6 89 74 24 20 BF 01 00 00 00` | rip | 1 | `0x3d7a4d0` | yes | high |
| CSNetMan static | `48 8B 0D ?? ?? ?? ?? 48 85 C9 74 5E 48 8B 89 ?? ?? ?? ?? B2 01` | rip | 1 | `0x3d5ae60` | yes | high |
| CSMenuManImp static | `48 8B 0D ?? ?? ?? ?? 48 8B 49 08 E8 ?? ?? ?? ?? 48 8B D0 48 8B CE E8 ?? ?? ?? ??` | rip | 1 | `0x3d6b7b0` | yes | high |
| LuaWarp (grace warp) | `C3 ?? ?? ?? ?? ?? ?? 57 48 83 EC ?? 48 8B FA 44` | direct | 1 | match `0x599cfe`; function entry used by the Practice Tool is match **+2** = `0x599d00` | yes | high for the match; entry +2 is community |

Patterns with no match on 2.4.0 (variants for other versions, kept out of the table): `WorldChrMan` long form, `CSLuaEventManager` form ending `44 89 74 24`.

## RTTI vtables (file-scan, 2.4.0.0)

Resolved as class name → TypeDescriptor → CompleteObjectLocator → vtable. Use: at runtime, a pointer is only trusted as type X if `*(ptr) == image_base + vtable_rva(X)`. This guards every offset below against version drift.

| Class | vtable RVA |
|---|---|
| `CS::WorldChrManImp` | `0x2a4b900` |
| `CS::PlayerIns` | `0x2a7cb40` |
| `CS::ChrIns` | `0x2a2e0b8` |
| `CS::ChrSet` | `0x2a3e318` |
| `CS::ChrCam` | `0x2a279f8` |
| `CS::CSPersCam` | `0x2a9d9c0` |
| `CS::CSCam` | `0x2a9d998` |
| `CS::CSCameraImp` | `0x2a27fe0` |
| `CS::FieldArea` | `0x2a78d98` |
| `CS::CSSessionManagerImp` | `0x2b9a0c0` |
| `CS::PlayerGameData` | `0x29e5fa8` |
| `CS::NetChrSetSync` | `0x2a46bd0` |
| `CS::OpenFieldChrSet` | `0x2a485a0` |

The vtable RVAs are version-specific. The DLL should resolve them at startup the same way, by name, not hardcode them.

## Structure offsets

| Field | Offset | Source | Corroboration on 2.4.0 | Confidence |
|---|---|---|---|---|
| `WorldChrMan.main_player` (`PlayerIns*`) | `+0x1E508` | Practice Tool (`V1_07`..`V2_07_2`), fromsoftware-rs layout (2.7.2) | displacement `0x1E508` occurs 497× in code vs 4–6× for ±8 (file-scan); runtime: `PlayerIns`-typed pointer, correct name and position | high (runtime) |
| `WorldChrMan.player_chr_set` (`ChrSet<PlayerIns>`) | `+0x10EE0`; its `entries` pointer at `+0x10EF8`, 0x10-byte entries | fromsoftware-rs layout, Practice Tool `net_players_ins = 0x10EF8` | runtime: the friend's `PlayerIns` was found through it | high (runtime) |
| `ChrSet.capacity` | `+0x10` (u32) | fromsoftware-rs | runtime: iteration over it found the friend | high (runtime) |
| `WorldChrMan.chr_cam` (`ChrCam*`) | 2.7.2: `+0x1ECF0`; **2.4.0: `+0x1ECE0`** | fromsoftware-rs (2.7.2); runtime vtable search | `0x1ECF0` occurs 0× in 2.4.0 code and `0x1ECE8` 14× (file-scan), which led to a wrong guess of `+0x1ECE8`. Runtime: the only `ChrCam`-typed pointer in `+0x1EC00..+0x1EE00` is at `+0x1ECE0`, and markers built from it line up on screen | high (runtime) |
| `PlayerIns.player_game_data` | `+0x580` | fromsoftware-rs (2.7.2) | runtime: `PlayerGameData`-typed pointer found at the guessed offset | high (runtime) |
| `PlayerGameData.character_name` (UTF-16, 17 units) | `+0x9C` | fromsoftware-rs | runtime: correct names shown for the local player and a friend | high (runtime) |
| `CSCam` matrix / fov / aspect / near / far | matrix (4×4 f32, rows right/up/forward/position) at `+0x10`, then `fov` `+0x50`, `aspect` `+0x54`, `near` `+0x58`, `far` `+0x5C` | fromsoftware-rs | none yet | medium |
| `ChrCam` begins with a `CSPersCam` (a `CSCam`) | `+0x0` | fromsoftware-rs | none yet | medium |
| `ChrIns.chr_type` (i32: 0 local, 1 cooperator, 2/15/16/18/20/21 hostile, ...) | `+0x68` | fromsoftware-rs (2.7.2) | none yet; shown in Diagnostics. Teleport refuses to run if any value is outside -1..=22 | medium |
| `CSChrDataModule.fp` / `max_fp` | `+0x148` / `+0x14C` | fromsoftware-rs | none yet; values are range-checked before display | medium |
| `PlayerIns` global position (x, y, z f32) | `+0x6C0` | Practice Tool (`V1_08`..`V2_07_2`) | none yet | medium |
| `PlayerIns` map id | `+0x6D0` | Practice Tool | none yet | medium |
| `ChrIns` modules | `+0x190`; data module `[+0]` (hp near `+0x138`), physics module `[+0x68]` (local position `+0x70`) | Practice Tool | none yet | medium |

## Warp

- Community (Practice Tool, `practice-tool/src/widgets/warp.rs`): `extern "system" fn(u64, u64, u32)` at `LuaWarp + 2`, called as `warp(*(CSLuaEventManager + 0x18), *(CSLuaEventManager + 0x08), grace_entity_id - 1000)`.
- This **warps to a Site of Grace**, not to a position or a player. Confidence: high that the call works in vanilla (widely used tool); unknown in Seamless Co-op.
- File-scan 2026-11-04: bytes at match `0x599cfe` are `C3 90 | 48 89 5C 24 10 57 48 83 EC 20 48 8B FA 44 89 41 1C 48 8B D9`. Entry +2 is a normal prologue (`mov [rsp+10h], rbx; push rdi`) and stores the third argument at `[rcx+0x1C]`. The mod calls it only if exactly one match exists and these 6 prologue bytes are present.
- Implemented (option a): the far teleport warps to the open-world grace nearest the friend, waits until the local player stands within 30 m of that grace, then does the near (physics) move. **Untested in game so far.**
- Grace table: `BonfireWarpParam` from `regulation.bin` (AES-256-CBC, SoulsFormats ER key, then DCX ZSTD and BND4). Row layout: `+0x08` entity id, `+0x20` area/gridX/gridZ (u8), `+0x24` pos x/y/z (f32, block coordinates). Graces of catacombs, caves and legacy dungeons carry the open-world position of their map icon, so only rows whose entity id matches their tile are kept (213 of 225 m60/m61 rows). Generated into `src/graces.rs` by `tools/re/gen_graces.py`.
- Runtime check of the coordinates: after a real grace warp to row 61443500 (`m60_44_35`, param position (-38.24, 74.57, 47.26)), the log showed the player at (-36.29, 74.53, 45.73) in `m60_44_35`. So `PlayerIns+0x6C0` uses the same block coordinates as the param.
- Open: (b) a map-id + coordinates warp (needs Ghidra); friends inside dungeons.

### Remote players under Seamless Co-op (runtime, 2026-11-04)

- `PlayerIns+0x6D0` map id reads `0xFFFFFFFF` and `+0x68` chr_type reads 0 for remote players.
- Their physics position (`+0x70` in the physics module) is in the local player's frame: the mod showed 3843 m and the user confirmed about 3.5 km. World position = local world position + (friend physics − local physics).
- `WorldMapViewModel@CS` `+0x28/+0x2c` is the local player on the world map (1 unit = 1 m; `m60_44_35`: x + 4224, 7552 − z). For `WorldMapRemotePlayerData@CS` see "World map" below (the first reading here was a stale entry).

## World map (2026-12-07)

- Map screen view (runtime, 2026-12-07, verified with a friend's ring landing on the game's own icon at zoom steps 2 and 1, and with the map scrolled): open dialog = `[[CSMenuManImp] + 0x80] + 0x10`, vtable `WorldMapDialog@CS` `0x2b2d7d8` (it stays a dangling pointer after the map closes: the vtable check is what tells open from closed). `WorldMapCursorControl@CS` (`0x2b29a98`) is embedded at dialog `+0x2db0` (the mod scans `+0x1000..+0x6000` if that moves). Cursor `+0xfc` = map position at the screen center; cursor `-0x1c` = visible map rectangle (left, top, right, bottom) for the full 1920x1080 stage, so pixels per map unit = display width / (right - left). `WorldMapZoomControl` at dialog `+0x2f08`: `+0x18` zoom step, `+0x28` current scale (2.25 / 0.7485 / 0.1988).
- `WorldMapViewModel@CS` vtable `0x2ad82e0`, `WorldMapRemotePlayerData@CS` `0x2ad6848`, `WorldMapRemotePlayerDataList@CS` `0x2ad6970` (file-scan, RTTI).
- View model = `[[CSMenuManImp] + 0x80] + 0x250` (runtime, map research mode, 2026-11-04 and 2026-12-07).
- View model ctor at `0x885530` (file-scan): `+0x78` is a `WorldMapRemotePlayerDataList` (ctor `0x87c940` called with `rcx = vm + 0x78`); the list's vector is `+0x10` begin / `+0x18` end (list methods `0x87cb50`, `0x87cb70`: element = `begin + i * 0x60`, count = `(end - begin) / 0x60`), i.e. view model `+0x88` / `+0x90`. The ctor pre-fills one default entry per player slot (loop at `0x88594f`), so entries exist when nobody is there; `+0xb8` holds the zoom step (u8).
- `WorldMapRemotePlayerData` (0x60 bytes, ctor `0x87c5b0`, copy loop `0x8850ba`): `+0x10` map position (x, y). Vtable slot 3 (`0x87c8e0`) sets `+0x0c` (shown on the map page being viewed) from `+0x59` (in use) and `+0x5c` (page code, -1 = none, compared by tens); slot 1 (`0x87c7c0`) passes the pin to the map UI only when `+0x0c` is set. The mod uses entries with `+0x59 != 0`, `+0x5c >= 0` and a non-zero position. Not yet checked with a friend in the session: the meaning of `+0x5c` values.
- Runtime 2026-12-07 (friend in the session, map closed, research mode): entry 0 `+0x10/+0x14` moved continuously at running speed (from 116 m to about 450 m from the standing local player over 4 minutes), so it is the friend's live map position. The 2026-11-04 reading that disagreed with physics (170 m vs 3.5 km) was most likely a stale, unused entry.
- Map coordinates (runtime, two tiles): `map_x = tile_x * 256 + x - 7040`, `map_y = 16512 - (tile_z * 256 + z)` for m60. The Realm of Shadow's map uses other constants (its `WorldMapPieceParam` rectangles, y from 1869 to 7803, do not fit the m60 formula), not determined.
- `WorldMapZoomControl` ctor `0x9e6260`: zoom step byte from the view model `+0xb8`; scale table at `0x2b324b0`: 0.19876, 0.74854, 2.25 (steps 0..2).
- Grace positions for every map: `BonfireWarpParam` rows of dungeons hold positions in their own map; `WorldMapLegacyConvParam` (0x30-byte rows: `+0x04` src map bytes, `+0x08` src xyz, `+0x14` dst map, `+0x18` dst xyz, `+0x24` isBasePoint) carries them to the open-world grid, with chains (m35 -> m11 -> m60). Base points with a real reference point agree within 1.23 m across all paths; rows that map the block origin to a tile corner do not and are not used. 419 of 422 graces convert (no conversion for m12_06 and m19_00).

## Runtime observations (2026-11-04, solo, Seamless Co-op 1.9.8)

| Observation | Evidence | Conclusion |
|---|---|---|
| A `dinput8.dll` proxy in the game root is loaded at start and can load `SeamlessQoL\er_seamless_qol.dll` | loader log "mod loaded" at 0.005 s; mod log | The proxy route works with `ersc_launcher.exe` |
| hudhook DX12 hooks install about 0.2 s after start; the first frame reaches the hook about 5–6 s later | mod log ("hooks applied", "overlay initialized") | Loading at process start is early enough |
| The game reads mouse and keyboard with `IDirectInputDevice8::GetDeviceState`, polled about 65 times a second; `GetDeviceData` was never called (0 calls in about 90 s) | hook counters in the mod log | Window-message filtering alone cannot keep input from the game. The DirectInput hook is required |
| `dinput8.dll` uses one `GetDeviceState` and one `GetDeviceData` implementation for mouse and keyboard, A and W interfaces | "1 GetDeviceState and 1 GetDeviceData target(s) hooked" | One hook per function is enough |
| While the menu was open, every `GetDeviceState` call was held back (5 openings: 614/614, 966/967, 260/260, 3766/3766, 54/54); the user confirmed the camera and character no longer react | mod log + user report | Input blocking works for mouse and keyboard. Gamepad (XInput) is not covered |
| Startup resolution in the running game takes about 300 ms and gives the same RVAs as the file scan (`WorldChrMan` global, all six vtables) | mod log "game data resolved" | The in-memory image matches the file for these regions; Arxan did not interfere |
| A friend in the same Seamless session (nearby) is a `PlayerIns` in `WorldChrMan.player_chr_set` with a valid physics position and name; markers sit above their head at a plausible distance | user report, Diagnostics view | Friend markers work. Open: friends in another area or dungeon |
| Camera conventions: `CSCam` matrix rows are right, up, forward, position; Y is up; no axis flip needed | self-marker and friend markers line up (user report) | `project()` is correct as written |
| The earlier crash at 11:31 was Seamless Co-op 2.0.1 failing on exe 2.4.0.0, not the mod | crash dump: about 9000 `ersc.dll` frames, no mod frames; 2.0.1 reports "No such pattern" on this exe | Seamless 1.9.8 is the build for this exe |

## Open items

1. **Ghidra/REA analysis not run.** REA serves no native results until Ghidra's default auto-analysis completes. Ghidra's headless launcher defaults to a 2 GB heap (`MAXMEM_DEFAULT=2G`), which is likely too small for this exe (inference). Needed for: REA Evidence IDs on the items above, the `CSCameraImp` static, the `chr_cam` offset, and a coordinates-capable warp.
   - 2026-11-04: user-level `GHIDRA_HEADLESS_MAXMEM=8G` set. After a `/mcp` reconnect the analysis JVM still started with `-Xmx2G` (observed in its command line): the reconnected server inherits Claude Code's own environment, which predates the variable. The run was stopped within minutes. Fix: restart Claude Code from a new terminal.
2. Remote players: a friend **nearby** is a loaded `PlayerIns` (verified 2026-11-04). A friend in **another area or dungeon** is still untested.
3. World units are assumed to be meters (community convention); unverified.
4. Units of `fov` (radians, vertical?) unverified.
