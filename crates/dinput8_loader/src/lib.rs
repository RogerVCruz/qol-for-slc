//! `dinput8.dll` proxy loader.
//!
//! `eldenring.exe` imports exactly one function from `DINPUT8.dll`:
//! `DirectInput8Create`. Windows looks for that DLL in the game folder before
//! System32, so this file placed next to `eldenring.exe` is loaded instead.
//! It does three things:
//!
//! 1. Forwards `DirectInput8Create` to the real System32 `dinput8.dll`.
//! 2. Checks the project's repository for a newer signed mod build and
//!    installs it ([`update`]).
//! 3. Loads `SeamlessQoL\er_seamless_qol.dll` (relative to this file).
//!
//! Steps 2 and 3 run on a new thread, never under the loader lock. If the mod
//! DLL is missing or fails to load, the game runs normally. Progress goes to
//! `dinput8_loader.log` next to this file (rewritten on every start) and to
//! `OutputDebugString`. No dependencies: only system functions declared here
//! and in [`update`].

mod update;
mod update_key;
#[cfg(seamless_gate)]
mod version_gate;

use std::ffi::{OsString, c_void};
use std::fs::File;
use std::io::Write;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

type Hmodule = *mut c_void;
type Hresult = i32;

const DLL_PROCESS_ATTACH: u32 = 1;
const E_FAIL: Hresult = 0x8000_4005_u32 as i32;
const MAX_PATH_WIDE: usize = 32 * 1024;
/// Folder (next to this DLL) that holds the mod, its settings and its log.
const MOD_DIR: &str = "SeamlessQoL";
const MOD_DLL: &str = "er_seamless_qol.dll";
/// Log file next to this DLL.
const LOG_FILE: &str = "dinput8_loader.log";

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> Hmodule;
    fn GetProcAddress(module: Hmodule, name: *const u8) -> *const c_void;
    fn GetSystemDirectoryW(buf: *mut u16, len: u32) -> u32;
    fn GetModuleFileNameW(module: Hmodule, buf: *mut u16, len: u32) -> u32;
    fn DisableThreadLibraryCalls(module: Hmodule) -> i32;
    fn OutputDebugStringW(text: *const u16);
}

/// Our own module handle, stored at attach time.
static SELF_MODULE: AtomicUsize = AtomicUsize::new(0);
/// Cached address of the real `DirectInput8Create` (0 = not resolved yet).
static REAL_CREATE: AtomicUsize = AtomicUsize::new(0);
/// Open log file (`None` inside when it could not be created).
static LOG: OnceLock<Mutex<Option<File>>> = OnceLock::new();
/// Time the loader thread started, for log timestamps.
static STARTED: OnceLock<Instant> = OnceLock::new();

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn debug(msg: &str) {
    let w = wide(&format!("[dinput8_loader] {msg}\n"));
    // SAFETY: NUL-terminated buffer that outlives the call.
    unsafe { OutputDebugStringW(w.as_ptr()) };
}

/// Creates (or truncates) the log file in `dir`.
fn open_log(dir: &[u16]) {
    let path = PathBuf::from(OsString::from_wide(dir)).join(LOG_FILE);
    let _ = LOG.set(Mutex::new(File::create(path).ok()));
}

/// Writes `msg` to the debugger output and, once opened, to the log file.
fn log(msg: &str) {
    debug(msg);
    let Some(lock) = LOG.get() else { return };
    let Ok(mut file) = lock.lock() else { return };
    if let Some(file) = file.as_mut() {
        let secs = STARTED.get().map_or(0.0, |start| start.elapsed().as_secs_f64());
        let _ = writeln!(file, "[{secs:8.3}s] {msg}");
    }
}

/// Directory that contains `module`, without a trailing separator.
fn module_dir(module: Hmodule) -> Option<Vec<u16>> {
    let mut buf = vec![0u16; MAX_PATH_WIDE];
    // SAFETY: buffer valid for its length.
    let len = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    buf.truncate(len);
    let cut = buf.iter().rposition(|&c| c == u16::from(b'\\') || c == u16::from(b'/'))?;
    buf.truncate(cut);
    Some(buf)
}

