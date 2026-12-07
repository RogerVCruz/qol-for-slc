//! Persisted settings (`er_seamless_qol.toml` next to the DLL).
//!
//! Rules:
//! - Missing keys take their default (`#[serde(default)]` everywhere).
//! - A missing file is created with defaults.
//! - A file that fails to parse is never overwritten automatically: the
//!   defaults are used, the error is shown in the menu, and only an explicit
//!   Save replaces the file.

use std::fs;
use std::path::{Path, PathBuf};

use hudhook::imgui::Key;
use serde::{Deserialize, Serialize};

pub const DEFAULT_HOTKEY: &str = "F8";

/// Keys the menu hotkey can be bound to, by the name used in the TOML file.
pub const HOTKEYS: &[(&str, Key)] = &[
    ("F1", Key::F1),
    ("F2", Key::F2),
    ("F3", Key::F3),
    ("F4", Key::F4),
    ("F5", Key::F5),
    ("F6", Key::F6),
    ("F7", Key::F7),
    ("F8", Key::F8),
    ("F9", Key::F9),
    ("F10", Key::F10),
    ("F11", Key::F11),
    ("F12", Key::F12),
    ("Insert", Key::Insert),
    ("Delete", Key::Delete),
    ("Home", Key::Home),
    ("End", Key::End),
    ("PageUp", Key::PageUp),
    ("PageDown", Key::PageDown),
];

/// Look a hotkey up by name, ignoring case.
pub fn parse_hotkey(name: &str) -> Option<Key> {
    let name = name.trim();
    HOTKEYS.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|&(_, k)| k)
}

