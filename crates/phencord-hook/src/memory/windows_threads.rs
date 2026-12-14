#[cfg(test)]
use std::cell::Cell;
use std::ffi::c_void;
#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::windows_threads_sys::{
    am_i_last_thread, ntdll_api, thread_already_exited, thread_pc, CloseHandle, GetCurrentProcess,
    GetCurrentThreadId, GetThreadId, NtGetNextThreadFn, ResumeThread, SuspendThread,
    STATUS_NO_MORE_ENTRIES, THREAD_PARK_ACCESS,
};
use crate::{HookError, Result};

/// Bounded retry budget for parking Windows sibling threads.
///
/// Each attempt walks only this process's threads via `NtGetNextThread` (zero heap locks) until
/// the suspended set settles, then checks every thread's instruction pointer via `GetThreadContext`.
const MAX_PARK_ATTEMPTS: u32 = 8;
const TOTAL_PARK_BUDGET: Duration = Duration::from_millis(250);
const YIELD_ONLY_ATTEMPTS: u32 = 4;
const MAX_CONVERGENCE_PASSES: usize = 4;
const MIN_SLOT_CAP: usize = 128;

#[derive(Clone, Copy)]
struct ParkedSlot {
    handle: usize,
    tid: u32,
    suspended: bool,
}

impl ParkedSlot {
    const EMPTY: Self = Self {
        handle: 0,
        tid: 0,
        suspended: false,
    };
}

/// Reusable slot buffer guarded by `PATCH_LOCK` (allocated strictly before suspending threads).
static PARK_BUF: Mutex<Vec<ParkedSlot>> = Mutex::new(Vec::new());

#[cfg(test)]
static CONFLICTS_SEEN: AtomicU64 = AtomicU64::new(0);
#[cfg(test)]
thread_local! {
    static LAST_PARK_ATTEMPTS: Cell<u32> = const { Cell::new(0) };
    static ON_CONFLICT_HOOK: Cell<usize> = const { Cell::new(0) };
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ParkStats {
    pub parked: usize,
    pub attempts: u32,
    pub fast_alone: bool,
}

#[cfg(test)]
pub(crate) fn last_park_attempts() -> u32 {
    LAST_PARK_ATTEMPTS.with(Cell::get)
}

#[cfg(test)]
pub(super) fn record_last_park_attempts(attempts: u32) {
    LAST_PARK_ATTEMPTS.with(|c| c.set(attempts));
}

#[cfg(test)]
pub(crate) fn conflicts_seen() -> u64 {
    CONFLICTS_SEEN.load(Ordering::Acquire)
}

#[cfg(test)]
pub(super) fn set_on_conflict_hook(hook: Option<fn()>) {
    let addr = hook.map_or(0, |f| f as usize);
    ON_CONFLICT_HOOK.with(|c| c.set(addr));
}

#[cfg(test)]
fn run_on_conflict_hook() {
    let addr = ON_CONFLICT_HOOK.with(Cell::get);
    if addr != 0 {
        // SAFETY: `addr` was stored from a valid `fn()` pointer in `set_on_conflict_hook`.
        let f: fn() = unsafe { std::mem::transmute(addr) };
        f();
    }
}

fn acquire_park_buf(min_cap: usize) -> MutexGuard<'static, Vec<ParkedSlot>> {
    let mut buf = PARK_BUF.lock().unwrap_or_else(|e| e.into_inner());
    let needed = min_cap.max(MIN_SLOT_CAP);
    if buf.len() < needed {
        buf.resize(needed, ParkedSlot::EMPTY);
    }
    buf
}

enum PassOutcome {
    Done(usize),
    Overflow,
    PreSuspended(u32),
    SuspendFailed,
    EnumError,
}

