//! Read-only access to game state: players, their positions and names, and
//! the camera.
//!
//! Addresses come from an AOB signature (globals) and RTTI vtables (types),
//! both resolved once at startup. Every pointer we follow is type-checked
//! against its vtable before use. See `docs/re-ledger.md` for where each
//! offset comes from and how well it is verified.

pub mod mem;
pub mod pe;
pub mod probe;
pub mod rtti;
pub mod scan;
pub mod worldmap;

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Instant;

use scan::RipSignature;
use tracing::{info, warn};

/// Global holding the `WorldChrManImp*`. Verified on exe 2.4.0.0 (1 match,
/// agrees with the Practice Tool).
pub const WORLD_CHR_MAN: RipSignature =
    RipSignature { name: "WorldChrMan", pattern: "48 8B 05 ?? ?? ?? ?? 48 85 C0 74 0F 48 39 88", disp_offset: 3, insn_len: 7 };

/// Global holding the `CSMenuManImp*` (Practice Tool; 1 match on 2.4.0.0).
/// Root for the map research mode.
pub const MENU_MAN: RipSignature = RipSignature {
    name: "CSMenuManImp",
    pattern: "48 8B 0D ?? ?? ?? ?? 48 8B 49 08 E8 ?? ?? ?? ?? 48 8B D0 48 8B CE E8 ?? ?? ?? ??",
    disp_offset: 3,
    insn_len: 7,
};

/// Global holding the `CSLuaEventManager*` (Practice Tool; 1 match on 2.4.0.0).
pub const LUA_EVENT_MAN: RipSignature = RipSignature {
    name: "CSLuaEventManager",
    pattern: "48 8B 05 ?? ?? ?? ?? 48 85 C0 74 ?? 41 BE 01 00 00 00 44 89 75 83",
    disp_offset: 3,
    insn_len: 7,
};

/// Grace warp function (Practice Tool). The match starts at the previous
/// function's `ret`; the entry is 2 bytes later. 1 match on 2.4.0.0.
pub const LUA_WARP: &str = "C3 ?? ?? ?? ?? ?? ?? 57 48 83 EC ?? 48 8B FA 44";
const LUA_WARP_ENTRY: u32 = 2;
/// First bytes of the entry on 2.4.0.0: `mov [rsp+10h], rbx; push rdi`.
/// Checked so a shifted match never gets called.
const LUA_WARP_PROLOGUE: [u8; 6] = [0x48, 0x89, 0x5C, 0x24, 0x10, 0x57];

/// RTTI classes whose vtables we check pointers against.
pub const CLASSES: &[&str] =
    &["WorldChrManImp@CS", "PlayerIns@CS", "PlayerGameData@CS", "CSChrPhysicsModule@CS", "CSChrDataModule@CS", "ChrCam@CS"];

