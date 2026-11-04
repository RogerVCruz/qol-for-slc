//! World map research mode (development aid, off by default).
//!
//! The world map screen's state (where it is centered, how far it is zoomed,
//! where remote players are drawn) is not documented anywhere we know of.
//! This mode, on a background thread and reading only:
//!
//! 1. finds globals in `.data` that point at world-map objects (by RTTI vtable),
//! 2. walks pointers from those objects and from `CSMenuManImp` to find the
//!    map screen's objects, logging each path once,
//! 3. watches those objects and logs which float fields change, while the
//!    user pans and zooms the map,
//! 4. logs the local player's position and map id once a second, so map
//!    values can be lined up with world coordinates.
//!
//! Everything goes to the mod log with the prefix `map-probe:`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use tracing::info;

use super::{Resolved, layout, mem, resolved};

/// RTTI classes of the world map we look for.
pub const MAP_CLASSES: &[&str] = &[
    "WorldMapManImp@CS",
    "WorldMapDialog@CS",
    "WorldMapDialogBase@CS",
    "WorldMapViewModel@CS",
    "WorldMapZoomControl@CS",
    "WorldMapCursorControl@CS",
    "WorldMapSelectControl@CS",
    "WorldMapScaleLayer@CS",
    "WorldMapTiledLayer@CS",
    "WorldMapArea@CS",
    "WorldMapRemotePlayerDataList@CS",
    "WorldMapRemotePlayerData@CS",
];

static ENABLED: AtomicBool = AtomicBool::new(false);
static THREAD_STARTED: AtomicBool = AtomicBool::new(false);
static LINES: AtomicUsize = AtomicUsize::new(0);
const MAX_LINES: usize = 6000;

pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Turn research mode on or off. The worker thread starts on first use.
pub fn set_enabled(on: bool) {
    if ENABLED.swap(on, Ordering::Relaxed) != on {
        info!("map-probe: research mode {}", if on { "on" } else { "off" });
    }
    if on && !THREAD_STARTED.swap(true, Ordering::Relaxed) {
        let _ = std::thread::Builder::new().name("er_qol map probe".into()).spawn(worker);
    }
}

fn log(line: String) {
    let n = LINES.fetch_add(1, Ordering::Relaxed);
    if n < MAX_LINES {
        info!("map-probe: {line}");
    } else if n == MAX_LINES {
        info!("map-probe: line limit reached; restart the game to record again");
    }
}

/// A user-space heap address outside the game image.
fn heap_like(v: usize, r: &Resolved) -> bool {
    (0x10000..0x7FFF_FFFF_0000).contains(&v) && v.is_multiple_of(8) && !(r.module_base..r.module_end).contains(&v)
}

fn qwords(bytes: &[u8]) -> impl Iterator<Item = (usize, usize)> + '_ {
    bytes.as_chunks::<8>().0.iter().enumerate().map(|(i, c)| (i * 8, usize::from_le_bytes(*c)))
}

struct Watched {
    class: String,
    path: String,
    prev: Vec<u8>,
}

struct Probe {
    map_vtables: HashMap<usize, String>,
    /// (global address, class) found in `.data`.
    globals: Vec<(usize, String)>,
    globals_scanned: bool,
    paths_logged: HashSet<String>,
    watched: HashMap<usize, Watched>,
    last_walk: Option<Instant>,
    last_player: Option<Instant>,
}

const WATCH_BYTES: usize = 0x400;
const NODE_BYTES: usize = 0x300;
const MAX_NODES: usize = 4000;
const MAX_DEPTH: usize = 3;

