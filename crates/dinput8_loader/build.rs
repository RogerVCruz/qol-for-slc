// Optional local module: compiled in only when src/version_gate.rs exists.
// It is kept out of the public repository (see .gitignore).
fn main() {
    println!("cargo::rustc-check-cfg=cfg(seamless_gate)");
    println!("cargo::rerun-if-changed=src/version_gate.rs");
    if std::path::Path::new("src/version_gate.rs").exists() {
        println!("cargo::rustc-cfg=seamless_gate");
    }
}
