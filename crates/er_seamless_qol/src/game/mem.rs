//! Fault-tolerant reads of the game's memory.
//!
//! Every read goes through `ReadProcessMemory` on our own process, so a stale
//! or wrong pointer yields `None` instead of crashing the game. That costs a
//! system call per read, which is fine for the few dozen reads per frame the
//! overlay does.

use std::ffi::c_void;
use std::mem::MaybeUninit;

use hudhook::windows::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use hudhook::windows::Win32::System::Threading::GetCurrentProcess;

/// Lowest address we ever dereference (the first 64 KiB are never mapped).
const MIN_ADDRESS: usize = 0x1_0000;

/// Copy `buf.len()` bytes from `addr`. Returns false if any byte is unreadable.
pub fn read_into(addr: usize, buf: &mut [u8]) -> bool {
    if addr < MIN_ADDRESS || addr.checked_add(buf.len()).is_none() {
        return false;
    }
    let mut done = 0usize;
    // SAFETY: the destination buffer is valid for its length; the source is
    // checked by the kernel, which fails the call instead of faulting.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const c_void,
            buf.as_mut_ptr().cast(),
            buf.len(),
            Some(&mut done),
        )
    };
    ok.is_ok() && done == buf.len()
}

/// Read a plain-old-data value. `T` must be valid for any bit pattern
/// (integers, floats and arrays of them).
pub fn read<T: Copy>(addr: usize) -> Option<T> {
    let mut value = MaybeUninit::<T>::uninit();
    // SAFETY: the slice covers exactly the storage of `value`.
    let bytes = unsafe { std::slice::from_raw_parts_mut(value.as_mut_ptr().cast::<u8>(), size_of::<T>()) };
    // SAFETY: fully written on success; callers only use bit-pattern-safe types.
    read_into(addr, bytes).then(|| unsafe { value.assume_init() })
}

/// Read a pointer-sized value, treating null as absent.
pub fn read_ptr(addr: usize) -> Option<usize> {
    read::<usize>(addr).filter(|&p| p >= MIN_ADDRESS)
}

/// Write a plain-old-data value. Fails instead of faulting on a bad address.
/// Used only for the teleport position write.
pub fn write<T: Copy>(addr: usize, value: &T) -> bool {
    if addr < MIN_ADDRESS {
        return false;
    }
    let mut done = 0usize;
    // SAFETY: the source is a live value of `size_of::<T>()` bytes; the
    // destination is checked by the kernel.
    let ok = unsafe {
        WriteProcessMemory(GetCurrentProcess(), addr as *const c_void, (value as *const T).cast(), size_of::<T>(), Some(&mut done))
    };
    ok.is_ok() && done == size_of::<T>()
}

/// Whether the object at `obj` has the vtable `vtable` (an absolute address).
pub fn has_vtable(obj: usize, vtable: usize) -> bool {
    read::<usize>(obj) == Some(vtable)
}