/// Structure offsets. Sources: Practice Tool (PT, supports 2.4.0) and
/// fromsoftware-rs (FSRS, layouts for 2.7.2).
pub mod layout {
    /// `WorldChrMan.main_player` (PT; 497 uses in 2.4.0 code).
    pub const MAIN_PLAYER: usize = 0x1E508;
    /// `WorldChrMan.player_chr_set` (FSRS; PT reads its entries at +0x10EF8).
    pub const PLAYER_CHR_SET: usize = 0x10EE0;
    pub const CHR_SET_CAPACITY: usize = 0x10;
    pub const CHR_SET_ENTRIES: usize = 0x18;
    pub const CHR_SET_ENTRY_SIZE: usize = 0x10;
    /// `WorldChrMan.chr_cam`: FSRS has 0x1ECF0 (2.7.2); 2.4.0 code uses
    /// 0x1ECE8 and never 0x1ECF0. Searched by vtable in `CHR_CAM_WINDOW`.
    pub const CHR_CAM_GUESS: usize = 0x1ECE8;
    pub const CHR_CAM_WINDOW: (usize, usize) = (0x1EC00, 0x1EE00);
    /// `ChrIns.modules` (PT).
    pub const CHR_MODULES: usize = 0x190;
    pub const MODULE_DATA: usize = 0x0;
    pub const MODULE_PHYSICS: usize = 0x68;
    /// `CSChrPhysicsModule.position` (PT and FSRS agree).
    pub const PHYSICS_POSITION: usize = 0x70;
    /// `CSChrDataModule.hp` / `max_hp` (PT and FSRS agree; HP verified in game).
    pub const DATA_HP: usize = 0x138;
    pub const DATA_MAX_HP: usize = 0x13C;
    /// `CSChrDataModule.fp` / `max_fp` (FSRS).
    pub const DATA_FP: usize = 0x148;
    pub const DATA_MAX_FP: usize = 0x14C;
    /// `ChrIns.chr_type` (i32; FSRS). Values in `chr_type`.
    pub const CHR_TYPE: usize = 0x68;
    /// `PlayerIns` map id of the block the player is in (PT, `V1_08`..`V2_07_2`).
    pub const MAP_ID: usize = 0x6D0;
    /// `PlayerIns` position in its map block's coordinates (PT "global position").
    pub const GLOBAL_POSITION: usize = 0x6C0;
    /// `PlayerIns.player_game_data`: FSRS 0x580 (2.7.2). Searched by vtable.
    pub const PLAYER_GAME_DATA_GUESS: usize = 0x580;
    pub const PLAYER_GAME_DATA_WINDOW: (usize, usize) = (0x540, 0x600);
    /// `PlayerGameData.character_name`, UTF-16, 17 units (FSRS).
    pub const CHARACTER_NAME: usize = 0x9C;
    /// `CSCam` (FSRS): 4x4 f32 matrix with rows right, up, forward, position,
    /// then fov, aspect ratio, near and far planes.
    pub const CAM_MATRIX: usize = 0x10;
    pub const CAM_FOV: usize = 0x50;
    pub const CAM_ASPECT: usize = 0x54;
    pub const CAM_NEAR: usize = 0x58;
}

/// Absolute addresses resolved at startup.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub module_base: usize,
    /// End of the mapped image (base + highest section end).
    pub module_end: usize,
    /// Address of the global that holds `WorldChrManImp*`.
    pub world_chr_man_global: usize,
    /// Address of the global that holds `CSMenuManImp*`, if found.
    pub menu_man_global: Option<usize>,
    /// Address of the global that holds `CSLuaEventManager*`, if found.
    pub lua_event_man_global: Option<usize>,
    /// Entry of the grace warp function, if found and its prologue matched.
    pub lua_warp: Option<usize>,
    pub vtables: HashMap<String, usize>,
    /// `.data` sections as (absolute start, length), for global scans.
    pub data_sections: Vec<(usize, usize)>,
}

impl Resolved {
    pub fn vtable(&self, class: &str) -> Option<usize> {
        self.vtables.get(class).copied()
    }
}

static RESOLVED: OnceLock<Result<Resolved, String>> = OnceLock::new();

/// Resolve signatures and vtables in the running game. Call once, off the
/// render thread (it copies and scans about 90 MB).
pub fn resolve_at_startup() {
    let started = Instant::now();
    let result = resolve_running();
    match &result {
        Ok(r) => {
            info!("game data resolved in {} ms: WorldChrMan global at base+{:#x}", started.elapsed().as_millis(), r.world_chr_man_global - r.module_base);
            for class in CLASSES {
                match r.vtable(class) {
                    Some(v) => info!("  vtable {class}: base+{:#x}", v - r.module_base),
                    None => warn!("  vtable {class}: not found"),
                }
            }
            let map_found = probe::MAP_CLASSES.iter().filter(|c| r.vtable(c).is_some()).count();
            info!(
                "  map research: {map_found}/{} map classes, CSMenuManImp global {}",
                probe::MAP_CLASSES.len(),
                r.menu_man_global.map_or("not found".to_owned(), |g| format!("base+{:#x}", g - r.module_base))
            );
            let rel = |a: Option<usize>| a.map_or("not found".to_owned(), |a| format!("base+{:#x}", a - r.module_base));
            info!("  grace warp: CSLuaEventManager global {}, LuaWarp {}", rel(r.lua_event_man_global), rel(r.lua_warp));
        },
        Err(e) => warn!("game data unavailable, friend markers are disabled: {e}"),
    }
    let _ = RESOLVED.set(result);
}

