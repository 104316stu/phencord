use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use super::windows_threads::{record_last_park_attempts, ParkedThreads};
use crate::{HookError, Result};

static PATCH_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
pub(super) fn lock_patch() -> std::sync::MutexGuard<'static, ()> {
    PATCH_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_READWRITE: u32 = 0x04;
const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_RELEASE: u32 = 0x8000;

#[link(name = "kernel32")]
extern "system" {
    fn VirtualProtect(
        lp_address: *mut std::ffi::c_void,
        dw_size: usize,
        fl_new_protect: u32,
        lpfl_old_protect: *mut u32,
    ) -> i32;
    fn VirtualAlloc(
        lp_address: *mut std::ffi::c_void,
        dw_size: usize,
        fl_allocation_type: u32,
        fl_protect: u32,
    ) -> *mut std::ffi::c_void;
    fn VirtualFree(lp_address: *mut std::ffi::c_void, dw_size: usize, dw_free_type: u32) -> i32;
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn FlushInstructionCache(
        h_process: *mut std::ffi::c_void,
        lp_base_address: *const std::ffi::c_void,
        dw_size: usize,
    ) -> i32;
}

pub fn page_size() -> usize {
    4096
}

/// Performs the protection flip, byte copy, protection restore, and icache flush with zero
/// heap allocations or user locks so it is safe to run while sibling threads are suspended.
unsafe fn write_code_locked(target: usize, bytes: &[u8]) -> Result<()> {
    let mut old = 0u32;
    // SAFETY: Caller guarantees `target..target+bytes.len()` is mapped executable memory.
    let ok = unsafe {
        VirtualProtect(
            target as *mut std::ffi::c_void,
            bytes.len(),
            PAGE_EXECUTE_READWRITE,
            &mut old,
        )
    };
    if ok == 0 {
        return Err(HookError::MemoryProtect {
            addr: target,
            code: -1,
        });
    }
    // SAFETY: `target` was just made RWX by `VirtualProtect` and covers `bytes.len()` bytes.
    let restore_ok = unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), target as *mut u8, bytes.len());
        VirtualProtect(target as *mut std::ffi::c_void, bytes.len(), old, &mut old)
    };
    // SAFETY: Caller guarantees `target..target+bytes.len()` is valid mapped code memory.
    unsafe {
        flush_icache(target, bytes.len());
    }
    if restore_ok == 0 {
        return Err(HookError::MemoryProtect {
            addr: target,
            code: -1,
        });
    }
    Ok(())
}

/// Writes `bytes` into executable code memory at `target` and flushes the icache.
///
/// # Safety
/// `target` must point to valid mapped executable memory covering `bytes.len()` bytes.
pub unsafe fn write_code(target: usize, bytes: &[u8]) -> Result<()> {
    let _guard = PATCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // Park all sibling threads and verify none is executing inside `[target, target + bytes.len())`.
    // SAFETY: `target..target+bytes.len()` is the code range about to be patched.
    let parked = unsafe { ParkedThreads::suspend_others(target, bytes.len())? };
    // SAFETY: Sibling threads are suspended outside `[target, target + bytes.len())` and caller
    // guarantees `target..target+bytes.len()` is mapped executable memory.
    let res = unsafe { write_code_locked(target, bytes) };
    let stats = parked.stats();
    let park_start = parked.park_start();
    // Resume every suspended thread and release handles BEFORE logging or allocating.
    drop(parked);
    record_last_park_attempts(stats.attempts);
    let stopped_us = park_start.elapsed().as_micros();
    if res.is_err() || stats.skipped > 0 || stats.unreadable_ctx > 0 {
        log::warn!(
            "hook: write_code target={target:#x} len={} ok={} parked={} skipped={} unreadable_ctx={} attempts={} stopped_us={stopped_us}",
            bytes.len(),
            res.is_ok(),
            stats.parked,
            stats.skipped,
            stats.unreadable_ctx,
            stats.attempts
        );
    } else {
        log::info!(
            "hook: write_code target={target:#x} len={} parked={} attempts={} stopped_us={stopped_us}",
            bytes.len(),
            stats.parked,
            stats.attempts
        );
    }
    res
}

/// Replaces the pointer at `slot`, also when its page is read-only (import tables and vtables are).
///
/// # Safety
/// `slot` must be a mapped, pointer-aligned address holding a pointer that may be read at any time.
pub unsafe fn write_pointer(slot: usize, value: usize) -> Result<()> {
    let _guard = PATCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let failed = || HookError::MemoryProtect {
        addr: slot,
        code: -1,
    };
    let mut old = 0u32;
    // SAFETY: The caller guarantees a mapped pointer at `slot`. It stays readable all the time and
    // the store is atomic, so a concurrent caller loads either the old or the new pointer.
    unsafe {
        let page = slot as *mut std::ffi::c_void;
        if VirtualProtect(page, size_of::<usize>(), PAGE_READWRITE, &mut old) == 0 {
            return Err(failed());
        }
        (*(slot as *const AtomicUsize)).store(value, Ordering::Release);
        if VirtualProtect(page, size_of::<usize>(), old, &mut old) == 0 {
            return Err(failed());
        }
    }
    Ok(())
}

pub fn alloc_and_write_trampoline(code: &[u8], alloc_len: usize) -> Result<*mut u8> {
    let ptr = unsafe {
        VirtualAlloc(
            std::ptr::null_mut(),
            alloc_len,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        )
    };
    if ptr.is_null() {
        return Err(HookError::TrampolineAlloc);
    }
    let mut old = 0u32;
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), ptr.cast::<u8>(), code.len());
        let ok = VirtualProtect(ptr, alloc_len, PAGE_EXECUTE_READ, &mut old);
        if ok == 0 {
            VirtualFree(ptr, 0, MEM_RELEASE);
            return Err(HookError::MemoryProtect {
                addr: ptr as usize,
                code: -1,
            });
        }
    }
    Ok(ptr.cast::<u8>())
}

pub fn free_trampoline(ptr: *mut u8, _len: usize) {
    unsafe {
        VirtualFree(ptr.cast(), 0, MEM_RELEASE);
    }
}

/// Invalidates the instruction cache covering `[addr, addr + len)`.
///
/// # Safety
/// `[addr, addr + len)` must be valid mapped readable/executable memory.
pub unsafe fn flush_icache(addr: usize, len: usize) {
    // SAFETY: Caller guarantees `[addr, addr + len)` is valid mapped memory in the current process.
    unsafe {
        FlushInstructionCache(GetCurrentProcess(), addr as *const std::ffi::c_void, len);
    }
}
