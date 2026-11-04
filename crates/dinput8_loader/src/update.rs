//! Signed auto-update of `SeamlessQoL\er_seamless_qol.dll`.
//!
//! Before the mod is loaded, fetch `update/manifest.txt` from the project's
//! GitHub repository. If it names a newer version, download the DLL, check
//! its size and SHA-256 against the manifest, and check the manifest's ECDSA
//! P-256 signature against the public key built into this loader. Only then
//! replace the installed DLL (the old one is kept as `.bak`).
//!
//! Any failure (no network, timeout, bad signature, ...) leaves the installed
//! DLL as it is. An older or equal version is never installed. Only Windows
//! APIs are used: WinHTTP for HTTPS, CNG (bcrypt) for hashing and signatures.

use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};

use crate::update_key::PUBLIC_KEY_XY;

pub const HOST: &str = "raw.githubusercontent.com";
pub const MANIFEST_PATH: &str = "/RogerVCruz/qol-for-slc/main/update/manifest.txt";
pub const DLL_PATH: &str = "/RogerVCruz/qol-for-slc/main/update/er_seamless_qol.dll";
pub const MOD_FILE: &str = "er_seamless_qol.dll";
/// Marker the mod DLL embeds so its version can be read without loading it.
pub const VERSION_MARKER: &[u8] = b"ER_QOL_VERSION=";
const MAX_DOWNLOAD: usize = 32 * 1024 * 1024;

// ---------------------------------------------------------------- manifest

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub version: String,
    pub file: String,
    pub size: usize,
    pub sha256: [u8; 32],
    pub signature: [u8; 64],
}

impl Manifest {
    /// The exact bytes that are signed. The release script builds the same.
    pub fn signed_message(version: &str, file: &str, size: usize, sha256_hex: &str) -> String {
        format!("qol-for-slc manifest v1\nversion={version}\nfile={file}\nsize={size}\nsha256={sha256_hex}\n")
    }

    pub fn parse(text: &str) -> Result<Manifest, String> {
        let mut fields = std::collections::HashMap::new();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let (k, v) = line.split_once('=').ok_or_else(|| format!("bad manifest line {line:?}"))?;
            fields.insert(k.trim().to_owned(), v.trim().to_owned());
        }
        let get = |k: &str| fields.get(k).cloned().ok_or_else(|| format!("manifest has no {k}"));
        if get("format")? != "1" {
            return Err("unsupported manifest format".into());
        }
        let version = get("version")?;
        parse_version(&version).ok_or("bad version in manifest")?;
        let file = get("file")?;
        if file != MOD_FILE {
            return Err(format!("manifest names an unexpected file {file:?}"));
        }
        let size = get("size")?.parse().map_err(|_| "bad size in manifest")?;
        let sha256 = hex::<32>(&get("sha256")?).ok_or("bad sha256 in manifest")?;
        let signature = hex::<64>(&get("signature")?).ok_or("bad signature in manifest")?;
        Ok(Manifest { version, file, size, sha256, signature })
    }

    /// Check the signature with `public_xy` (X || Y of a P-256 key).
    pub fn verify(&self, public_xy: &[u8; 64]) -> Result<(), String> {
        let message = Self::signed_message(&self.version, &self.file, self.size, &to_hex(&self.sha256));
        let digest = sha256(message.as_bytes())?;
        verify_p256(public_xy, &digest, &self.signature)
    }
}

pub fn hex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let s = s.trim();
    if s.len() != N * 2 {
        return None;
    }
    let mut out = [0u8; N];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `"1.2.3"` -> `(1, 2, 3)`.
pub fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let mut it = v.trim().split('.').map(|p| p.parse::<u32>().ok());
    let r = (it.next()??, it.next()??, it.next()??);
    it.next().is_none().then_some(r)
}

