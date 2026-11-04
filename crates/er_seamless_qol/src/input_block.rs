//! Keeps mouse and keyboard input away from the game while the menu is open.
//!
//! The game reads mouse and keyboard through DirectInput 8 device objects
//! (it imports `DirectInput8Create`), which bypass window messages, so
//! hudhook's message filter alone does not stop clicks and camera movement.
//!
//! We hook `IDirectInputDevice8::GetDeviceState` and `GetDeviceData` at their
//! implementation in `dinput8.dll` (found through the vtable of devices we
//! create ourselves; every device of that class shares the code). While input
//! is captured the real call still runs, so the device keeps its state, but
//! the game is handed an idle device: no keys, no buttons, no movement.
//! Only mouse and keyboard devices are silenced. Zeroing a joystick would
//! read as a stick pushed hard to one side, so those pass through unchanged.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use hudhook::mh::{MH_ApplyQueued, MhHook};
use hudhook::windows::Win32::Devices::HumanInterfaceDevice::{DIDEVCAPS, DIDEVICEOBJECTDATA, GUID_SysKeyboard, GUID_SysMouse};
use hudhook::windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use hudhook::windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use hudhook::windows::core::{GUID, HRESULT, PCWSTR, s};

static CAPTURED: AtomicBool = AtomicBool::new(false);
/// Calls seen by the hooks; evidence that the game really uses DirectInput.
static STATE_CALLS: AtomicU64 = AtomicU64::new(0);
static DATA_CALLS: AtomicU64 = AtomicU64::new(0);
/// Calls where input was actually withheld from the game.
static BLOCKED: AtomicU64 = AtomicU64::new(0);

/// Turn blocking on or off. Called by the overlay every frame.
pub fn set_captured(on: bool) {
    CAPTURED.store(on, Ordering::Relaxed);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub state_calls: u64,
    pub data_calls: u64,
    pub blocked: u64,
}

pub fn stats() -> Stats {
    Stats {
        state_calls: STATE_CALLS.load(Ordering::Relaxed),
        data_calls: DATA_CALLS.load(Ordering::Relaxed),
        blocked: BLOCKED.load(Ordering::Relaxed),
    }
}

const IID_IDIRECTINPUT8W: GUID = GUID::from_u128(0xbf798031_483a_4da2_aa99_5d64ed369700);
const IID_IDIRECTINPUT8A: GUID = GUID::from_u128(0xbf798030_483a_4da2_aa99_5d64ed369700);
const DIRECTINPUT_VERSION: u32 = 0x0800;
const DI8DEVTYPE_MOUSE: u32 = 0x12;
const DI8DEVTYPE_KEYBOARD: u32 = 0x13;

// Vtable slots (IUnknown takes 0..=2).
const VT_RELEASE: usize = 2;
const VT_DI_CREATE_DEVICE: usize = 3;
const VT_DEV_GET_CAPABILITIES: usize = 3;
const VT_DEV_GET_DEVICE_STATE: usize = 9;
const VT_DEV_GET_DEVICE_DATA: usize = 10;

type DirectInput8CreateFn = unsafe extern "system" fn(*mut c_void, u32, *const GUID, *mut *mut c_void, *mut c_void) -> HRESULT;
type CreateDeviceFn = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void, *mut c_void) -> HRESULT;
type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
type GetCapabilitiesFn = unsafe extern "system" fn(*mut c_void, *mut DIDEVCAPS) -> HRESULT;
type GetDeviceStateFn = unsafe extern "system" fn(*mut c_void, u32, *mut c_void) -> HRESULT;
type GetDeviceDataFn = unsafe extern "system" fn(*mut c_void, u32, *mut DIDEVICEOBJECTDATA, *mut u32, u32) -> HRESULT;

/// Read slot `index` of the vtable of COM object `obj`.
///
/// # Safety
/// `obj` must be a live COM object whose vtable has more than `index` slots.
unsafe fn vtable_slot(obj: *mut c_void, index: usize) -> usize {
    unsafe { *(*(obj as *const *const usize)).add(index) }
}

