//! The game's world map: where it places you and your friends, and (while
//! the map screen is open) how map coordinates land on the screen.
//!
//! Map coordinates are the 2D space the world map is drawn in (1 unit = 1 m,
//! y grows to the south). For the Lands Between open world (m60):
//! `map_x = tile_x * 256 + x - 7040`, `map_y = 16512 - (tile_z * 256 + z)`
//! (verified in game on tiles m60_44_35 and m60_42_55). The game converts
//! dungeons, caves and the underground to this space itself
//! (WorldMapLegacyConvParam), so every position read here is already in it.
//!
//! Layout on exe 2.4.0.0 (see docs/re-ledger.md, "World map"):
//! - `WorldMapViewModel` = `[CSMenuManImp + 0x80] + 0x250` (runtime).
//!   `+0x18` local block position (x, y, z), `+0x28` local map position (x, y),
//!   `+0x78` a `WorldMapRemotePlayerDataList` (ctor `0x8855e6`):
//!   its vector of 0x60-byte `WorldMapRemotePlayerData` runs from `+0x88` to
//!   `+0x90` (file-scan of the list's methods), `+0xb8` zoom step (u8).
//! - `WorldMapRemotePlayerData` (ctor `0x87c5b0`): `+0x10` map position (x, y),
//!   `+0x0c` shown on the map page being viewed (u8, set by vtable slot 3 and
//!   read by slot 1, which hands the pin to the map UI), `+0x59` in use (u8),
//!   `+0x5c` map page code (i32, -1 = none; slot 3 compares it by tens).
//!   The view model pre-fills one entry per player slot (ctor loop at
//!   `0x88594f`), so unused entries exist and hold stale positions.

use super::{Resolved, mem};

pub const VIEW_MODEL_PATH: [usize; 2] = [0x80, 0x250];
pub const LOCAL_MAP_POS: usize = 0x28;
pub const REMOTE_BEGIN: usize = 0x88;
pub const REMOTE_END: usize = 0x90;
pub const REMOTE_SIZE: usize = 0x60;
pub const REMOTE_POS: usize = 0x10;
pub const REMOTE_SHOWN: usize = 0x0c;
pub const REMOTE_IN_USE: usize = 0x59;
pub const REMOTE_PAGE: usize = 0x5c;
pub const ZOOM_STEP: usize = 0xb8;
/// More remote entries than this means the vector was misread.
const MAX_REMOTES: usize = 16;

/// Open-world grid -> map coordinates (Lands Between).
pub const MAP_X_OFFSET: f32 = -7040.0;
pub const MAP_Y_OFFSET: f32 = 16512.0;

/// Map position of a point on the m60 open-world grid (tile * 256 + block position).
pub fn map_from_grid(x: f32, z: f32) -> [f32; 2] {
    [x + MAP_X_OFFSET, MAP_Y_OFFSET - z]
}

/// Inverse of [`map_from_grid`]: (grid x, grid z).
pub fn grid_from_map(m: [f32; 2]) -> [f32; 2] {
    [m[0] - MAP_X_OFFSET, MAP_Y_OFFSET - m[1]]
}

/// How map coordinates land on the screen while the world map is open.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapView {
    /// Map coordinates shown at `screen_center`.
    pub center: [f32; 2],
    /// Screen pixels per map unit.
    pub px_per_unit: f32,
    pub screen_center: [f32; 2],
    /// Screen rectangle the map is drawn in.
    pub clip_min: [f32; 2],
    pub clip_max: [f32; 2],
}