/// Version embedded in a mod DLL's bytes (`ER_QOL_VERSION=x.y.z\0`).
pub fn embedded_version(dll: &[u8]) -> Option<String> {
    let at = dll.windows(VERSION_MARKER.len()).position(|w| w == VERSION_MARKER)? + VERSION_MARKER.len();
    let end = dll[at..].iter().take(32).position(|&b| b == 0)?;
    let v = std::str::from_utf8(&dll[at..at + end]).ok()?;
    parse_version(v).map(|_| v.to_owned())
}

// ------------------------------------------------------------------ bcrypt

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptOpenAlgorithmProvider(alg: *mut *mut c_void, id: *const u16, implementation: *const u16, flags: u32) -> i32;
    fn BCryptCloseAlgorithmProvider(alg: *mut c_void, flags: u32) -> i32;
    fn BCryptHash(alg: *mut c_void, secret: *const u8, secret_len: u32, input: *const u8, input_len: u32, output: *mut u8, output_len: u32) -> i32;
    fn BCryptImportKeyPair(alg: *mut c_void, import_key: *mut c_void, blob_type: *const u16, key: *mut *mut c_void, input: *const u8, input_len: u32, flags: u32) -> i32;
    fn BCryptVerifySignature(key: *mut c_void, padding: *const c_void, hash: *const u8, hash_len: u32, sig: *const u8, sig_len: u32, flags: u32) -> i32;
    fn BCryptDestroyKey(key: *mut c_void) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Alg(*mut c_void);
impl Alg {
    fn open(id: &str) -> Result<Alg, String> {
        let mut h = std::ptr::null_mut();
        // SAFETY: valid out pointer and NUL-terminated id.
        let st = unsafe { BCryptOpenAlgorithmProvider(&mut h, wide(id).as_ptr(), std::ptr::null(), 0) };
        if st != 0 { Err(format!("BCryptOpenAlgorithmProvider({id}) failed: {st:#x}")) } else { Ok(Alg(h)) }
    }
}
impl Drop for Alg {
    fn drop(&mut self) {
        // SAFETY: handle from BCryptOpenAlgorithmProvider.
        unsafe { BCryptCloseAlgorithmProvider(self.0, 0) };
    }
}

pub fn sha256(data: &[u8]) -> Result<[u8; 32], String> {
    let alg = Alg::open("SHA256")?;
    let mut out = [0u8; 32];
    // SAFETY: buffers valid for the lengths passed.
    let st = unsafe { BCryptHash(alg.0, std::ptr::null(), 0, data.as_ptr(), data.len() as u32, out.as_mut_ptr(), 32) };
    if st != 0 { Err(format!("BCryptHash failed: {st:#x}")) } else { Ok(out) }
}

const BCRYPT_ECDSA_PUBLIC_P256_MAGIC: u32 = 0x3153_4345;