/// Whether `device` is a mouse or keyboard, asked through its own
/// `GetCapabilities` (no strings involved, so identical for A and W devices).
///
/// # Safety
/// `device` must be a live `IDirectInputDevice8` object.
unsafe fn is_mouse_or_keyboard(device: *mut c_void) -> bool {
    let mut caps = DIDEVCAPS { dwSize: size_of::<DIDEVCAPS>() as u32, ..Default::default() };
    // SAFETY: caller guarantees a live device; slot 3 is GetCapabilities.
    let hr = unsafe {
        let f: GetCapabilitiesFn = std::mem::transmute(vtable_slot(device, VT_DEV_GET_CAPABILITIES));
        f(device, &mut caps)
    };
    hr.is_ok() && matches!(caps.dwDevType & 0xFF, DI8DEVTYPE_MOUSE | DI8DEVTYPE_KEYBOARD)
}

// One detour per hooked target, each with its own trampoline. dinput8.dll
// normally shares one implementation between mouse/keyboard and A/W devices,
// so a single slot is usually used; four leave room for variants.
const SLOTS: usize = 4;
static STATE_TRAMPOLINES: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];
static DATA_TRAMPOLINES: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];

/// # Safety
/// Only called from a detour installed over `GetDeviceState`.
unsafe fn state_detour(slot: usize, device: *mut c_void, size: u32, data: *mut c_void) -> HRESULT {
    STATE_CALLS.fetch_add(1, Ordering::Relaxed);
    // SAFETY: the trampoline was stored before the hook was enabled.
    let hr = unsafe {
        let original: GetDeviceStateFn = std::mem::transmute(STATE_TRAMPOLINES[slot].load(Ordering::Acquire));
        original(device, size, data)
    };
    // SAFETY: on success the game's buffer holds `size` bytes; device is live.
    if CAPTURED.load(Ordering::Relaxed) && hr.is_ok() && !data.is_null() && unsafe { is_mouse_or_keyboard(device) } {
        unsafe { std::ptr::write_bytes(data.cast::<u8>(), 0, size as usize) };
        BLOCKED.fetch_add(1, Ordering::Relaxed);
    }
    hr
}

/// # Safety
/// Only called from a detour installed over `GetDeviceData`.
unsafe fn data_detour(
    slot: usize,
    device: *mut c_void,
    object_size: u32,
    events: *mut DIDEVICEOBJECTDATA,
    count: *mut u32,
    flags: u32,
) -> HRESULT {
    DATA_CALLS.fetch_add(1, Ordering::Relaxed);
    // SAFETY: the trampoline was stored before the hook was enabled.
    let hr = unsafe {
        let original: GetDeviceDataFn = std::mem::transmute(DATA_TRAMPOLINES[slot].load(Ordering::Acquire));
        original(device, object_size, events, count, flags)
    };
    // The real call consumed the buffered events; report none to the game.
    // SAFETY: `count` is the game's in/out counter; device is live.
    if CAPTURED.load(Ordering::Relaxed) && hr.is_ok() && !count.is_null() && unsafe { is_mouse_or_keyboard(device) } {
        unsafe { *count = 0 };
        BLOCKED.fetch_add(1, Ordering::Relaxed);
    }
    hr
}

macro_rules! detours {
    ($($i:literal => $state:ident, $data:ident;)*) => {
        $(
            unsafe extern "system" fn $state(d: *mut c_void, size: u32, data: *mut c_void) -> HRESULT {
                unsafe { state_detour($i, d, size, data) }
            }
            unsafe extern "system" fn $data(d: *mut c_void, os: u32, ev: *mut DIDEVICEOBJECTDATA, n: *mut u32, f: u32) -> HRESULT {
                unsafe { data_detour($i, d, os, ev, n, f) }
            }
        )*
        const STATE_DETOURS: [GetDeviceStateFn; SLOTS] = [$($state),*];
        const DATA_DETOURS: [GetDeviceDataFn; SLOTS] = [$($data),*];
    };
}

detours! {
    0 => state0, data0;
    1 => state1, data1;
    2 => state2, data2;
    3 => state3, data3;
}