fn resolve_running() -> Result<Resolved, String> {
    // SAFETY: null name returns the process executable's module handle.
    let module = unsafe { hudhook::windows::Win32::System::LibraryLoader::GetModuleHandleW(hudhook::windows::core::PCWSTR::null()) }
        .map_err(|e| format!("GetModuleHandleW: {e}"))?;
    let image = pe::Image::from_module(module.0 as usize)?;
    if image.unreadable_pages > 0 {
        info!("{} image pages were unreadable and skipped", image.unreadable_pages);
    }
    resolve_in(&image)
}

/// Shared by the running game and the on-disk tests.
pub fn resolve_in(image: &pe::Image) -> Result<Resolved, String> {
    let base = image.base as usize;
    let wcm = scan::resolve_rip(image, &WORLD_CHR_MAN)?;
    let menu = scan::resolve_rip(image, &MENU_MAN).ok();
    let lua_event_man = scan::resolve_rip(image, &LUA_EVENT_MAN).ok();
    let lua_warp = find_lua_warp(image);
    let all: Vec<&str> = CLASSES.iter().chain(probe::MAP_CLASSES).copied().collect();
    let vtables: HashMap<String, usize> = rtti::vtables(image, &all).into_iter().map(|(k, v)| (k, base + v as usize)).collect();
    for required in ["WorldChrManImp@CS", "PlayerIns@CS"] {
        if !vtables.contains_key(required) {
            return Err(format!("vtable for {required} not found"));
        }
    }
    let module_end = image.sections.iter().map(|s| base + s.rva as usize + s.data.len()).max().unwrap_or(base);
    let data_sections = image.named(".data").map(|s| (base + s.rva as usize, s.data.len())).collect();
    Ok(Resolved {
        module_base: base,
        module_end,
        world_chr_man_global: base + wcm as usize,
        menu_man_global: menu.map(|m| base + m as usize),
        lua_event_man_global: lua_event_man.map(|m| base + m as usize),
        lua_warp: lua_warp.map(|m| base + m as usize),
        vtables,
        data_sections,
    })
}

/// RVA of the grace warp function: exactly one match, with the expected prologue.
fn find_lua_warp(image: &pe::Image) -> Option<u32> {
    let pattern = scan::Pattern::parse(LUA_WARP).ok()?;
    let [hit] = scan::find_all(image, &pattern)[..] else { return None };
    let entry = hit + LUA_WARP_ENTRY;
    let s = image.section_of(entry)?;
    let at = (entry - s.rva) as usize;
    (s.data.get(at..at + LUA_WARP_PROLOGUE.len()) == Some(&LUA_WARP_PROLOGUE[..])).then_some(entry)
}

pub fn resolved() -> Option<&'static Resolved> {
    RESOLVED.get().and_then(|r| r.as_ref().ok())
}

pub fn resolve_error() -> Option<&'static str> {
    RESOLVED.get().and_then(|r| r.as_ref().err()).map(String::as_str)
}

/// `ChrIns.chr_type` values (fromsoftware-rs `ChrType`).
pub mod chr_type {
    pub const LOCAL: i32 = 0;
    pub const WHITE_PHANTOM: i32 = 1;
    pub const DUELIST: i32 = 2;
    pub const GRAY_PHANTOM: i32 = 8;
    pub const BLOODY_FINGER: i32 = 15;
    pub const RECUSANT: i32 = 16;
    pub const BLUE_PHANTOM: i32 = 17;
    pub const FESTERING_BLOODY_FINGER: i32 = 18;
    pub const WHITE_SUMMON_NPC: i32 = 19;
    pub const BLOODY_FINGER_NPC: i32 = 20;
    pub const RECUSANT_NPC: i32 = 21;

    /// Players hostile to the host's world (invaders, duelists).
    pub const HOSTILE: &[i32] = &[DUELIST, BLOODY_FINGER, RECUSANT, FESTERING_BLOODY_FINGER, BLOODY_FINGER_NPC, RECUSANT_NPC];

    /// Range the game uses; anything else means the offset is wrong.
    pub fn is_known(t: i32) -> bool {
        (-1..=22).contains(&t)
    }

    pub fn name(t: i32) -> &'static str {
        match t {
            LOCAL => "local",
            WHITE_PHANTOM => "cooperator",
            DUELIST => "duelist",
            GRAY_PHANTOM => "gray phantom",
            BLOODY_FINGER => "invader",
            RECUSANT => "recusant",
            BLUE_PHANTOM => "hunter",
            FESTERING_BLOODY_FINGER => "festering invader",
            WHITE_SUMMON_NPC => "summoned NPC",
            BLOODY_FINGER_NPC | RECUSANT_NPC => "NPC invader",
            t if is_known(t) => "other",
            _ => "unreadable",
        }
    }
}