fn verify_p256(public_xy: &[u8; 64], digest: &[u8; 32], signature: &[u8; 64]) -> Result<(), String> {
    let alg = Alg::open("ECDSA_P256")?;
    let mut blob = Vec::with_capacity(8 + 64);
    blob.extend_from_slice(&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob.extend_from_slice(&32u32.to_le_bytes());
    blob.extend_from_slice(public_xy);
    let mut key = std::ptr::null_mut();
    // SAFETY: valid algorithm handle, blob and out pointer.
    let st = unsafe { BCryptImportKeyPair(alg.0, std::ptr::null_mut(), wide("ECCPUBLICBLOB").as_ptr(), &mut key, blob.as_ptr(), blob.len() as u32, 0) };
    if st != 0 {
        return Err(format!("public key import failed: {st:#x}"));
    }
    // SAFETY: key handle from the import above; buffers valid.
    let st = unsafe { BCryptVerifySignature(key, std::ptr::null(), digest.as_ptr(), 32, signature.as_ptr(), 64, 0) };
    // SAFETY: destroy the key we imported.
    unsafe { BCryptDestroyKey(key) };
    if st == 0 { Ok(()) } else { Err("signature does not match".into()) }
}

// ----------------------------------------------------------------- winhttp

type Hinternet = *mut c_void;

#[link(name = "winhttp")]
unsafe extern "system" {
    fn WinHttpOpen(agent: *const u16, access_type: u32, proxy: *const u16, bypass: *const u16, flags: u32) -> Hinternet;
    fn WinHttpSetTimeouts(h: Hinternet, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
    fn WinHttpConnect(session: Hinternet, server: *const u16, port: u16, reserved: u32) -> Hinternet;
    fn WinHttpOpenRequest(connect: Hinternet, verb: *const u16, object: *const u16, version: *const u16, referrer: *const u16, accept: *const *const u16, flags: u32) -> Hinternet;
    fn WinHttpSendRequest(req: Hinternet, headers: *const u16, headers_len: u32, optional: *const c_void, optional_len: u32, total_len: u32, context: usize) -> i32;
    fn WinHttpReceiveResponse(req: Hinternet, reserved: *mut c_void) -> i32;
    fn WinHttpQueryHeaders(req: Hinternet, info_level: u32, name: *const u16, buffer: *mut c_void, buffer_len: *mut u32, index: *mut u32) -> i32;
    fn WinHttpReadData(req: Hinternet, buffer: *mut c_void, to_read: u32, read: *mut u32) -> i32;
    fn WinHttpCloseHandle(h: Hinternet) -> i32;
}

const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

struct Handle(Hinternet);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: handle from a WinHttp* call.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// HTTPS GET `https://{host}{path}`; the body if the status is 200.
pub fn https_get(host: &str, path: &str) -> Result<Vec<u8>, String> {
    let agent = wide(concat!("qol-for-slc-updater/", env!("CARGO_PKG_VERSION")));
    // SAFETY (whole block): every pointer is a live NUL-terminated wide string
    // or a valid buffer; every handle is checked before use and closed by Drop.
    unsafe {
        let session = Handle(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0));
        if session.0.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        WinHttpSetTimeouts(session.0, 4000, 4000, 4000, 8000);
        let connect = Handle(WinHttpConnect(session.0, wide(host).as_ptr(), 443, 0));
        if connect.0.is_null() {
            return Err(format!("cannot connect to {host}"));
        }
        let request = Handle(WinHttpOpenRequest(connect.0, wide("GET").as_ptr(), wide(path).as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), WINHTTP_FLAG_SECURE));
        if request.0.is_null() {
            return Err("WinHttpOpenRequest failed".into());
        }
        if WinHttpSendRequest(request.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 0 || WinHttpReceiveResponse(request.0, std::ptr::null_mut()) == 0 {
            return Err(format!("no response from {host} (offline?)"));
        }
        let mut status = 0u32;
        let mut len = 4u32;
        WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, std::ptr::null(), (&mut status as *mut u32).cast(), &mut len, std::ptr::null_mut());
        if status != 200 {
            return Err(format!("HTTP {status} for {path}"));
        }
        let mut body = Vec::new();
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            if WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read) == 0 {
                return Err("download interrupted".into());
            }
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > MAX_DOWNLOAD {
                return Err("download too large".into());
            }
        }
        Ok(body)
    }
}

// ------------------------------------------------------------------ update

/// What happened, for the log and for the mod's Settings tab.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Disabled,
    UpToDate(String),
    Updated { from: String, to: String },
    Failed(String),
}

impl Outcome {
    pub fn describe(&self) -> String {
        match self {
            Outcome::Disabled => "Update check is turned off in Settings.".into(),
            Outcome::UpToDate(v) => format!("Up to date (version {v})."),
            Outcome::Updated { from, to } => format!("Updated from version {from} to {to}."),
            Outcome::Failed(e) => format!("Update check failed, kept the installed version: {e}"),
        }
    }
}

/// Whether the mod's settings file turns the check off
/// (`check_at_startup = false` under `[updates]`).
pub fn disabled_in_settings(settings_toml: &str) -> bool {
    let mut in_updates = false;
    for line in settings_toml.lines().map(str::trim) {
        if line.starts_with('[') {
            in_updates = line == "[updates]";
        } else if in_updates
            && let Some((k, v)) = line.split_once('=')
            && k.trim() == "check_at_startup"
            && v.trim() == "false"
        {
            return true;
        }
    }
    false
}