/// Addresses of the `GetDeviceState` / `GetDeviceData` implementations used
/// by mouse and keyboard devices (A and W interfaces), deduplicated.
fn find_targets() -> Result<(Vec<usize>, Vec<usize>), String> {
    let mut sys = [0u16; 512];
    // SAFETY: buffer valid for its length.
    let len = unsafe { GetSystemDirectoryW(Some(&mut sys)) } as usize;
    if len == 0 || len >= sys.len() {
        return Err("GetSystemDirectoryW failed".into());
    }
    let path: Vec<u16> = sys[..len].iter().copied().chain("\\dinput8.dll".encode_utf16()).chain([0]).collect();
    // SAFETY: NUL-terminated wide path; export name is a static C string.
    let create: DirectInput8CreateFn = unsafe {
        let module = LoadLibraryW(PCWSTR(path.as_ptr())).map_err(|e| format!("cannot load System32 dinput8.dll: {e}"))?;
        let f = GetProcAddress(module, s!("DirectInput8Create")).ok_or("dinput8.dll has no DirectInput8Create")?;
        std::mem::transmute(f)
    };
    // SAFETY: null module name gives the process executable.
    let hinst = unsafe { GetModuleHandleW(PCWSTR::null()) }.map_err(|e| format!("GetModuleHandleW: {e}"))?;

    let (mut states, mut datas) = (Vec::new(), Vec::new());
    for iid in [IID_IDIRECTINPUT8W, IID_IDIRECTINPUT8A] {
        let mut di: *mut c_void = std::ptr::null_mut();
        // SAFETY: documented DirectInput8Create arguments.
        let hr = unsafe { create(hinst.0, DIRECTINPUT_VERSION, &iid, &mut di, std::ptr::null_mut()) };
        if hr.is_err() || di.is_null() {
            continue;
        }
        for guid in [GUID_SysMouse, GUID_SysKeyboard] {
            let mut dev: *mut c_void = std::ptr::null_mut();
            // SAFETY: `di` is a live IDirectInput8; slot 3 is CreateDevice.
            let hr = unsafe {
                let f: CreateDeviceFn = std::mem::transmute(vtable_slot(di, VT_DI_CREATE_DEVICE));
                f(di, &guid, &mut dev, std::ptr::null_mut())
            };
            if hr.is_err() || dev.is_null() {
                continue;
            }
            // SAFETY: `dev` is a live device; then released exactly once.
            unsafe {
                let state = vtable_slot(dev, VT_DEV_GET_DEVICE_STATE);
                let data = vtable_slot(dev, VT_DEV_GET_DEVICE_DATA);
                if !states.contains(&state) {
                    states.push(state);
                }
                if !datas.contains(&data) {
                    datas.push(data);
                }
                let release: ReleaseFn = std::mem::transmute(vtable_slot(dev, VT_RELEASE));
                release(dev);
            }
        }
        // SAFETY: `di` is live and released exactly once.
        unsafe {
            let release: ReleaseFn = std::mem::transmute(vtable_slot(di, VT_RELEASE));
            release(di);
        }
    }
    if states.is_empty() || datas.is_empty() {
        return Err("no DirectInput mouse/keyboard device could be created".into());
    }
    Ok((states, datas))
}