/// Performs one process-local `NtGetNextThread` sweep, suspending any sibling not yet in
/// `slots[..*count]`. Takes zero user-mode heap locks and performs zero heap allocations.
fn suspend_new_siblings(
    get_next: NtGetNextThreadFn,
    proc: *mut c_void,
    my_tid: u32,
    slots: &mut [ParkedSlot],
    count: &mut usize,
    confirmed_pre_suspended: &[u32],
) -> PassOutcome {
    let mut added = 0usize;
    let mut cur: *mut c_void = std::ptr::null_mut();
    let mut cur_kept = false;

    loop {
        let mut next: *mut c_void = std::ptr::null_mut();
        // SAFETY: `proc` is `GetCurrentProcess()`, `cur` is either NULL or a valid open handle
        // returned by the previous `NtGetNextThread` call.
        let status = unsafe { get_next(proc, cur, THREAD_PARK_ACCESS, 0, 0, &mut next) };
        if !cur.is_null() && !cur_kept {
            // SAFETY: `cur` was returned by `NtGetNextThread`, not stored in `slots`, closed once.
            unsafe {
                CloseHandle(cur);
            }
        }
        cur_kept = false;

        if status == STATUS_NO_MORE_ENTRIES {
            return PassOutcome::Done(added);
        }
        if status < 0 || next.is_null() {
            return PassOutcome::EnumError;
        }
        cur = next;

        // SAFETY: `cur` was opened with `THREAD_QUERY_LIMITED_INFORMATION`.
        let tid = unsafe { GetThreadId(cur) };
        if tid == 0 || tid == my_tid {
            continue;
        }
        if slots[..*count].iter().any(|s| s.tid == tid) {
            continue;
        }
        if *count >= slots.len() {
            // SAFETY: `cur` is owned here and not stored in `slots`.
            unsafe {
                CloseHandle(cur);
            }
            return PassOutcome::Overflow;
        }

        // SAFETY: `cur` is an open sibling handle with `THREAD_SUSPEND_RESUME`.
        let prev_count = unsafe { SuspendThread(cur) };
        if prev_count != u32::MAX {
            // A freshly observed `prev_count > 0` thread may be half-initialized inside another
            // thread's `CreateThread(..., CREATE_SUSPENDED)`. Calling `GetThreadContext` while
            // its creator is suspended can deadlock (observed on Wine 12). Release everyone once
            // so any in-flight `CreateThread` finishes; if the same TID is still pre-suspended on
            // the next attempt, treat it as a genuinely pre-suspended thread and inspect its PC.
            if prev_count > 0 && !confirmed_pre_suspended.contains(&tid) {
                // SAFETY: Restore the suspend count we just incremented, then release our handle.
                unsafe {
                    ResumeThread(cur);
                    CloseHandle(cur);
                }
                return PassOutcome::PreSuspended(tid);
            }
            slots[*count] = ParkedSlot {
                handle: cur as usize,
                tid,
                suspended: true,
            };
            *count += 1;
            added += 1;
            cur_kept = true;
        } else if !thread_already_exited(cur) {
            // SAFETY: `cur` was not suspended and is not stored in `slots`.
            unsafe {
                CloseHandle(cur);
            }
            return PassOutcome::SuspendFailed;
        }
    }
}

pub(super) struct ParkedThreads {
    buf: Option<MutexGuard<'static, Vec<ParkedSlot>>>,
    count: usize,
    park_start: Instant,
    stats: ParkStats,
}

