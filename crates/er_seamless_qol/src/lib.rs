//! Seamless Co-op QoL: an ImGui overlay DLL for Elden Ring Seamless Co-op.
//!
//! Load order: `DllMain` only spawns a thread (it runs under the loader
//! lock). That thread sets up logging and settings, then installs hudhook's
//! DX12 hooks. The overlay itself is in [`ui`].

mod game;
mod graces;
mod guide;
mod cursor_free;
mod input_block;
mod logging;
mod paths;
mod settings;
mod teleport;
mod ui;

use std::ffi::c_void;

use hudhook::Hudhook;
use hudhook::hooks::dx12::ImguiDx12Hooks;
use hudhook::windows::Win32::Foundation::{HINSTANCE, HMODULE};
use hudhook::windows::Win32::System::LibraryLoader::DisableThreadLibraryCalls;
use hudhook::windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use hudhook::windows::core::BOOL;
use tracing::{error, info, warn};

use crate::settings::{LoadOutcome, SettingsStore};

const VERSION_MARKER_STR: &str = concat!("ER_QOL_VERSION=", env!("CARGO_PKG_VERSION"), "\0");

/// Read by the dinput8 loader's updater from the DLL file, without loading
/// it, to decide whether a newer version exists. Exported so the linker keeps
/// it (`#[used]` alone is dropped by the MSVC linker).
#[unsafe(no_mangle)]
pub static ER_QOL_VERSION_MARKER: [u8; VERSION_MARKER_STR.len()] = {
    let src = VERSION_MARKER_STR.as_bytes();
    let mut out = [0u8; VERSION_MARKER_STR.len()];
    let mut i = 0;
    while i < src.len() {
        out[i] = src[i];
        i += 1;
    }
    out
};

/// DLL entry point. Keep this minimal: no allocation-heavy work, no waiting.
///
/// # Safety
/// Called by the Windows loader only.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllMain(hmodule: HINSTANCE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        // SAFETY: our own module handle, valid for the duration of the call.
        let _ = unsafe { DisableThreadLibraryCalls(hmodule.into()) };
        let raw = hmodule.0 as usize;
        // Thread creation can fail; never panic across the FFI boundary.
        let _ = std::thread::Builder::new()
            .name("er_seamless_qol init".into())
            .spawn(move || init(HINSTANCE(raw as *mut c_void)));
    }
    BOOL(1)
}

fn init(hmodule: HINSTANCE) {
    let module: HMODULE = hmodule.into();
    let paths = paths::Paths::resolve(module);

    let log_result = logging::init(&paths.log);
    logging::install_panic_hook();
    info!("{} v{} starting", ui::MOD_NAME, ui::VERSION);
    if let Err(e) = log_result {
        // Only visible if some other tracing subscriber is active.
        warn!("file logging unavailable: {e}");
    }
    match paths::module_path(None) {
        Some(exe) => info!("game exe: {}", exe.display()),
        None => warn!("game exe path unknown"),
    }
    match &paths.dll {
        Some(dll) => info!("mod dll: {}", dll.display()),
        None => warn!("mod dll path unknown; using {}", paths.settings.parent().map(|p| p.display().to_string()).unwrap_or_default()),
    }

    let (store, outcome) = SettingsStore::open(paths.settings.clone());
    match outcome {
        LoadOutcome::Loaded { notes } => {
            info!("settings loaded from {}", paths.settings.display());
            for n in notes {
                warn!("settings: {n}");
            }
        },
        LoadOutcome::CreatedDefault => info!("settings file created with defaults: {}", paths.settings.display()),
        LoadOutcome::CreateFailed(e) => warn!("settings file could not be created, using defaults: {e}"),
        LoadOutcome::Unreadable(e) => warn!("settings file could not be read, using defaults and leaving it untouched: {e}"),
    }
    info!("guide: {} sections, {} walkthrough steps", guide::bundled().sections.len(), guide::bundled().walkthrough().len());

    let overlay = ui::Overlay::new(paths, store);
    info!("installing DX12 hooks");
    match Hudhook::builder().with::<ImguiDx12Hooks>(overlay).with_hmodule(hmodule).build().apply() {
        Ok(()) => {
            info!("hooks applied; waiting for the first frame");
            // MinHook is initialized by now (hudhook's builder does it).
            match input_block::install() {
                Ok(what) => info!("input blocking ready: {what}"),
                Err(e) => warn!("input blocking unavailable, clicks in the menu may reach the game: {e}"),
            }
            match cursor_free::install() {
                Ok(what) => info!("cursor release ready: {what}"),
                Err(e) => warn!("cursor release unavailable, the mouse may stay locked in the menu: {e}"),
            }
            // Signatures and RTTI for friend markers; slow, so not on the render thread.
            game::resolve_at_startup();
        },
        Err(e) => {
            error!("could not apply hooks: {e:?}");
            hudhook::eject();
        },
    }
}