pub type Vec3 = [f32; 3];

#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    /// Address of the `PlayerIns`, to tell players apart between frames.
    pub id: usize,
    pub name: String,
    /// Havok world position of the character's feet (meters).
    pub position: Vec3,
    pub hp: Option<(i32, i32)>,
    pub fp: Option<(i32, i32)>,
    pub chr_type: Option<i32>,
    pub map_id: Option<u32>,
    /// Position in the coordinates of block `map_id` (`PlayerIns+0x6C0`).
    /// Valid for the local player; Seamless leaves remote players' unset.
    pub block_position: Option<Vec3>,
}

impl Player {
    pub fn is_down(&self) -> bool {
        self.hp.is_some_and(|(hp, _)| hp <= 0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub right: Vec3,
    pub up: Vec3,
    pub forward: Vec3,
    pub position: Vec3,
    /// Vertical field of view in radians.
    pub fov: f32,
    pub aspect: f32,
    pub near: f32,
}

/// What the overlay needs for one frame.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub local: Option<Player>,
    pub others: Vec<Player>,
    pub camera: Option<Camera>,
    /// The game's world map data (you and remote players in map coordinates).
    pub map: Option<worldmap::WorldMap>,
    /// Why the snapshot is incomplete, for the Diagnostics view.
    pub problem: Option<&'static str>,
}

/// Field offsets found at runtime by vtable, remembered after the first hit.
#[derive(Debug, Default, Clone, Copy)]
pub struct Discovered {
    pub chr_cam: Option<usize>,
    pub player_game_data: Option<usize>,
}

/// Per-frame reader. Owns the offsets discovered at runtime.
#[derive(Debug, Default)]
pub struct Tracker {
    pub discovered: Discovered,
}

/// First offset in `[from, to)` (8-aligned) whose pointer has `vtable`,
/// trying `guess` first.
fn find_field(obj: usize, guess: usize, (from, to): (usize, usize), vtable: usize) -> Option<usize> {
    let hit = |off: usize| mem::read_ptr(obj + off).is_some_and(|p| mem::has_vtable(p, vtable));
    if hit(guess) {
        return Some(guess);
    }
    (from..to).step_by(8).find(|&off| hit(off))
}

fn read_vec3(addr: usize) -> Option<Vec3> {
    let v: [f32; 3] = mem::read(addr)?;
    v.iter().all(|c| c.is_finite()).then_some(v)
}

impl Tracker {
    pub fn snapshot(&mut self) -> Snapshot {
        let Some(r) = resolved() else {
            return Snapshot { problem: Some("game data not resolved (see log)"), ..Default::default() };
        };
        let Some(wcm) = mem::read_ptr(r.world_chr_man_global) else {
            return Snapshot { problem: Some("WorldChrMan not created yet (title screen?)"), ..Default::default() };
        };
        let player_vt = r.vtable("PlayerIns@CS").unwrap_or(0);
        if !r.vtable("WorldChrManImp@CS").is_some_and(|v| mem::has_vtable(wcm, v)) {
            return Snapshot { problem: Some("WorldChrMan has an unexpected type"), ..Default::default() };
        }
        let main = mem::read_ptr(wcm + layout::MAIN_PLAYER).filter(|&p| mem::has_vtable(p, player_vt));
        let Some(main) = main else {
            return Snapshot { problem: Some("no local player loaded"), ..Default::default() };
        };

        // Remember where PlayerGameData and ChrCam live in this game version.
        if self.discovered.player_game_data.is_none()
            && let Some(vt) = r.vtable("PlayerGameData@CS")
        {
            self.discovered.player_game_data = find_field(main, layout::PLAYER_GAME_DATA_GUESS, layout::PLAYER_GAME_DATA_WINDOW, vt);
            if let Some(off) = self.discovered.player_game_data {
                info!("PlayerIns.player_game_data found at +{off:#x}");
            }
        }
        if self.discovered.chr_cam.is_none()
            && let Some(vt) = r.vtable("ChrCam@CS")
        {
            self.discovered.chr_cam = find_field(wcm, layout::CHR_CAM_GUESS, layout::CHR_CAM_WINDOW, vt);
            if let Some(off) = self.discovered.chr_cam {
                info!("WorldChrMan.chr_cam found at +{off:#x}");
            }
        }

        let mut snap = Snapshot { local: self.player(r, main), ..Default::default() };

        let set = wcm + layout::PLAYER_CHR_SET;
        let capacity = mem::read::<u32>(set + layout::CHR_SET_CAPACITY).unwrap_or(0).min(64) as usize;
        if let Some(entries) = mem::read_ptr(set + layout::CHR_SET_ENTRIES) {
            for i in 0..capacity {
                let Some(p) = mem::read_ptr(entries + i * layout::CHR_SET_ENTRY_SIZE) else { continue };
                if p != main && mem::has_vtable(p, player_vt)
                    && let Some(player) = self.player(r, p)
                {
                    snap.others.push(player);
                }
            }
        }

        snap.camera = self.camera(r, wcm);
        snap.map = worldmap::read(r);
        if snap.camera.is_none() {
            snap.problem = Some("camera not found");
        }
        snap
    }