pub const UI_SCALE_RANGE: (f32, f32) = (0.5, 2.0);
pub const MAX_RANGE_M: (f32, f32) = (10.0, 2000.0);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Settings {
    pub general: General,
    pub indicators: Indicators,
    pub party_hud: PartyHud,
    pub teleport: Teleport,
    pub world_map: WorldMapMarkers,
    pub updates: Updates,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldMapMarkers {
    /// Highlight party members on the world map screen.
    pub enabled: bool,
    /// RGBA, each 0.0..=1.0.
    pub color: [f32; 4],
    pub show_names: bool,
    /// Arrows at the edge of the map for friends outside the visible part.
    pub edge_arrows: bool,
    /// Animated ring that grows out of each highlight.
    pub pulse: bool,
    /// Size multiplier of the highlight.
    pub size: f32,
}

impl Default for WorldMapMarkers {
    fn default() -> Self {
        Self { enabled: true, color: [1.0, 0.55, 0.1, 1.0], show_names: true, edge_arrows: true, pulse: true, size: 1.0 }
    }
}

pub const MAP_MARKER_SIZE: (f32, f32) = (0.5, 3.0);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Updates {
    /// Read by the dinput8 loader before the mod loads: `false` skips the
    /// update check. Keep the key name in sync with the loader.
    pub check_at_startup: bool,
}

impl Default for Updates {
    fn default() -> Self {
        Self { check_at_startup: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PartyHud {
    pub enabled: bool,
    /// Include your own character in the list.
    pub show_self: bool,
    pub show_fp: bool,
    pub show_distance: bool,
    pub corner: Corner,
}

impl Default for PartyHud {
    fn default() -> Self {
        Self { enabled: true, show_self: false, show_fp: true, show_distance: true, corner: Corner::TopRight }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Teleport {
    /// Ask "Teleport to X?" before moving.
    pub confirm: bool,
}

impl Default for Teleport {
    fn default() -> Self {
        Self { confirm: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    /// Key that opens and closes the menu (see `HOTKEYS`).
    pub menu_hotkey: String,
    /// Small "loaded" note in a screen corner while the menu is closed.
    pub show_corner_hud: bool,
    pub corner: Corner,
    /// Text size multiplier; 1.0 is 16 px.
    pub ui_scale: f32,
    /// Set once the first-run walkthrough was finished or skipped.
    pub first_run_done: bool,
}

impl Default for General {
    fn default() -> Self {
        Self {
            menu_hotkey: DEFAULT_HOTKEY.to_owned(),
            show_corner_hud: true,
            corner: Corner::TopLeft,
            ui_scale: 1.0,
            first_run_done: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub const ALL: [Corner; 4] = [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight];

    pub fn label(self) -> &'static str {
        match self {
            Corner::TopLeft => "Top left",
            Corner::TopRight => "Top right",
            Corner::BottomLeft => "Bottom left",
            Corner::BottomRight => "Bottom right",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Units {
    #[default]
    Meters,
    Feet,
}

impl Units {
    pub const ALL: [Units; 2] = [Units::Meters, Units::Feet];

    pub fn label(self) -> &'static str {
        match self {
            Units::Meters => "Meters (m)",
            Units::Feet => "Feet (ft)",
        }
    }

    pub fn suffix(self) -> &'static str {
        match self {
            Units::Meters => "m",
            Units::Feet => "ft",
        }
    }

    /// How many of this unit make one meter.
    pub fn per_meter(self) -> f32 {
        match self {
            Units::Meters => 1.0,
            Units::Feet => 3.280_84,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Indicators {
    pub enabled: bool,
    /// RGBA, each 0.0..=1.0.
    pub color: [f32; 4],
    /// Friends further away than this (in meters) get no marker.
    pub max_range_m: f32,
    pub units: Units,
    pub offscreen_arrows: bool,
    pub show_names: bool,
}

impl Default for Indicators {
    fn default() -> Self {
        Self {
            enabled: true,
            color: [0.375, 0.875, 1.0, 1.0],
            max_range_m: 500.0,
            units: Units::Meters,
            offscreen_arrows: true,
            show_names: true,
        }
    }
}

impl Settings {
    /// Clamp and normalize values a hand-edited file could get wrong.
    /// Returns human-readable notes about what was corrected.
    pub fn sanitize(&mut self) -> Vec<String> {
        let mut notes = Vec::new();
        let g = &mut self.general;
        match HOTKEYS.iter().find(|(n, _)| n.eq_ignore_ascii_case(g.menu_hotkey.trim())) {
            Some((canonical, _)) => g.menu_hotkey = (*canonical).to_owned(),
            None => {
                notes.push(format!("unknown menu_hotkey {:?}, using {DEFAULT_HOTKEY}", g.menu_hotkey));
                g.menu_hotkey = DEFAULT_HOTKEY.to_owned();
            },
        }
        g.ui_scale = clamp_finite(g.ui_scale, UI_SCALE_RANGE, 1.0);

        let i = &mut self.indicators;
        i.max_range_m = clamp_finite(i.max_range_m, MAX_RANGE_M, Indicators::default().max_range_m);
        for c in &mut i.color {
            *c = clamp_finite(*c, (0.0, 1.0), 1.0);
        }
        let m = &mut self.world_map;
        m.size = clamp_finite(m.size, MAP_MARKER_SIZE, 1.0);
        for c in &mut m.color {
            *c = clamp_finite(*c, (0.0, 1.0), 1.0);
        }
        notes
    }
}

fn clamp_finite(v: f32, (lo, hi): (f32, f32), fallback: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { fallback }
}

const FILE_HEADER: &str = "# Seamless Co-op QoL settings.\n\
# Change them in game with the menu (F8 by default), or edit this file while the game is closed.\n\
# Delete this file to go back to the defaults.\n\n";

/// Parse settings text. Errors are returned as a readable message.
pub fn parse(text: &str) -> Result<(Settings, Vec<String>), String> {
    let mut s: Settings = toml::from_str(text).map_err(|e| e.to_string())?;
    let notes = s.sanitize();
    Ok((s, notes))
}

pub fn to_toml(s: &Settings) -> Result<String, String> {
    // Not `to_string_pretty`: it splits short arrays (the color) over many lines.
    toml::to_string(s).map(|t| format!("{FILE_HEADER}{t}")).map_err(|e| e.to_string())
}

/// Write via a temporary file and rename, so a crash mid-write cannot leave
/// a half-written settings file.
pub fn write_file(path: &Path, s: &Settings) -> Result<(), String> {
    let text = to_toml(s)?;
    let tmp = path.with_extension("toml.tmp");
    fs::write(&tmp, text).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("cannot replace {}: {e}", path.display()))
}

#[derive(Debug, Clone, PartialEq)]
pub enum LoadOutcome {
    Loaded { notes: Vec<String> },
    CreatedDefault,
    /// The file is missing and could not be created.
    CreateFailed(String),
    /// The file exists but could not be read or parsed. It is left untouched.
    Unreadable(String),
}

/// Settings plus where they live and whether they changed since the last save.
#[derive(Debug)]
pub struct SettingsStore {
    pub current: Settings,
    saved: Settings,
    path: PathBuf,
    /// Set while the file on disk failed to parse; blocks automatic saves.
    pub load_error: Option<String>,
}

impl SettingsStore {
    pub fn open(path: PathBuf) -> (Self, LoadOutcome) {
        let (current, outcome) = load(&path);
        let load_error = match &outcome {
            LoadOutcome::Unreadable(e) => Some(e.clone()),
            _ => None,
        };
        let store = Self { saved: current.clone(), current, path, load_error };
        (store, outcome)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_dirty(&self) -> bool {
        self.current != self.saved
    }

    /// Explicit save from the menu. Replaces the file even if it was broken.
    pub fn save(&mut self) -> Result<(), String> {
        self.current.sanitize();
        write_file(&self.path, &self.current)?;
        self.saved = self.current.clone();
        self.load_error = None;
        Ok(())
    }

    /// Save only if something changed and the file on disk is not a broken
    /// file we must not overwrite. Returns whether a write happened.
    pub fn autosave(&mut self) -> Result<bool, String> {
        if !self.is_dirty() || self.load_error.is_some() {
            return Ok(false);
        }
        self.save().map(|()| true)
    }

    /// Re-read the file, dropping unsaved changes.
    pub fn reload(&mut self) -> LoadOutcome {
        let (current, outcome) = load(&self.path);
        self.load_error = match &outcome {
            LoadOutcome::Unreadable(e) => Some(e.clone()),
            _ => None,
        };
        self.saved = current.clone();
        self.current = current;
        outcome
    }

    /// Defaults in memory; nothing is written until a save. Keeps the
    /// first-run flag so resetting does not replay the walkthrough.
    pub fn reset_to_defaults(&mut self) {
        let first_run_done = self.current.general.first_run_done;
        self.current = Settings::default();
        self.current.general.first_run_done = first_run_done;
    }
}

fn load(path: &Path) -> (Settings, LoadOutcome) {
    match fs::read_to_string(path) {
        Ok(text) => match parse(&text) {
            Ok((s, notes)) => (s, LoadOutcome::Loaded { notes }),
            Err(e) => (Settings::default(), LoadOutcome::Unreadable(e)),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let s = Settings::default();
            match write_file(path, &s) {
                Ok(()) => (s, LoadOutcome::CreatedDefault),
                Err(e) => (s, LoadOutcome::CreateFailed(e)),
            }
        },
        Err(e) => (Settings::default(), LoadOutcome::Unreadable(format!("cannot read {}: {e}", path.display()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty directory under the system temp dir.
    fn temp_dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("er_qol_test_{}_{nanos}_{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_round_trip_through_toml() {
        let s = Settings::default();
        let text = to_toml(&s).unwrap();
        let (parsed, notes) = parse(&text).unwrap();
        assert_eq!(parsed, s);
        assert!(notes.is_empty(), "{notes:?}");
        assert!(text.starts_with("# Seamless Co-op QoL settings."));
    }

    #[test]
    fn floats_stay_short_for_hand_editing() {
        let mut s = Settings::default();
        s.indicators.color = [0.2, 0.7, 0.9, 1.0];
        s.general.ui_scale = 1.3;
        let text = to_toml(&s).unwrap();
        println!("{text}");
        assert!(text.contains("color = [0.2, 0.7, 0.9, 1.0]"), "{text}");
        assert!(text.contains("ui_scale = 1.3\n"), "{text}");
    }

    #[test]
    fn missing_keys_take_defaults() {
        let (s, _) = parse("[general]\nmenu_hotkey = \"f5\"\n").unwrap();
        assert_eq!(s.general.menu_hotkey, "F5", "hotkey name is normalized");
        assert_eq!(s.indicators, Indicators::default());
        assert!(s.general.show_corner_hud);
    }

    #[test]
    fn files_from_before_party_hud_still_load() {
        // The exact shape v0.1.0 files had (no [party_hud] or [teleport]).
        let old = "[general]\nmenu_hotkey = \"F8\"\nshow_corner_hud = true\ncorner = \"top_left\"\nui_scale = 1.0\nfirst_run_done = true\n\n[indicators]\nenabled = true\ncolor = [0.375, 0.875, 1.0, 1.0]\nmax_range_m = 500.0\nunits = \"meters\"\noffscreen_arrows = true\nshow_names = true\n";
        let (s, notes) = parse(old).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert!(s.general.first_run_done);
        assert_eq!(s.party_hud, PartyHud::default());
        assert_eq!(s.party_hud.corner, Corner::TopRight);
        assert!(s.teleport.confirm);
        assert!(s.updates.check_at_startup);
        assert_eq!(s.world_map, WorldMapMarkers::default());
    }

    #[test]
    fn update_switch_is_written_the_way_the_loader_reads_it() {
        let mut s = Settings::default();
        s.updates.check_at_startup = false;
        let text = to_toml(&s).unwrap();
        // The loader looks for exactly this line under [updates].
        let section = text.split("[updates]").nth(1).expect("[updates] section");
        assert!(section.lines().any(|l| l.trim() == "check_at_startup = false"), "{text}");
    }

    #[test]
    fn unknown_hotkey_falls_back_to_f8() {
        let (s, notes) = parse("[general]\nmenu_hotkey = \"F99\"\n").unwrap();
        assert_eq!(s.general.menu_hotkey, DEFAULT_HOTKEY);
        assert_eq!(notes.len(), 1);
        assert_eq!(parse_hotkey(&s.general.menu_hotkey), Some(Key::F8));
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let (s, _) = parse("[general]\nui_scale = 9.0\n[indicators]\nmax_range_m = -5.0\ncolor = [2.0, 0.5, -1.0, 1.0]\n").unwrap();
        assert_eq!(s.general.ui_scale, UI_SCALE_RANGE.1);
        assert_eq!(s.indicators.max_range_m, MAX_RANGE_M.0);
        assert_eq!(s.indicators.color, [1.0, 0.5, 0.0, 1.0]);
    }

    #[test]
    fn units_serialize_as_snake_case() {
        let (s, _) = parse("[indicators]\nunits = \"feet\"\n").unwrap();
        assert_eq!(s.indicators.units, Units::Feet);
        assert!(parse("[indicators]\nunits = \"yards\"\n").is_err());
    }

    #[test]
    fn missing_file_is_created_with_defaults() {
        let dir = temp_dir("missing");
        let path = dir.join(crate::paths::SETTINGS_FILE);
        let (store, outcome) = SettingsStore::open(path.clone());
        assert_eq!(outcome, LoadOutcome::CreatedDefault);
        assert_eq!(store.current, Settings::default());
        assert!(path.exists());
        assert!(!path.with_extension("toml.tmp").exists(), "temp file is renamed away");
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn broken_file_is_not_overwritten_until_explicit_save() {
        let dir = temp_dir("broken");
        let path = dir.join(crate::paths::SETTINGS_FILE);
        let broken = "[general\nmenu_hotkey = \"F8\"\n";
        fs::write(&path, broken).unwrap();

        let (mut store, outcome) = SettingsStore::open(path.clone());
        assert!(matches!(outcome, LoadOutcome::Unreadable(_)));
        assert!(store.load_error.is_some());
        assert_eq!(store.current, Settings::default());

        store.current.general.ui_scale = 1.5;
        assert_eq!(store.autosave(), Ok(false), "autosave must skip a broken file");
        assert_eq!(fs::read_to_string(&path).unwrap(), broken);

        store.save().unwrap();
        assert!(store.load_error.is_none());
        let (reloaded, _) = parse(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(reloaded.general.ui_scale, 1.5);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn autosave_only_writes_when_dirty() {
        let dir = temp_dir("dirty");
        let path = dir.join(crate::paths::SETTINGS_FILE);
        let (mut store, _) = SettingsStore::open(path.clone());
        assert_eq!(store.autosave(), Ok(false));
        store.current.indicators.show_names = false;
        assert!(store.is_dirty());
        assert_eq!(store.autosave(), Ok(true));
        assert!(!store.is_dirty());
        let (s, _) = SettingsStore::open(path);
        assert!(!s.current.indicators.show_names);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn reset_keeps_first_run_flag() {
        let dir = temp_dir("reset");
        let (mut store, _) = SettingsStore::open(dir.join(crate::paths::SETTINGS_FILE));
        store.current.general.first_run_done = true;
        store.current.general.ui_scale = 1.75;
        store.reset_to_defaults();
        assert!(store.current.general.first_run_done);
        assert_eq!(store.current.general.ui_scale, 1.0);
        fs::remove_dir_all(dir).ok();
    }
}
