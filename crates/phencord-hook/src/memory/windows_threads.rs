use std::cell::Cell;
use std::ffi::c_void;
use std::mem::{align_of, offset_of, size_of};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::{HookError, Result};

const MAX_PARK_ATTEMPTS: u32 = 8;
const YIELD_ONLY_ATTEMPTS: u32 = 4;

const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
const THREAD_SUSPEND_RESUME: u32 = 0x0002;
const THREAD_GET_CONTEXT: u32 = 0x0008;
const THREAD_QUERY_LIMITED_INFORMATION: u32 = 0x0800;
const ERROR_BUSY: i32 = 170;
const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;

static SKIPPED_THREADS_TOTAL: AtomicU64 = AtomicU64::new(0);
static CONFLICTS_SEEN: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static LAST_PARK_ATTEMPTS: Cell<u32> = const { Cell::new(0) };
}

#[repr(C)]
struct ThreadEntry32 {
    dw_size: u32,
    cnt_usage: u32,
    th32_thread_id: u32,
    th32_owner_process_id: u32,
    tp_base_pri: i32,
    tp_delta_pri: i32,
    dw_flags: u32,
}

#[cfg(target_arch = "x86_64")]
const CONTEXT_CONTROL: u32 = 0x0010_0001;

#[cfg(target_arch = "x86_64")]
#[repr(C, align(16))]
struct ThreadContext {
    _p_home: [u64; 6],
    context_flags: u32,
    _mx_csr: u32,
    _segs: [u16; 6],
    _eflags: u32,
    _debug_regs: [u64; 6],
    _gprs: [u64; 16],
    rip: u64,
    _xmm_save: [u8; 512],
    _vector_regs: [[u64; 2]; 26],
    _tail: [u64; 6],
}

#[cfg(target_arch = "x86_64")]
const _: () = {
    assert!(size_of::<ThreadContext>() == 0x4d0);
    assert!(align_of::<ThreadContext>() == 16);
    assert!(offset_of!(ThreadContext, context_flags) == 0x30);
    assert!(offset_of!(ThreadContext, rip) == 0xf8);
};

#[cfg(target_arch = "aarch64")]
const CONTEXT_CONTROL: u32 = 0x0040_0001;

#[cfg(target_arch = "aarch64")]
#[repr(C, align(16))]
struct ThreadContext {
    context_flags: u32,
    _cpsr: u32,
    _x: [u64; 31],
    _sp: u64,
    pc: u64,
    _v: [[u64; 2]; 32],
    _fpcr: u32,
    _fpsr: u32,
    _bcr: [u32; 8],
    _bvr: [u64; 8],
    _wcr: [u32; 2],
    _wvr: [u64; 2],
}

#[cfg(target_arch = "aarch64")]
const _: () = {
    assert!(size_of::<ThreadContext>() == 0x390);
    assert!(align_of::<ThreadContext>() == 16);
    assert!(offset_of!(ThreadContext, context_flags) == 0x0);
    assert!(offset_of!(ThreadContext, pc) == 0x108);
};

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
    fn GetLastError() -> u32;
    fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut c_void;
    fn Thread32First(h_snapshot: *mut c_void, lpte: *mut ThreadEntry32) -> i32;
    fn Thread32Next(h_snapshot: *mut c_void, lpte: *mut ThreadEntry32) -> i32;
    fn OpenThread(dw_desired_access: u32, b_inherit_handle: i32, dw_thread_id: u32) -> *mut c_void;
    fn GetProcessIdOfThread(h_thread: *mut c_void) -> u32;
    fn SuspendThread(h_thread: *mut c_void) -> u32;
    fn ResumeThread(h_thread: *mut c_void) -> u32;
    fn GetThreadContext(h_thread: *mut c_void, lp_context: *mut ThreadContext) -> i32;
    fn CloseHandle(h_object: *mut c_void) -> i32;
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ParkStats {
    pub parked: usize,
    pub skipped: usize,
    pub unreadable_ctx: usize,
    pub attempts: u32,
}

#[cfg(test)]
pub(crate) fn last_park_attempts() -> u32 {
    LAST_PARK_ATTEMPTS.with(Cell::get)
}

pub(super) fn record_last_park_attempts(attempts: u32) {
    LAST_PARK_ATTEMPTS.with(|c| c.set(attempts));
}

#[cfg(test)]
pub(crate) fn conflicts_seen() -> u64 {
    CONFLICTS_SEEN.load(Ordering::Acquire)
}

