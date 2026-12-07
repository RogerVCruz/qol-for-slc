//! Frees the mouse cursor while the menu is open.
//!
//! In gameplay the game confines the cursor (`ClipCursor`) and puts it back
//! in place (`SetCursorPos`), both imported from user32. ImGui's cursor
//! follows the system cursor, so it cannot move over the menu. The game's own
//! menu (Esc) releases the cursor, which is why Esc then F8 worked.
//!
//! We hook both functions. While the menu is open, `SetCursorPos` calls from
//! the game are dropped and `ClipCursor` calls turn into "no clip". The game's
//! last requested clip is remembered and restored when the menu closes, so
//! gameplay gets back exactly the confinement it asked for.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use hudhook::mh::{MH_ApplyQueued, MhHook};
use hudhook::windows::Win32::Foundation::RECT;
use hudhook::windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use hudhook::windows::core::{s, w};

type SetCursorPosFn = unsafe extern "system" fn(i32, i32) -> i32;
type ClipCursorFn = unsafe extern "system" fn(*const RECT) -> i32;

static FREED: AtomicBool = AtomicBool::new(false);
static SET_POS_TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);
static CLIP_TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);
/// The game's last `ClipCursor` request: `None` = never seen, `Some(None)` = no clip.
static GAME_CLIP: Mutex<Option<Option<[i32; 4]>>> = Mutex::new(None);
/// Cursor moves by the game dropped while the menu was open (diagnostics).
static DROPPED_MOVES: AtomicU64 = AtomicU64::new(0);

pub fn dropped_moves() -> u64 {
    DROPPED_MOVES.load(Ordering::Relaxed)
}

fn rect_of(r: *const RECT) -> Option<[i32; 4]> {
    // SAFETY: a non-null pointer from a ClipCursor caller points at a RECT.
    (!r.is_null()).then(|| unsafe { [(*r).left, (*r).top, (*r).right, (*r).bottom] })
}

/// Call the real `ClipCursor`. Does nothing before the hook is installed.
fn real_clip(rect: Option<[i32; 4]>) {
    let t = CLIP_TRAMPOLINE.load(Ordering::Acquire);
    if t == 0 {
        return;
    }
    let r = rect.map(|[left, top, right, bottom]| RECT { left, top, right, bottom });
    // SAFETY: the trampoline calls the original ClipCursor.
    unsafe {
        let f: ClipCursorFn = std::mem::transmute(t);
        f(r.as_ref().map_or(std::ptr::null(), |r| r as *const RECT));
    }
}

unsafe extern "system" fn set_cursor_pos_detour(x: i32, y: i32) -> i32 {
    if FREED.load(Ordering::Relaxed) {
        DROPPED_MOVES.fetch_add(1, Ordering::Relaxed);
        return 1;
    }
    // SAFETY: stored before the hook was enabled.
    unsafe {
        let f: SetCursorPosFn = std::mem::transmute(SET_POS_TRAMPOLINE.load(Ordering::Acquire));
        f(x, y)
    }
}

unsafe extern "system" fn clip_cursor_detour(rect: *const RECT) -> i32 {
    let wanted = rect_of(rect);
    if let Ok(mut g) = GAME_CLIP.lock() {
        *g = Some(wanted);
    }
    // SAFETY: stored before the hook was enabled.
    unsafe {
        let f: ClipCursorFn = std::mem::transmute(CLIP_TRAMPOLINE.load(Ordering::Acquire));
        if FREED.load(Ordering::Relaxed) { f(std::ptr::null()) } else { f(rect) }
    }
}

/// Free the cursor (menu open) or give the game back its confinement.
/// Called every frame; acts only on changes.
pub fn set_freed(on: bool) {
    if FREED.swap(on, Ordering::Relaxed) == on {
        return;
    }
    if on {
        real_clip(None);
    } else if let Some(Some(rect)) = GAME_CLIP.lock().ok().and_then(|g| *g) {
        real_clip(Some(rect));
    }
}

/// Hook `SetCursorPos` and `ClipCursor`. MinHook must already be initialized.
pub fn install() -> Result<String, String> {
    // SAFETY: user32 is loaded in every GUI process; the export names are static.
    let (set_pos, clip) = unsafe {
        let user32 = LoadLibraryW(w!("user32.dll")).map_err(|e| format!("user32: {e}"))?;
        let set_pos = GetProcAddress(user32, s!("SetCursorPos")).ok_or("no SetCursorPos")?;
        let clip = GetProcAddress(user32, s!("ClipCursor")).ok_or("no ClipCursor")?;
        (set_pos as *mut c_void, clip as *mut c_void)
    };
    // SAFETY: both targets are user32 exports with exactly these signatures;
    // trampolines are stored before the hooks are enabled.
    unsafe {
        let h = MhHook::new(set_pos, set_cursor_pos_detour as *mut c_void).map_err(|e| format!("SetCursorPos hook: {e:?}"))?;
        SET_POS_TRAMPOLINE.store(h.trampoline() as usize, Ordering::Release);
        h.queue_enable().map_err(|e| format!("SetCursorPos enable: {e:?}"))?;
        let h = MhHook::new(clip, clip_cursor_detour as *mut c_void).map_err(|e| format!("ClipCursor hook: {e:?}"))?;
        CLIP_TRAMPOLINE.store(h.trampoline() as usize, Ordering::Release);
        h.queue_enable().map_err(|e| format!("ClipCursor enable: {e:?}"))?;
        MH_ApplyQueued().ok_context("MH_ApplyQueued").map_err(|e| format!("{e:?}"))?;
    }
    Ok("SetCursorPos and ClipCursor hooked".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hudhook::windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};
    use hudhook::windows::Win32::Foundation::POINT;

    /// Installs the hooks in the test process and checks that, while freed,
    /// a `SetCursorPos` call does not move the cursor, and that it does again
    /// once released. Skipped where there is no interactive desktop.
    #[test]
    fn freed_cursor_ignores_set_cursor_pos() {
        // SAFETY: test process; MinHook initialized once here.
        unsafe {
            let status = hudhook::mh::MH_Initialize();
            assert!(matches!(status, hudhook::mh::MH_STATUS::MH_OK | hudhook::mh::MH_STATUS::MH_ERROR_ALREADY_INITIALIZED), "{status:?}");
        }
        install().expect("hooks install");
        let mut start = POINT::default();
        // SAFETY: plain user32 calls on this thread.
        if unsafe { GetCursorPos(&mut start) }.is_err() {
            return; // no desktop (service session)
        }
        set_freed(true);
        let before = dropped_moves();
        // SAFETY: plain user32 call; goes through the detour.
        let _ = unsafe { SetCursorPos(start.x + 37, start.y + 23) };
        let mut now = POINT::default();
        let _ = unsafe { GetCursorPos(&mut now) };
        assert_eq!(dropped_moves(), before + 1, "the call went through the detour");
        assert_eq!((now.x, now.y), (start.x, start.y), "a freed cursor is not moved by SetCursorPos");
        set_freed(false);
        let _ = unsafe { SetCursorPos(start.x, start.y) };
        assert_eq!(dropped_moves(), before + 1, "released: calls pass through");
    }
}
