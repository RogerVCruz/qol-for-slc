//! Where the mod keeps its files: always next to its own DLL.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use hudhook::windows::Win32::Foundation::HMODULE;
use hudhook::windows::Win32::System::LibraryLoader::GetModuleFileNameW;

pub const SETTINGS_FILE: &str = "er_seamless_qol.toml";
pub const LOG_FILE: &str = "er_seamless_qol.log";

#[derive(Debug, Clone)]
pub struct Paths {
    /// Full path of our DLL, if Windows could tell us.
    pub dll: Option<PathBuf>,
    pub settings: PathBuf,
    pub log: PathBuf,
    /// Written by the dinput8 loader's updater before the mod loads.
    pub update_status: PathBuf,
}

impl Paths {
    /// Resolve paths from our own module handle. Falls back to the game's
    /// working directory if the DLL path cannot be read.
    pub fn resolve(module: HMODULE) -> Self {
        let dll = module_path(Some(module));
        let dir = dll
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        Self::in_dir(dll, &dir)
    }

    pub fn in_dir(dll: Option<PathBuf>, dir: &Path) -> Self {
        Self { dll, settings: dir.join(SETTINGS_FILE), log: dir.join(LOG_FILE), update_status: dir.join("update_status.txt") }
    }
}

/// Full path of a loaded module. `None` means the process executable.
pub fn module_path(module: Option<HMODULE>) -> Option<PathBuf> {
    let mut buf = vec![0u16; 512];
    loop {
        // SAFETY: the buffer is valid for its whole length; the handle is
        // either ours (kept alive by the loader) or None for the exe.
        let len = unsafe { GetModuleFileNameW(module, &mut buf) } as usize;
        if len == 0 {
            return None;
        }
        if len < buf.len() {
            return Some(PathBuf::from(OsString::from_wide(&buf[..len])));
        }
        // Truncated: retry with a larger buffer, up to the NT path limit.
        if buf.len() >= 32 * 1024 {
            return None;
        }
        buf.resize(buf.len() * 2, 0);
    }
}