impl MapView {
    pub fn to_screen(self, m: [f32; 2]) -> [f32; 2] {
        [
            self.screen_center[0] + (m[0] - self.center[0]) * self.px_per_unit,
            self.screen_center[1] + (m[1] - self.center[1]) * self.px_per_unit,
        ]
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorldMap {
    /// You, in map coordinates.
    pub local: Option<[f32; 2]>,
    /// Other players the game places on the world map, in map coordinates.
    pub remotes: Vec<[f32; 2]>,
    /// Per entry of `remotes`: (map page code, shown on the page being viewed).
    pub remote_pages: Vec<(i32, bool)>,
    pub zoom_step: Option<u8>,
}

fn finite2(v: [f32; 2]) -> Option<[f32; 2]> {
    (v.iter().all(|c| c.is_finite() && c.abs() < 100_000.0)).then_some(v)
}

/// The world map view model, type-checked.
pub fn view_model(r: &Resolved) -> Option<usize> {
    let menu = r.menu_man_global.and_then(mem::read_ptr)?;
    let vm = mem::read_ptr(mem::read_ptr(menu + VIEW_MODEL_PATH[0])? + VIEW_MODEL_PATH[1])?;
    let vt = r.vtable("WorldMapViewModel@CS")?;
    mem::has_vtable(vm, vt).then_some(vm)
}

/// `[CSMenuManImp + 0x80]` (`CSPopupMenu`) `+ 0x10`: the open dialog.
pub const POPUP_MENU: usize = 0x80;
pub const POPUP_DIALOG: usize = 0x10;
/// `WorldMapCursorControl` embedded in `WorldMapDialog` (runtime, 2.4.0).
pub const CURSOR_CONTROL_GUESS: usize = 0x2db0;
pub const CURSOR_CONTROL_WINDOW: (usize, usize) = (0x1000, 0x6000);
/// `WorldMapCursorControl + 0xfc`: map position at the screen center.
pub const CURSOR_CENTER: usize = 0xfc;
/// 16 bytes before that object's end, `cursor - 0x1c`: the visible part of
/// the map as (left, top, right, bottom) in map coordinates, for the whole
/// 1920x1080 UI stage (width = 1920 / zoom scale).
pub const VISIBLE_RECT: isize = -0x1c;

/// Offset of the cursor control inside the dialog, remembered once found.
static CURSOR_OFFSET: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The open `WorldMapDialog`, type-checked.
pub fn dialog(r: &Resolved) -> Option<usize> {
    let popup = mem::read_ptr(r.menu_man_global.and_then(mem::read_ptr)? + POPUP_MENU)?;
    let dlg = mem::read_ptr(popup + POPUP_DIALOG)?;
    mem::has_vtable(dlg, r.vtable("WorldMapDialog@CS")?).then_some(dlg)
}

fn cursor_control(r: &Resolved, dlg: usize) -> Option<usize> {
    use std::sync::atomic::Ordering;
    let vt = r.vtable("WorldMapCursorControl@CS")?;
    let known = CURSOR_OFFSET.load(Ordering::Relaxed);
    let candidates = [known, CURSOR_CONTROL_GUESS].into_iter().filter(|&o| o != 0);
    if let Some(off) = candidates.into_iter().find(|&o| mem::has_vtable(dlg + o, vt)) {
        CURSOR_OFFSET.store(off, Ordering::Relaxed);
        return Some(dlg + off);
    }
    let off = (CURSOR_CONTROL_WINDOW.0..CURSOR_CONTROL_WINDOW.1).step_by(8).find(|&o| mem::has_vtable(dlg + o, vt))?;
    tracing::info!("WorldMapDialog cursor control found at +{off:#x}");
    CURSOR_OFFSET.store(off, Ordering::Relaxed);
    Some(dlg + off)
}

/// Turn the visible map rectangle into a view for a display of `display` pixels.
/// Checks that the rectangle is sane and contains the cursor at `center`.
pub fn view_from_rect(rect: [f32; 4], center: [f32; 2], display: [f32; 2]) -> Option<MapView> {
    let [l, t, rr, b] = rect;
    let (w, h) = (rr - l, b - t);
    let ok = rect.iter().all(|v| v.is_finite() && v.abs() < 100_000.0)
        && w > 10.0
        && h > 10.0
        && w < 50_000.0
        && ((w / h) - 16.0 / 9.0).abs() < 0.05
        // The cursor is inside the view. It is at the view's center except
        // when the map is scrolled against its edge (always so when zoomed
        // all the way out), so the center itself is not checked.
        && (l..=rr).contains(&center[0])
        && (t..=b).contains(&center[1])
        && display[0] > 0.0
        && display[1] > 0.0;
    ok.then(|| MapView {
        center: [(l + rr) * 0.5, (t + b) * 0.5],
        px_per_unit: display[0] / w,
        screen_center: [display[0] * 0.5, display[1] * 0.5],
        clip_min: [0.0, 0.0],
        clip_max: display,
    })
}

/// The world map screen's view, while it is open.
pub fn view(r: &Resolved, display: [f32; 2]) -> Option<MapView> {
    let dlg = dialog(r)?;
    let cursor = cursor_control(r, dlg)?;
    let center = mem::read::<[f32; 2]>(cursor + CURSOR_CENTER)?;
    let rect = mem::read::<[f32; 4]>(cursor.checked_add_signed(VISIBLE_RECT)?)?;
    view_from_rect(rect, center, display)
}

pub fn read(r: &Resolved) -> Option<WorldMap> {
    let vm = view_model(r)?;
    let mut out = WorldMap {
        local: mem::read::<[f32; 2]>(vm + LOCAL_MAP_POS).and_then(finite2),
        zoom_step: mem::read::<u8>(vm + ZOOM_STEP).filter(|&z| z < 8),
        ..Default::default()
    };
    let remote_vt = r.vtable("WorldMapRemotePlayerData@CS");
    if let (Some(begin), Some(end), Some(vt)) = (mem::read_ptr(vm + REMOTE_BEGIN), mem::read_ptr(vm + REMOTE_END), remote_vt)
        && end >= begin
        && (end - begin).is_multiple_of(REMOTE_SIZE)
        && (end - begin) / REMOTE_SIZE <= MAX_REMOTES
    {
        for i in 0..(end - begin) / REMOTE_SIZE {
            let e = begin + i * REMOTE_SIZE;
            if mem::has_vtable(e, vt)
                && mem::read::<u8>(e + REMOTE_IN_USE).is_some_and(|b| b != 0)
                && let Some(page) = mem::read::<i32>(e + REMOTE_PAGE).filter(|&p| p >= 0)
                && let Some(p) = mem::read::<[f32; 2]>(e + REMOTE_POS).and_then(finite2)
                && p != [0.0, 0.0]
            {
                out.remotes.push(p);
                out.remote_pages.push((page, mem::read::<u8>(e + REMOTE_SHOWN).is_some_and(|b| b != 0)));
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_matches_the_game_screen() {
        // Read in game (1280x720 window): rect and center after zooming out;
        // the game drew the player (map 3730.6, 2721.0) at about (260, 470).
        let v = view_from_rect([3211.18, 1770.959, 5776.212, 3213.776], [4493.696, 2492.368], [1280.0, 720.0]).unwrap();
        let s = v.to_screen([3730.59, 2720.99]);
        assert!((s[0] - 259.2).abs() < 1.0 && (s[1] - 474.1).abs() < 1.0, "{s:?}");
        // Zoom step 2, before: player drawn at about (469, 359).
        let v = view_from_rect([3417.157, 2480.989, 4270.501, 2960.991], [3843.829, 2720.99], [1280.0, 720.0]).unwrap();
        let s = v.to_screen([3730.59, 2720.99]);
        assert!((s[0] - 470.1).abs() < 1.5 && (s[1] - 360.0).abs() < 1.5, "{s:?}");
        // Zoomed all the way out the view stops at the map's edge and the
        // cursor (the player, 3729.5, 2722.2) is off center; the game drew the
        // player at about (495, 360).
        let v = view_from_rect([-6.061, 5.340, 9654.061, 5439.109], [3729.481, 2722.225], [1280.0, 720.0]).unwrap();
        let s = v.to_screen([3729.481, 2722.225]);
        assert!((s[0] - 495.3).abs() < 1.5 && (s[1] - 360.0).abs() < 1.5, "{s:?}");
        // A rectangle that does not contain the cursor is refused.
        assert!(view_from_rect([0.0, 0.0, 1920.0, 1080.0], [5000.0, 5000.0], [1280.0, 720.0]).is_none());
    }

    #[test]
    fn grid_formula_matches_the_game() {
        // m60_42_55, block (-24.161, _, -48.490): the game showed (3687.839, 2480.490).
        let m = map_from_grid(42.0 * 256.0 - 24.161, 55.0 * 256.0 - 48.490);
        assert!((m[0] - 3687.839).abs() < 0.01 && (m[1] - 2480.49).abs() < 0.01, "{m:?}");
        // m60_44_35: map_x = x + 4224, map_y = 7552 - z (first session's finding).
        let m = map_from_grid(44.0 * 256.0 + 10.0, 35.0 * 256.0 + 20.0);
        assert!((m[0] - 4234.0).abs() < 0.01 && (m[1] - 7532.0).abs() < 0.01, "{m:?}");
        let g = grid_from_map(m);
        assert!((g[0] - (44.0 * 256.0 + 10.0)).abs() < 0.01 && (g[1] - (35.0 * 256.0 + 20.0)).abs() < 0.01);
    }
}
