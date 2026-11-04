//! File logging. Everything that uses `tracing`, including hudhook itself,
//! ends up in `er_seamless_qol.log` next to the DLL.

use std::fs::File;
use std::path::Path;
use std::sync::Mutex;

use tracing::level_filters::LevelFilter;

/// Start logging to `path`, truncating the previous session's log.
pub fn init(path: &Path) -> Result<(), String> {
    let file = File::create(path).map_err(|e| format!("cannot create {}: {e}", path.display()))?;
    tracing_subscriber::fmt()
        .with_writer(Mutex::new(file))
        .with_ansi(false)
        .with_max_level(LevelFilter::INFO)
        .try_init()
        .map_err(|e| format!("cannot install logger: {e}"))
}

/// Log panics (message, location, backtrace) before unwinding continues.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!("panic: {info}\n{backtrace}");
    }));
}