fn last_error_code() -> i32 {
    // SAFETY: `GetLastError` reads thread-local Win32 error state and has no preconditions.
    let err = unsafe { GetLastError() };
    if err == 0 {
        -1
    } else {
        err as i32
    }
}

/// Collects all sibling thread IDs of the current process BEFORE any thread is suspended.
fn collect_sibling_tids(my_pid: u32, my_tid: u32, target: usize) -> Result<Vec<u32>> {
    // SAFETY: `CreateToolhelp32Snapshot` with `TH32CS_SNAPTHREAD` enumerates system threads.
    // Must only be called while no sibling thread is suspended (it may take internal heap locks).
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snap.is_null() || snap == INVALID_HANDLE_VALUE {
        return Err(HookError::MemoryProtect {
            addr: target,
            code: last_error_code(),
        });
    }

    let mut tids = Vec::with_capacity(64);
    let mut entry = ThreadEntry32 {
        dw_size: size_of::<ThreadEntry32>() as u32,
        cnt_usage: 0,
        th32_thread_id: 0,
        th32_owner_process_id: 0,
        tp_base_pri: 0,
        tp_delta_pri: 0,
        dw_flags: 0,
    };

    // SAFETY: `snap` is a valid Toolhelp snapshot handle and `entry.dw_size` is initialized.
    let mut has_entry = unsafe { Thread32First(snap, &mut entry) } != 0;
    let min_owner_size = (offset_of!(ThreadEntry32, th32_owner_process_id) + size_of::<u32>()) as u32;
    while has_entry {
        if entry.dw_size >= min_owner_size
            && entry.th32_owner_process_id == my_pid
            && entry.th32_thread_id != my_tid
        {
            tids.push(entry.th32_thread_id);
        }
        entry.dw_size = size_of::<ThreadEntry32>() as u32;
        // SAFETY: `snap` remains valid and `entry.dw_size` is reset before each `Thread32Next`.
        has_entry = unsafe { Thread32Next(snap, &mut entry) } != 0;
    }

    // SAFETY: `snap` was returned by `CreateToolhelp32Snapshot` and is closed exactly once.
    unsafe {
        CloseHandle(snap);
    }
    Ok(tids)
}

/// Opens handles for sibling TIDs BEFORE any thread is suspended, filtering out threads that
/// exited, could not be opened, or had their TID recycled to another process.
fn open_sibling_handles(tids: &[u32], my_pid: u32) -> (Vec<*mut c_void>, usize) {
    let access = THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_LIMITED_INFORMATION;
    let mut handles = Vec::with_capacity(tids.len());
    let mut skipped = 0usize;

    for &tid in tids {
        // SAFETY: `OpenThread` returns NULL if the thread exited or access is denied.
        let h = unsafe { OpenThread(access, 0, tid) };
        if h.is_null() {
            skipped += 1;
            continue;
        }
        // Guard against a TID exiting after snapshot and getting recycled by another process.
        // SAFETY: `h` was opened with `THREAD_QUERY_LIMITED_INFORMATION`.
        let owner_pid = unsafe { GetProcessIdOfThread(h) };
        if owner_pid != 0 && owner_pid != my_pid {
            // SAFETY: `h` is a valid handle we own and will not use again.
            unsafe {
                CloseHandle(h);
            }
            skipped += 1;
            continue;
        }
        handles.push(h);
    }
    (handles, skipped)
}

/// Reads the instruction pointer of an already-suspended sibling thread.
///
/// Calling `GetThreadContext` after `SuspendThread` also serves as a kernel barrier ensuring
/// the target thread has actually stopped executing user-mode code on all CPUs.
unsafe fn thread_pc(h: *mut c_void) -> Option<usize> {
    // SAFETY: `ThreadContext` is POD (`repr(C, align(16))`), zero-initialization is valid.
    let mut ctx: ThreadContext = unsafe { std::mem::zeroed() };
    ctx.context_flags = CONTEXT_CONTROL;
    // SAFETY: `h` is a valid suspended thread handle with `THREAD_GET_CONTEXT` and `ctx` is
    // 16-byte aligned with `context_flags` set to `CONTEXT_CONTROL`.
    if unsafe { GetThreadContext(h, &mut ctx) } == 0 {
        return None;
    }
    #[cfg(target_arch = "x86_64")]
    {
        Some(ctx.rip as usize)
    }
    #[cfg(target_arch = "aarch64")]
    {
        Some(ctx.pc as usize)
    }
}

pub(super) struct ParkedThreads {
    handles: Vec<*mut c_void>,
    suspended: Vec<*mut c_void>,
    park_start: Instant,
    stats: ParkStats,
}