impl ParkedThreads {
    /// Suspends all other threads in the current process and verifies none has its instruction
    /// pointer inside `[target, target + patch_len)`.
    ///
    /// # Deadlock contract
    /// While the returned `ParkedThreads` guard is alive, the caller MUST NOT allocate on the
    /// heap, log, or acquire any user-space lock that a suspended sibling might hold.
    ///
    /// # Fast path and convergence
    /// - Calls `NtQueryInformationThread(ThreadAmILastThread)` first; when the calling thread is
    ///   the sole thread in the process (as during early bootstrap), parking is skipped at
    ///   near-zero cost.
    /// - Otherwise enumerates only this process's threads via `NtGetNextThread` in up to
    ///   `MAX_CONVERGENCE_PASSES` passes until no newly spawned sibling appears, storing handles
    ///   in a pre-allocated buffer so zero heap allocations occur while any thread is suspended.
    /// - Any `GetThreadContext`, `SuspendThread` (on a live thread), or convergence failure is
    ///   treated as busy: all threads are resumed, backed off, retried within the 250 ms budget,
    ///   and failed closed (`HookError::Busy`) if the budget expires.
    pub(super) fn suspend_others(target: usize, patch_len: usize) -> Result<Self> {
        if am_i_last_thread() {
            return Ok(Self {
                buf: None,
                count: 0,
                park_start: Instant::now(),
                stats: ParkStats {
                    parked: 0,
                    attempts: 1,
                    fast_alone: true,
                },
            });
        }

        let Some(get_next) = ntdll_api().get_next_thread else {
            log::warn!(
                "hook: NtGetNextThread unavailable in ntdll.dll; aborting write at {target:#x}"
            );
            return Err(HookError::Busy { addr: target });
        };

        let patch_end = target.saturating_add(patch_len);
        // SAFETY: `GetCurrentProcess` and `GetCurrentThreadId` have no preconditions.
        let proc = unsafe { GetCurrentProcess() };
        let my_tid = unsafe { GetCurrentThreadId() };
        let session_start = Instant::now();
        let budget_end = session_start + TOTAL_PARK_BUDGET;
        let mut min_cap = MIN_SLOT_CAP;
        let mut pre_suspended_tids = [0u32; 16];
        let mut pre_suspended_len = 0usize;
        let mut last_reason = "sibling thread remained in patch range";
        let mut attempts_done = 0u32;

        for attempt in 1..=MAX_PARK_ATTEMPTS {
            if attempt > 1 && Instant::now() >= budget_end {
                break;
            }
            attempts_done = attempt;

            // Pre-size reusable buffer strictly BEFORE suspending any thread.
            let buf = acquire_park_buf(min_cap);
            let mut parked = Self {
                buf: Some(buf),
                count: 0,
                park_start: Instant::now(),
                stats: ParkStats {
                    parked: 0,
                    attempts: attempt,
                    fast_alone: false,
                },
            };

            let mut converged = false;
            let mut overflowed = false;
            let mut sweep_failed = false;
            let mut saw_pre_suspended = 0u32;

            if let Some(slots) = parked.buf.as_deref_mut() {
                let confirmed = &pre_suspended_tids[..pre_suspended_len];
                for _ in 0..MAX_CONVERGENCE_PASSES {
                    match suspend_new_siblings(
                        get_next,
                        proc,
                        my_tid,
                        slots,
                        &mut parked.count,
                        confirmed,
                    ) {
                        PassOutcome::Done(0) => {
                            converged = true;
                            break;
                        }
                        PassOutcome::Done(_) => {}
                        PassOutcome::Overflow => {
                            overflowed = true;
                            break;
                        }
                        PassOutcome::PreSuspended(tid) => {
                            saw_pre_suspended = tid;
                            sweep_failed = true;
                            last_reason = "sibling thread was mid-creation (pre-suspended)";
                            break;
                        }
                        PassOutcome::SuspendFailed => {
                            sweep_failed = true;
                            last_reason = "SuspendThread failed on a live sibling";
                            break;
                        }
                        PassOutcome::EnumError => {
                            sweep_failed = true;
                            last_reason = "NtGetNextThread returned an error";
                            break;
                        }
                    }
                }
            }

            if overflowed {
                drop(parked);
                min_cap = min_cap.saturating_mul(2);
                last_reason = "thread handle buffer overflowed";
                continue;
            }
            if saw_pre_suspended != 0 && pre_suspended_len < pre_suspended_tids.len() {
                pre_suspended_tids[pre_suspended_len] = saw_pre_suspended;
                pre_suspended_len += 1;
            }
            if sweep_failed || !converged {
                if !sweep_failed {
                    last_reason = "new threads kept spawning across convergence passes";
                }
                drop(parked);
                if attempt < MAX_PARK_ATTEMPTS && Instant::now() < budget_end {
                    if saw_pre_suspended != 0 {
                        // Give any creator suspended inside `CreateThread(..., CREATE_SUSPENDED)`
                        // real scheduler time to finish spawning/resuming the new thread.
                        std::thread::sleep(Duration::from_millis(2));
                    } else {
                        backoff_attempt(attempt);
                    }
                }
                continue;
            }

            parked.stats.parked = parked.count;
            let mut pc_conflict = false;
            let mut ctx_failed = false;
            if let Some(slots) = parked.buf.as_deref() {
                for slot in &slots[..parked.count] {
                    match thread_pc(slot.handle as *mut c_void) {
                        Some(pc) if pc >= target && pc < patch_end => {
                            pc_conflict = true;
                            last_reason = "sibling thread PC inside patch range";
                            break;
                        }
                        Some(_) => {}
                        None => {
                            ctx_failed = true;
                            last_reason = "GetThreadContext failed on suspended sibling";
                            break;
                        }
                    }
                }
            }

            if !pc_conflict && !ctx_failed {
                return Ok(parked);
            }

            // Resume every suspended thread and close handles BEFORE yielding/sleeping.
            drop(parked);
            if pc_conflict {
                #[cfg(test)]
                {
                    CONFLICTS_SEEN.fetch_add(1, Ordering::Release);
                    run_on_conflict_hook();
                }
            }
            if attempt < MAX_PARK_ATTEMPTS && Instant::now() < budget_end {
                backoff_attempt(attempt);
            }
        }

        #[cfg(test)]
        record_last_park_attempts(attempts_done);
        log::warn!(
            "hook: write_code aborted at {target:#x} (len={patch_len}) after {attempts_done} attempts ({:?}): {last_reason}",
            session_start.elapsed()
        );
        Err(HookError::Busy { addr: target })
    }

    pub(super) fn stats(&self) -> ParkStats {
        self.stats
    }

    pub(super) fn park_start(&self) -> Instant {
        self.park_start
    }
}

fn backoff_attempt(attempt: u32) {
    if attempt <= YIELD_ONLY_ATTEMPTS {
        std::thread::yield_now();
    } else {
        std::thread::sleep(Duration::from_millis(1));
    }
}

impl Drop for ParkedThreads {
    fn drop(&mut self) {
        if let Some(slots) = self.buf.as_deref_mut() {
            // Resume EVERY suspended thread strictly BEFORE closing any handle or unlocking.
            for slot in &slots[..self.count] {
                if slot.suspended {
                    // SAFETY: `slot.handle` was suspended by `SuspendThread` in `suspend_others`.
                    unsafe {
                        ResumeThread(slot.handle as *mut c_void);
                    }
                }
            }
            for slot in &mut slots[..self.count] {
                if slot.handle != 0 {
                    // SAFETY: `slot.handle` was returned by `NtGetNextThread` and owned here.
                    unsafe {
                        CloseHandle(slot.handle as *mut c_void);
                    }
                }
                *slot = ParkedSlot::EMPTY;
            }
            self.count = 0;
        }
    }
}