fn join(dir: &[u16], tail: &str) -> Vec<u16> {
    let mut path = dir.to_vec();
    path.push(u16::from(b'\\'));
    path.extend(tail.encode_utf16());
    path.push(0);
    path
}

/// Body of the loader thread.
fn startup() {
    let _ = STARTED.set(Instant::now());
    let module = SELF_MODULE.load(Ordering::Acquire) as Hmodule;
    let Some(dir) = module_dir(module) else {
        debug("cannot resolve own path; nothing loaded");
        return;
    };
    open_log(&dir);
    log(&format!("dinput8_loader {} started", env!("CARGO_PKG_VERSION")));
    #[cfg(seamless_gate)]
    version_gate::install(&dir);
    let mod_dir = PathBuf::from(OsString::from_wide(&dir)).join(MOD_DIR);
    let outcome = update::run(&mod_dir);
    log(&format!("update: {}", outcome.describe()));
    load_mod(&dir);
}

fn load_mod(dir: &[u16]) {
    let path = join(dir, &format!("{MOD_DIR}\\{MOD_DLL}"));
    // SAFETY: NUL-terminated wide path.
    let handle = unsafe { LoadLibraryW(path.as_ptr()) };
    let shown = String::from_utf16_lossy(&path[..path.len() - 1]);
    if handle.is_null() {
        log(&format!("mod not loaded (missing or failed): {shown}"));
    } else {
        log(&format!("mod loaded: {shown}"));
    }
}

/// Resolve System32\dinput8.dll!DirectInput8Create once.
fn real_create() -> usize {
    let cached = REAL_CREATE.load(Ordering::Acquire);
    if cached != 0 {
        return cached;
    }
    let mut sys = vec![0u16; MAX_PATH_WIDE];
    // SAFETY: buffer valid for its length.
    let len = unsafe { GetSystemDirectoryW(sys.as_mut_ptr(), sys.len() as u32) } as usize;
    if len == 0 || len >= sys.len() {
        debug("GetSystemDirectoryW failed");
        return 0;
    }
    sys.truncate(len);
    let path = join(&sys, "dinput8.dll");
    // SAFETY: NUL-terminated wide path; name is a NUL-terminated ASCII string.
    let addr = unsafe {
        let real = LoadLibraryW(path.as_ptr());
        if real.is_null() {
            debug("could not load System32 dinput8.dll");
            return 0;
        }
        GetProcAddress(real, c"DirectInput8Create".as_ptr().cast()) as usize
    };
    if addr == 0 {
        debug("System32 dinput8.dll has no DirectInput8Create");
    }
    REAL_CREATE.store(addr, Ordering::Release);
    addr
}

type DirectInput8CreateFn = unsafe extern "system" fn(Hmodule, u32, *const c_void, *mut *mut c_void, *mut c_void) -> Hresult;

/// Forwarded to the real DirectInput. Signature matches the Windows SDK.
///
/// # Safety
/// Called by the game with the documented DirectInput arguments.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectInput8Create(
    hinst: Hmodule,
    version: u32,
    riid: *const c_void,
    out: *mut *mut c_void,
    outer: *mut c_void,
) -> Hresult {
    let addr = real_create();
    if addr == 0 {
        return E_FAIL;
    }
    // SAFETY: `addr` is the real export with this exact signature.
    unsafe {
        let f: DirectInput8CreateFn = std::mem::transmute(addr);
        f(hinst, version, riid, out, outer)
    }
}

/// # Safety
/// Called by the Windows loader only.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllMain(module: Hmodule, reason: u32, _reserved: *mut c_void) -> i32 {
    if reason == DLL_PROCESS_ATTACH {
        SELF_MODULE.store(module as usize, Ordering::Release);
        // SAFETY: our own handle.
        unsafe { DisableThreadLibraryCalls(module) };
        // The new thread starts after the loader lock is released.
        let _ = std::thread::Builder::new().name("dinput8_loader".into()).spawn(startup);
    }
    1
}