    /// The physics module of `PlayerIns` `p`, type-checked.
    fn physics_module(r: &Resolved, p: usize) -> Option<usize> {
        let modules = mem::read_ptr(p + layout::CHR_MODULES)?;
        let physics = mem::read_ptr(modules + layout::MODULE_PHYSICS)?;
        let vt = r.vtable("CSChrPhysicsModule@CS")?;
        mem::has_vtable(physics, vt).then_some(physics)
    }

    fn player(&self, r: &Resolved, p: usize) -> Option<Player> {
        let modules = mem::read_ptr(p + layout::CHR_MODULES)?;
        let physics = Self::physics_module(r, p)?;
        let position = read_vec3(physics + layout::PHYSICS_POSITION)?;

        let data = mem::read_ptr(modules + layout::MODULE_DATA).filter(|&d| r.vtable("CSChrDataModule@CS").is_some_and(|vt| mem::has_vtable(d, vt)));
        let pair = |a: usize, b: usize| -> Option<(i32, i32)> {
            let d = data?;
            let (cur, max) = (mem::read::<i32>(d + a)?, mem::read::<i32>(d + b)?);
            (max > 0 && max < 100_000 && (0..=max).contains(&cur.max(0))).then_some((cur, max))
        };
        let hp = pair(layout::DATA_HP, layout::DATA_MAX_HP);
        let fp = pair(layout::DATA_FP, layout::DATA_MAX_FP);
        let chr_type = mem::read::<i32>(p + layout::CHR_TYPE);
        let map_id = mem::read::<u32>(p + layout::MAP_ID);
        let block_position = read_vec3(p + layout::GLOBAL_POSITION);

        let name = self
            .discovered
            .player_game_data
            .and_then(|off| mem::read_ptr(p + off))
            .and_then(|pgd| mem::read::<[u16; 17]>(pgd + layout::CHARACTER_NAME))
            .map(|raw| {
                let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
                String::from_utf16_lossy(&raw[..end]).chars().filter(|c| !c.is_control()).collect::<String>()
            })
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "Player".to_owned());

        Some(Player { id: p, name, position, hp, fp, chr_type, map_id, block_position })
    }