/// Check and, if a newer signed version exists, install it into `mod_dir`.
pub fn run(mod_dir: &Path) -> Outcome {
    let outcome = run_inner(mod_dir, &|path| https_get(HOST, path), &PUBLIC_KEY_XY);
    let _ = fs::write(mod_dir.join("update_status.txt"), outcome.describe());
    outcome
}

/// Testable core: `fetch` maps a repository path to its bytes.
pub fn run_inner(mod_dir: &Path, fetch: &dyn Fn(&str) -> Result<Vec<u8>, String>, public_xy: &[u8; 64]) -> Outcome {
    if fs::read_to_string(mod_dir.join("er_seamless_qol.toml")).is_ok_and(|t| disabled_in_settings(&t)) {
        return Outcome::Disabled;
    }
    let installed_path = mod_dir.join(MOD_FILE);
    let installed = fs::read(&installed_path).ok().and_then(|b| embedded_version(&b)).unwrap_or_else(|| "0.0.0".to_owned());

    let manifest = match fetch(MANIFEST_PATH).and_then(|b| String::from_utf8(b).map_err(|_| "manifest is not text".into())).and_then(|t| Manifest::parse(&t)) {
        Ok(m) => m,
        Err(e) => return Outcome::Failed(e),
    };
    if let Err(e) = manifest.verify(public_xy) {
        return Outcome::Failed(format!("manifest {e}"));
    }
    if parse_version(&manifest.version) <= parse_version(&installed) {
        return Outcome::UpToDate(installed);
    }

    let dll = match fetch(DLL_PATH) {
        Ok(b) => b,
        Err(e) => return Outcome::Failed(e),
    };
    if dll.len() != manifest.size {
        return Outcome::Failed(format!("download is {} bytes, manifest says {}", dll.len(), manifest.size));
    }
    match sha256(&dll) {
        Ok(h) if h == manifest.sha256 => {},
        Ok(_) => return Outcome::Failed("downloaded file does not match the signed SHA-256".into()),
        Err(e) => return Outcome::Failed(e),
    }
    if embedded_version(&dll).as_deref() != Some(manifest.version.as_str()) {
        return Outcome::Failed("downloaded file reports a different version than the manifest".into());
    }

    let new_path: PathBuf = mod_dir.join(format!("{MOD_FILE}.new"));
    if let Err(e) = fs::write(&new_path, &dll) {
        return Outcome::Failed(format!("cannot write {}: {e}", new_path.display()));
    }
    if installed_path.exists() {
        let _ = fs::copy(&installed_path, mod_dir.join(format!("{MOD_FILE}.bak")));
    }
    match fs::rename(&new_path, &installed_path) {
        Ok(()) => Outcome::Updated { from: installed, to: manifest.version },
        Err(e) => {
            let _ = fs::remove_file(&new_path);
            Outcome::Failed(format!("cannot replace {}: {e}", installed_path.display()))
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Test vector made with a throwaway key (never used for releases) by
    // .NET ECDsaCng.SignData over Manifest::signed_message(...).
    include!("update_test_vector.rs");

    fn temp_dir(name: &str) -> PathBuf {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("qol_update_test_{}_{n}_{name}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn fake_dll(version: &str) -> Vec<u8> {
        let mut b = b"MZ fake dll body ".to_vec();
        b.extend_from_slice(VERSION_MARKER);
        b.extend_from_slice(version.as_bytes());
        b.push(0);
        b.extend_from_slice(b" tail");
        b
    }

    #[test]
    fn versions_and_markers() {
        assert_eq!(parse_version("0.2.10"), Some((0, 2, 10)));
        assert!(parse_version("0.2.10") > parse_version("0.2.9"));
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        assert_eq!(embedded_version(&fake_dll("0.3.1")), Some("0.3.1".into()));
        assert_eq!(embedded_version(b"no marker here"), None);
    }

    #[test]
    fn settings_can_turn_the_check_off() {
        assert!(disabled_in_settings("[general]\nx = 1\n[updates]\ncheck_at_startup = false\n"));
        assert!(!disabled_in_settings("[updates]\ncheck_at_startup = true\n"));
        assert!(!disabled_in_settings("[general]\ncheck_at_startup = false\n"), "only under [updates]");
    }

    #[test]
    fn signature_verifies_and_rejects_tampering() {
        let m = Manifest::parse(TEST_MANIFEST).unwrap();
        assert_eq!(m.verify(&TEST_PUBLIC_XY), Ok(()));
        let mut tampered = m.clone();
        tampered.size += 1;
        assert!(tampered.verify(&TEST_PUBLIC_XY).is_err());
        let mut other_key = TEST_PUBLIC_XY;
        other_key[63] ^= 1;
        assert!(m.verify(&other_key).is_err());
    }

    #[test]
    fn full_update_flow_with_a_signed_test_release() {
        let dir = temp_dir("flow");
        fs::write(dir.join(MOD_FILE), fake_dll("0.1.0")).unwrap();
        let dll = TEST_DLL.to_vec();
        let fetch = |path: &str| -> Result<Vec<u8>, String> {
            match path {
                MANIFEST_PATH => Ok(TEST_MANIFEST.as_bytes().to_vec()),
                DLL_PATH => Ok(dll.clone()),
                _ => Err("404".into()),
            }
        };
        let out = run_inner(&dir, &fetch, &TEST_PUBLIC_XY);
        assert_eq!(out, Outcome::Updated { from: "0.1.0".into(), to: TEST_VERSION.into() });
        assert_eq!(fs::read(dir.join(MOD_FILE)).unwrap(), TEST_DLL);
        assert!(dir.join(format!("{MOD_FILE}.bak")).exists());
        // Second run: nothing to do.
        assert_eq!(run_inner(&dir, &fetch, &TEST_PUBLIC_XY), Outcome::UpToDate(TEST_VERSION.into()));
        fs::remove_dir_all(dir).ok();
    }

    /// The files in update/ (what installed loaders download) must verify
    /// with the real public key built into this loader.
    #[test]
    fn published_update_verifies_with_the_real_key() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../update");
        let (Ok(text), Ok(dll)) = (fs::read_to_string(dir.join("manifest.txt")), fs::read(dir.join(MOD_FILE))) else {
            eprintln!("skipped: no update/ folder");
            return;
        };
        let m = Manifest::parse(&text).expect("published manifest parses");
        assert_eq!(m.verify(&PUBLIC_KEY_XY), Ok(()), "published manifest must be signed with the release key");
        assert_eq!(dll.len(), m.size);
        assert_eq!(sha256(&dll).unwrap(), m.sha256);
        assert_eq!(embedded_version(&dll).as_deref(), Some(m.version.as_str()));
    }

    #[test]
    fn never_downgrades_and_rejects_bad_downloads() {
        let dir = temp_dir("safety");
        fs::write(dir.join(MOD_FILE), fake_dll("9.0.0")).unwrap();
        let fetch = |path: &str| -> Result<Vec<u8>, String> {
            if path == MANIFEST_PATH { Ok(TEST_MANIFEST.as_bytes().to_vec()) } else { Ok(b"corrupted".to_vec()) }
        };
        assert_eq!(run_inner(&dir, &fetch, &TEST_PUBLIC_XY), Outcome::UpToDate("9.0.0".into()));
        fs::write(dir.join(MOD_FILE), fake_dll("0.1.0")).unwrap();
        assert!(matches!(run_inner(&dir, &fetch, &TEST_PUBLIC_XY), Outcome::Failed(_)), "bad download must fail");
        assert_eq!(embedded_version(&fs::read(dir.join(MOD_FILE)).unwrap()), Some("0.1.0".into()), "installed file untouched");
        fs::remove_dir_all(dir).ok();
    }
}