/// Install the hooks. MinHook must already be initialized (hudhook does it
/// when its builder is created). Returns a short description for the log.
pub fn install() -> Result<String, String> {
    let (states, datas) = find_targets()?;
    if states.len() > SLOTS || datas.len() > SLOTS {
        return Err(format!("too many distinct targets ({} state, {} data)", states.len(), datas.len()));
    }
    // SAFETY: targets are function entries inside dinput8.dll; each detour has
    // the target's exact signature and its trampoline is stored before enabling.
    unsafe {
        for (i, &target) in states.iter().enumerate() {
            let hook = MhHook::new(target as *mut c_void, STATE_DETOURS[i] as *mut c_void).map_err(|e| format!("GetDeviceState hook: {e:?}"))?;
            STATE_TRAMPOLINES[i].store(hook.trampoline() as usize, Ordering::Release);
            hook.queue_enable().map_err(|e| format!("GetDeviceState enable: {e:?}"))?;
        }
        for (i, &target) in datas.iter().enumerate() {
            let hook = MhHook::new(target as *mut c_void, DATA_DETOURS[i] as *mut c_void).map_err(|e| format!("GetDeviceData hook: {e:?}"))?;
            DATA_TRAMPOLINES[i].store(hook.trampoline() as usize, Ordering::Release);
            hook.queue_enable().map_err(|e| format!("GetDeviceData enable: {e:?}"))?;
        }
        MH_ApplyQueued().ok_context("MH_ApplyQueued").map_err(|e| format!("{e:?}"))?;
    }
    Ok(format!("{} GetDeviceState and {} GetDeviceData target(s) hooked", states.len(), datas.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Creates a real DirectInput mouse, installs the hooks, and checks that
    /// calls on that device go through the detours and that the device is
    /// recognized as a mouse. Needs no window: an unacquired device still
    /// answers (with DIERR_NOTACQUIRED), which is enough to prove the hook.
    #[test]
    fn hooks_intercept_a_real_mouse_device() {
        // SAFETY: test process; MinHook initialized once here.
        unsafe {
            let status = hudhook::mh::MH_Initialize();
            assert!(matches!(status, hudhook::mh::MH_STATUS::MH_OK | hudhook::mh::MH_STATUS::MH_ERROR_ALREADY_INITIALIZED), "{status:?}");
        }
        let description = install().expect("hooks install");
        assert!(description.contains("hooked"), "{description}");

        // A fresh mouse device, created the same way the game does.
        let (states, _) = find_targets().unwrap();
        assert!(!states.is_empty());
        let mut sys = [0u16; 512];
        let len = unsafe { GetSystemDirectoryW(Some(&mut sys)) } as usize;
        let path: Vec<u16> = sys[..len].iter().copied().chain("\\dinput8.dll".encode_utf16()).chain([0]).collect();
        unsafe {
            let module = LoadLibraryW(PCWSTR(path.as_ptr())).unwrap();
            let create: DirectInput8CreateFn = std::mem::transmute(GetProcAddress(module, s!("DirectInput8Create")).unwrap());
            let hinst = GetModuleHandleW(PCWSTR::null()).unwrap();
            let mut di = std::ptr::null_mut();
            assert!(create(hinst.0, DIRECTINPUT_VERSION, &IID_IDIRECTINPUT8W, &mut di, std::ptr::null_mut()).is_ok());
            let mut dev = std::ptr::null_mut();
            let cd: CreateDeviceFn = std::mem::transmute(vtable_slot(di, VT_DI_CREATE_DEVICE));
            assert!(cd(di, &GUID_SysMouse, &mut dev, std::ptr::null_mut()).is_ok());

            assert!(is_mouse_or_keyboard(dev), "GetCapabilities must report a mouse");

            let before = stats();
            let mut buf = [0u8; 16];
            let gds: GetDeviceStateFn = std::mem::transmute(vtable_slot(dev, VT_DEV_GET_DEVICE_STATE));
            let _ = gds(dev, buf.len() as u32, buf.as_mut_ptr().cast());
            let mut n = 0u32;
            let gdd: GetDeviceDataFn = std::mem::transmute(vtable_slot(dev, VT_DEV_GET_DEVICE_DATA));
            let _ = gdd(dev, size_of::<DIDEVICEOBJECTDATA>() as u32, std::ptr::null_mut(), &mut n, 0);
            let after = stats();
            assert_eq!(after.state_calls, before.state_calls + 1, "GetDeviceState went through the detour");
            assert_eq!(after.data_calls, before.data_calls + 1, "GetDeviceData went through the detour");

            let release: ReleaseFn = std::mem::transmute(vtable_slot(dev, VT_RELEASE));
            release(dev);
            let release: ReleaseFn = std::mem::transmute(vtable_slot(di, VT_RELEASE));
            release(di);
        }
    }
}