fn worker() {
    // Wait for startup resolution.
    let r = loop {
        if let Some(r) = resolved() {
            break r;
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    let map_vtables: HashMap<usize, String> = MAP_CLASSES.iter().filter_map(|c| Some((r.vtable(c)?, (*c).to_owned()))).collect();
    let mut p = Probe {
        map_vtables,
        globals: Vec::new(),
        globals_scanned: false,
        paths_logged: HashSet::new(),
        watched: HashMap::new(),
        last_walk: None,
        last_player: None,
    };
    loop {
        if ENABLED.load(Ordering::Relaxed) {
            p.tick(r);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

impl Probe {
    fn tick(&mut self, r: &Resolved) {
        if !self.globals_scanned {
            self.scan_globals(r);
            self.globals_scanned = true;
        }
        let now = Instant::now();
        if self.last_walk.is_none_or(|t| now - t > Duration::from_secs(3)) {
            self.walk(r);
            self.last_walk = Some(now);
        }
        if self.last_player.is_none_or(|t| now - t > Duration::from_secs(1)) {
            log_player(r);
            self.last_player = Some(now);
        }
        self.watch();
    }

    /// Globals in `.data` whose pointee has a world-map vtable.
    fn scan_globals(&mut self, r: &Resolved) {
        let started = Instant::now();
        let mut buf = vec![0u8; 0x10000];
        for &(start, len) in &r.data_sections {
            let mut off = 0;
            while off < len {
                let n = (len - off).min(buf.len());
                if mem::read_into(start + off, &mut buf[..n]) {
                    for (i, v) in qwords(&buf[..n]) {
                        if heap_like(v, r)
                            && let Some(vt) = mem::read::<usize>(v)
                            && let Some(class) = self.map_vtables.get(&vt)
                        {
                            self.globals.push((start + off + i, class.clone()));
                        }
                    }
                }
                off += n;
            }
        }
        log(format!("global scan took {} ms, {} hit(s)", started.elapsed().as_millis(), self.globals.len()));
        for (g, class) in &self.globals {
            log(format!("global base+{:#x} -> {class}", g - r.module_base));
        }
    }

    /// Breadth-first walk from the roots; records world-map objects found.
    fn walk(&mut self, r: &Resolved) {
        let mut queue: VecDeque<(usize, usize, String)> = VecDeque::new();
        for (g, class) in &self.globals {
            if let Some(obj) = mem::read_ptr(*g) {
                queue.push_back((obj, 0, format!("[base+{:#x}]{class}", g - r.module_base)));
            }
        }
        if let Some(obj) = r.menu_man_global.and_then(mem::read_ptr) {
            queue.push_back((obj, 0, "[CSMenuManImp]".to_owned()));
        }
        let mut seen: HashSet<usize> = HashSet::new();
        let mut buf = vec![0u8; NODE_BYTES];
        while let Some((obj, depth, path)) = queue.pop_front() {
            if seen.len() >= MAX_NODES || !seen.insert(obj) || !mem::read_into(obj, &mut buf) {
                continue;
            }
            for (off, v) in qwords(&buf) {
                if !heap_like(v, r) || seen.contains(&v) {
                    continue;
                }
                let vt = mem::read::<usize>(v);
                let class = vt.and_then(|vt| self.map_vtables.get(&vt)).cloned();
                let child_path = match &class {
                    Some(c) => format!("{path}+{off:#x} -> {c}"),
                    None => format!("{path}+{off:#x}"),
                };
                if let Some(c) = &class {
                    if self.paths_logged.insert(child_path.clone()) {
                        log(format!("found {c} at {v:#x} via {child_path}"));
                    }
                    self.watched.entry(v).or_insert_with(|| Watched { class: c.clone(), path: child_path.clone(), prev: Vec::new() });
                }
                if depth + 1 < MAX_DEPTH || class.is_some() {
                    queue.push_back((v, depth + 1, child_path));
                }
            }
        }
        // Forget objects that were freed or reused.
        let vts = &self.map_vtables;
        self.watched.retain(|&addr, w| mem::read::<usize>(addr).and_then(|vt| vts.get(&vt)).is_some_and(|c| *c == w.class));
    }

    /// Log float fields of watched objects that changed since last time.
    fn watch(&mut self) {
        let mut buf = vec![0u8; WATCH_BYTES];
        for (&addr, w) in self.watched.iter_mut() {
            if !mem::read_into(addr, &mut buf) {
                continue;
            }
            if w.prev.len() == buf.len() {
                let mut changes = Vec::new();
                for i in (0..buf.len()).step_by(4) {
                    let old = f32::from_le_bytes(w.prev[i..i + 4].try_into().unwrap());
                    let new = f32::from_le_bytes(buf[i..i + 4].try_into().unwrap());
                    let sane = |f: f32| f.is_finite() && f.abs() < 1.0e6 && (f == 0.0 || f.abs() > 1.0e-6);
                    if sane(old) && sane(new) && (old - new).abs() > 1.0e-4 {
                        changes.push(format!("+{i:#x}: {old:.3} -> {new:.3}"));
                    }
                }
                if !changes.is_empty() {
                    changes.truncate(16);
                    log(format!("{} @{addr:#x} ({}) {}", w.class, w.path, changes.join(", ")));
                }
            }
            w.prev.clone_from(&buf);
        }
    }
}

fn log_player(r: &Resolved) {
    let Some(wcm) = mem::read_ptr(r.world_chr_man_global) else { return };
    let Some(main) = mem::read_ptr(wcm + layout::MAIN_PLAYER) else { return };
    let global = mem::read::<[f32; 3]>(main + layout::GLOBAL_POSITION);
    let map = mem::read::<u32>(main + layout::MAP_ID);
    let physics = mem::read_ptr(main + layout::CHR_MODULES)
        .and_then(|m| mem::read_ptr(m + layout::MODULE_PHYSICS))
        .and_then(|p| mem::read::<[f32; 3]>(p + layout::PHYSICS_POSITION));
    if let (Some(g), Some(m)) = (global, map) {
        let ph = physics.map_or("?".to_owned(), |p| format!("{:.2}, {:.2}, {:.2}", p[0], p[1], p[2]));
        log(format!("player map {} global {:.2}, {:.2}, {:.2} physics {ph}", crate::teleport::map_name(m), g[0], g[1], g[2]));
    }
}