impl ParkedThreads {
    /// Suspends all other threads in the current process and verifies none has its instruction
    /// pointer inside `[target, target + patch_len)`.
    ///
    /// Snapshot enumeration, handle opening, and `Vec` pre-allocation happen strictly *before*
    /// suspending any thread, and `Drop` resumes every suspended thread *before* closing handles
    /// or freeing `Vec` memory, preventing heap-lock deadlocks.
    ///
    /// Threads spawned in the tiny window between `CreateToolhelp32Snapshot` and the last
    /// `SuspendThread` cannot be re-enumerated without calling Toolhelp while threads are
    /// suspended (which would risk deadlocking on the process heap lock).
    pub(super) unsafe fn suspend_others(target: usize, patch_len: usize) -> Result<Self> {
        let patch_end = target.saturating_add(patch_len);
        // SAFETY: `GetCurrentProcessId` and `GetCurrentThreadId` have no preconditions.
        let my_pid = unsafe { GetCurrentProcessId() };
        let my_tid = unsafe { GetCurrentThreadId() };

        for attempt in 1..=MAX_PARK_ATTEMPTS {
            let tids = collect_sibling_tids(my_pid, my_tid, target)?;
            let (handles, open_skipped) = open_sibling_handles(&tids, my_pid);
            // Free `tids` while every sibling thread is still running.
            drop(tids);

            // Pre-allocate full capacity BEFORE suspending any thread so `push` never allocates.
            let suspended = Vec::with_capacity(handles.len());
            let mut parked = Self {
                handles,
                suspended,
                park_start: Instant::now(),
                stats: ParkStats {
                    parked: 0,
                    skipped: open_skipped,
                    unreadable_ctx: 0,
                    attempts: attempt,
                },
            };

            // Tight suspend loop: zero heap allocations, zero locks, zero logging.
            for idx in 0..parked.handles.len() {
                let h = parked.handles[idx];
                // SAFETY: `h` is an open handle for a sibling thread with `THREAD_SUSPEND_RESUME`.
                if unsafe { SuspendThread(h) } != u32::MAX {
                    // Capacity >= `handles.len()`, so this push cannot reallocate.
                    parked.suspended.push(h);
                } else {
                    parked.stats.skipped += 1;
                }
            }
            parked.stats.parked = parked.suspended.len();

            // Inspect every suspended thread's PC (also synchronizing suspension across cores).
            let mut conflict = false;
            for &h in &parked.suspended {
                // SAFETY: `h` is a suspended sibling thread handle opened with `THREAD_GET_CONTEXT`.
                match unsafe { thread_pc(h) } {
                    Some(pc) if pc >= target && pc < patch_end => {
                        conflict = true;
                        break;
                    }
                    Some(_) => {}
                    None => {
                        parked.stats.unreadable_ctx += 1;
                    }
                }
            }

            if !conflict {
                if parked.stats.skipped > 0 {
                    SKIPPED_THREADS_TOTAL.fetch_add(parked.stats.skipped as u64, Ordering::Relaxed);
                }
                return Ok(parked);
            }

            // Resume every suspended thread and close handles BEFORE yielding / sleeping.
            drop(parked);
            CONFLICTS_SEEN.fetch_add(1, Ordering::Release);
            if attempt < MAX_PARK_ATTEMPTS {
                if attempt <= YIELD_ONLY_ATTEMPTS {
                    std::thread::yield_now();
                } else {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }

        record_last_park_attempts(MAX_PARK_ATTEMPTS);
        log::warn!(
            "hook: write_code aborted at {target:#x} (len={patch_len}): sibling thread remained in patch range after {MAX_PARK_ATTEMPTS} attempts"
        );
        Err(HookError::MemoryProtect {
            addr: target,
            code: ERROR_BUSY,
        })
    }

    pub(super) fn stats(&self) -> ParkStats {
        self.stats
    }

    pub(super) fn park_start(&self) -> Instant {
        self.park_start
    }
}

impl Drop for ParkedThreads {
    fn drop(&mut self) {
        // Runs before `self.suspended` and `self.handles` drop, so every suspended thread is
        // resumed before any handle is closed or heap buffer is freed.
        for &h in &self.suspended {
            // SAFETY: `h` was suspended by `SuspendThread` in `suspend_others`.
            unsafe {
                ResumeThread(h);
            }
        }
        for &h in &self.handles {
            // SAFETY: Every handle in `self.handles` was opened by `OpenThread` and owned by `Self`.
            unsafe {
                CloseHandle(h);
            }
        }
    }
}