    /// Start the game's own warp to a Site of Grace (a loading screen
    /// follows), the way the Practice Tool's grace warp does:
    /// `LuaWarp(*(mgr + 0x18), *(mgr + 0x08), grace_entity - 1000)`.
    /// Call from the render thread, like the Practice Tool.
    pub fn warp_to_grace(&self, grace_entity: u32) -> Result<(), &'static str> {
        let r = resolved().ok_or("game data not resolved")?;
        let func = r.lua_warp.ok_or("warp function not found in this game version")?;
        let mgr = r.lua_event_man_global.and_then(mem::read_ptr).ok_or("CSLuaEventManager not available")?;
        let a1 = mem::read_ptr(mgr + 0x18).ok_or("warp argument 1 not available")?;
        let a2 = mem::read_ptr(mgr + 0x08).ok_or("warp argument 2 not available")?;
        let target = grace_entity.checked_sub(1000).ok_or("invalid grace")?;
        // SAFETY: `func` is the entry of the game's LuaWarp, found by a unique
        // signature and checked prologue; the arguments are the ones the
        // Practice Tool passes on this version.
        let warp: extern "system" fn(u64, u64, u32) = unsafe { std::mem::transmute(func) };
        warp(a1 as u64, a2 as u64, target);
        Ok(())
    }

    /// Move the local character to `dest` (Havok position) by writing its
    /// physics position, the way the Practice Tool's position teleport does.
    /// Only safe inside the loaded area: callers must check
    /// [`crate::teleport::check`] first.
    pub fn teleport_local_to(&self, dest: Vec3) -> Result<(), &'static str> {
        let r = resolved().ok_or("game data not resolved")?;
        let wcm = mem::read_ptr(r.world_chr_man_global).ok_or("WorldChrMan not available")?;
        let player_vt = r.vtable("PlayerIns@CS").ok_or("no PlayerIns vtable")?;
        let main = mem::read_ptr(wcm + layout::MAIN_PLAYER).filter(|&p| mem::has_vtable(p, player_vt)).ok_or("your character is not loaded")?;
        let physics = Self::physics_module(r, main).ok_or("physics module not found")?;
        if !dest.iter().all(|c| c.is_finite()) {
            return Err("invalid destination");
        }
        if mem::write(physics + layout::PHYSICS_POSITION, &dest) { Ok(()) } else { Err("position write failed") }
    }

    fn camera(&self, r: &Resolved, wcm: usize) -> Option<Camera> {
        let off = self.discovered.chr_cam?;
        let cam = mem::read_ptr(wcm + off).filter(|&c| r.vtable("ChrCam@CS").is_some_and(|vt| mem::has_vtable(c, vt)))?;
        let m: [[f32; 4]; 4] = mem::read(cam + layout::CAM_MATRIX)?;
        let fov = mem::read::<f32>(cam + layout::CAM_FOV)?;
        let aspect = mem::read::<f32>(cam + layout::CAM_ASPECT)?;
        let near = mem::read::<f32>(cam + layout::CAM_NEAR)?;
        let all = m.iter().flatten().copied().chain([fov, aspect, near]);
        if !all.into_iter().all(f32::is_finite) {
            return None;
        }
        let v = |row: [f32; 4]| [row[0], row[1], row[2]];
        Some(Camera { right: v(m[0]), up: v(m[1]), forward: v(m[2]), position: v(m[3]), fov, aspect, near })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Games\Elden Ring\ELDEN RING\eldenring.exe";

    /// Runs the real signature and RTTI code against the installed exe and
    /// compares with the values recorded in docs/re-ledger.md (exe 2.4.0.0).
    /// Skips (passes) when the exe is not present.
    #[test]
    fn resolves_known_addresses_in_installed_exe() {
        let Ok(bytes) = std::fs::read(EXE) else {
            eprintln!("skipped: {EXE} not found");
            return;
        };
        let image = pe::Image::from_file(&bytes).unwrap();
        let r = resolve_in(&image).unwrap();
        let rva = |abs: usize| abs - r.module_base;
        assert_eq!(rva(r.world_chr_man_global), 0x3d65f88);
        let expect = [
            ("WorldChrManImp@CS", 0x2a4b900),
            ("PlayerIns@CS", 0x2a7cb40),
            ("PlayerGameData@CS", 0x29e5fa8),
            ("CSChrPhysicsModule@CS", 0x2a39860),
            ("CSChrDataModule@CS", 0x2a35088),
            ("ChrCam@CS", 0x2a279f8),
        ];
        for (class, want) in expect {
            assert_eq!(r.vtable(class).map(rva), Some(want), "{class}");
        }
        assert_eq!(r.menu_man_global.map(rva), Some(0x3d6b7b0), "CSMenuManImp global (ledger)");
        assert_eq!(r.lua_event_man_global.map(rva), Some(0x3d67e48), "CSLuaEventManager global (ledger)");
        assert_eq!(r.lua_warp.map(rva), Some(0x599d00), "LuaWarp entry (ledger)");
        let missing: Vec<&str> = probe::MAP_CLASSES.iter().copied().filter(|c| r.vtable(c).is_none()).collect();
        assert!(missing.is_empty(), "map classes without a vtable: {missing:?}");
        assert!(!r.data_sections.is_empty() && r.module_end > r.module_base);
    }
}
