#[cfg(target_os = "linux")]
mod linux_impl {
    use std::cell::Cell;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicI32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use super::super::unix_threads_sys::{
        append_sibling_tids, current_tid, extract_pc, find_and_install_unused_rt_signal, get_errno,
        rt_signal_candidates, set_errno, sleep_micros, tgkill,
    };
    use crate::{HookError, Result};

    pub(in super::super) const MAX_SLOTS: usize = 2048;
    const MAX_PARK_ATTEMPTS: u32 = 8;
    const YIELD_ONLY_ATTEMPTS: u32 = 4;
    const ACK_TIMEOUT: Duration = Duration::from_millis(20);
    const EXIT_WAIT_TIMEOUT: Duration = Duration::from_millis(50);

    const SLOT_IDLE: u8 = 0;
    pub(in super::super) const SLOT_SIGNALED: u8 = 1;
    const SLOT_PARKED: u8 = 2;

    pub(in super::super) struct ThreadSlot {
        pub(in super::super) tid: AtomicI32,
        pub(in super::super) state: AtomicU8,
        pub(in super::super) pc: AtomicUsize,
    }

    impl ThreadSlot {
        const fn new() -> Self {
            Self {
                tid: AtomicI32::new(0),
                state: AtomicU8::new(SLOT_IDLE),
                pc: AtomicUsize::new(0),
            }
        }
    }

    /// Chosen real-time signal (`> 0` installed, `0` uninitialized, `-1` unavailable).
    static PARK_SIGNAL: AtomicI32 = AtomicI32::new(0);
    static NEXT_GEN: AtomicU64 = AtomicU64::new(0);
    static ACTIVE_GEN: AtomicU64 = AtomicU64::new(0);
    static RELEASE_GEN: AtomicU64 = AtomicU64::new(0);
    static SLOT_COUNT: AtomicUsize = AtomicUsize::new(0);
    static IN_HANDLER: AtomicUsize = AtomicUsize::new(0);
    static ACK_COUNT: AtomicUsize = AtomicUsize::new(0);
    static SLOTS: [ThreadSlot; MAX_SLOTS] = [const { ThreadSlot::new() }; MAX_SLOTS];

    static UNACKED_THREAD_TIMEOUTS: AtomicU64 = AtomicU64::new(0);
    static FALLBACK_WRITES: AtomicU64 = AtomicU64::new(0);
    static CONFLICTS_SEEN: AtomicU64 = AtomicU64::new(0);

    thread_local! {
        static LAST_PARK_ATTEMPTS: Cell<u32> = const { Cell::new(0) };
    }

    #[derive(Clone, Copy, Debug, Default)]
    pub(in super::super) struct ParkStats {
        pub parked: usize,
        pub skipped: usize,
        pub timed_out: usize,
        pub attempts: u32,
        pub fallback: bool,
    }

    pub(in super::super) fn unacked_thread_timeouts() -> u64 {
        UNACKED_THREAD_TIMEOUTS.load(Ordering::Acquire)
    }

    pub(in super::super) fn fallback_writes() -> u64 {
        FALLBACK_WRITES.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn last_park_attempts() -> u32 {
        LAST_PARK_ATTEMPTS.with(Cell::get)
    }

    pub(in super::super) fn record_last_park_attempts(attempts: u32) {
        LAST_PARK_ATTEMPTS.with(|c| c.set(attempts));
    }

    #[cfg(test)]
    pub(crate) fn conflicts_seen() -> u64 {
        CONFLICTS_SEEN.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(in super::super) fn park_handler_addr() -> usize {
        park_signal_handler as *const () as usize
    }

    /// Async-signal-safe handler: atomics only, zero allocation, zero locks, preserves `errno`.
    extern "C" fn park_signal_handler(
        _sig: libc::c_int,
        _info: *mut libc::siginfo_t,
        uctx: *mut c_void,
    ) {
        let saved_errno = get_errno();
        IN_HANDLER.fetch_add(1, Ordering::SeqCst);

        let gen = ACTIVE_GEN.load(Ordering::SeqCst);
        if gen != 0 {
            let my_tid = current_tid();
            let count = SLOT_COUNT.load(Ordering::Acquire).min(MAX_SLOTS);
            for slot in &SLOTS[..count] {
                if slot.tid.load(Ordering::Relaxed) == my_tid {
                    // Claim once per session so a stale queued RT signal never double-acknowledges.
                    if slot
                        .state
                        .compare_exchange(
                            SLOT_SIGNALED,
                            SLOT_PARKED,
                            Ordering::AcqRel,
                            Ordering::Relaxed,
                        )
                        .is_ok()
                    {
                        // SAFETY: `uctx` is the kernel-provided `ucontext_t` for this signal frame.
                        let pc = unsafe { extract_pc(uctx) };
                        slot.pc.store(pc, Ordering::Release);
                        ACK_COUNT.fetch_add(1, Ordering::Release);
                        while RELEASE_GEN.load(Ordering::Acquire) < gen {
                            std::hint::spin_loop();
                        }
                    }
                    break;
                }
            }
        }

        IN_HANDLER.fetch_sub(1, Ordering::SeqCst);
        set_errno(saved_errno);
    }

    fn ensure_signal_installed() -> Option<libc::c_int> {
        let cached = PARK_SIGNAL.load(Ordering::Acquire);
        if cached > 0 {
            return Some(cached);
        }
        if cached < 0 {
            return None;
        }
        let candidates = rt_signal_candidates();
        let handler = park_signal_handler as *const () as usize;
        if let Some(sig) = find_and_install_unused_rt_signal(&candidates, handler) {
            PARK_SIGNAL.store(sig, Ordering::Release);
            Some(sig)
        } else {
            PARK_SIGNAL.store(-1, Ordering::Release);
            None
        }
    }

    fn wait_in_handler_zero(timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut spins = 0u32;
        while IN_HANDLER.load(Ordering::SeqCst) != 0 {
            if Instant::now() >= deadline {
                return false;
            }
            if spins < 64 {
                std::hint::spin_loop();
            } else if spins < 128 {
                // SAFETY: `sched_yield` has no preconditions and takes no user locks.
                unsafe {
                    libc::sched_yield();
                }
            } else {
                sleep_micros(50);
            }
            spins = spins.saturating_add(1);
        }
        true
    }

    fn signal_range(
        pid: libc::pid_t,
        sig: libc::c_int,
        start: usize,
        end: usize,
        skipped: &mut usize,
    ) -> usize {
        let mut sent = 0usize;
        for slot in &SLOTS[start..end] {
            let tid = slot.tid.load(Ordering::Relaxed);
            if tgkill(pid, tid, sig) == 0 {
                sent += 1;
            } else {
                let err = get_errno();
                slot.tid.store(0, Ordering::Release);
                slot.state.store(SLOT_IDLE, Ordering::Release);
                if err != libc::ESRCH {
                    *skipped += 1;
                }
            }
        }
        sent
    }

    fn wait_for_acks(pid: libc::pid_t, slot_count: usize, expected: &mut usize, deadline: Instant) {
        let mut spins = 0u32;
        while ACK_COUNT.load(Ordering::Acquire) < *expected {
            if Instant::now() >= deadline {
                break;
            }
            if spins < 128 {
                std::hint::spin_loop();
            } else if spins < 256 {
                // SAFETY: `sched_yield` has no preconditions and takes no user locks.
                unsafe {
                    libc::sched_yield();
                }
            } else {
                for slot in &SLOTS[..slot_count] {
                    if slot.state.load(Ordering::Acquire) == SLOT_SIGNALED {
                        let tid = slot.tid.load(Ordering::Relaxed);
                        if tid > 0
                            && tgkill(pid, tid, 0) != 0
                            && get_errno() == libc::ESRCH
                            && slot
                                .state
                                .compare_exchange(
                                    SLOT_SIGNALED,
                                    SLOT_IDLE,
                                    Ordering::AcqRel,
                                    Ordering::Acquire,
                                )
                                .is_ok()
                        {
                            *expected = expected.saturating_sub(1);
                        }
                    }
                }
                if ACK_COUNT.load(Ordering::Acquire) >= *expected {
                    break;
                }
                sleep_micros(200);
            }
            spins = spins.saturating_add(1);
        }
    }

    pub(in super::super) struct ParkedThreads {
        gen: u64,
        park_start: Instant,
        stats: ParkStats,
    }

    impl ParkedThreads {
        /// Parks sibling Linux threads via a real-time signal (`tgkill` + `SA_SIGINFO`) and
        /// verifies no acknowledged thread's PC lies inside `[target, target + patch_len)`.
        ///
        /// If no unused RT signal exists or a previous handler drain times out, falls back
        /// to unparked patching under `PATCH_LOCK` and records `FALLBACK_WRITES`. If individual
        /// threads block the signal past `ACK_TIMEOUT`, keeps acknowledged threads parked while
        /// recording `UNACKED_THREAD_TIMEOUTS` for post-release logging.
        pub(in super::super) unsafe fn suspend_others(
            target: usize,
            patch_len: usize,
        ) -> Result<Self> {
            let patch_end = target.saturating_add(patch_len);
            let Some(sig) = ensure_signal_installed() else {
                FALLBACK_WRITES.fetch_add(1, Ordering::Relaxed);
                return Ok(Self {
                    gen: 0,
                    park_start: Instant::now(),
                    stats: ParkStats {
                        attempts: 1,
                        fallback: true,
                        ..ParkStats::default()
                    },
                });
            };

            // SAFETY: `getpid` has no preconditions.
            let pid = unsafe { libc::getpid() };
            let my_tid = current_tid();

            for attempt in 1..=MAX_PARK_ATTEMPTS {
                if !wait_in_handler_zero(EXIT_WAIT_TIMEOUT) {
                    FALLBACK_WRITES.fetch_add(1, Ordering::Relaxed);
                    return Ok(Self {
                        gen: 0,
                        park_start: Instant::now(),
                        stats: ParkStats {
                            attempts: attempt,
                            fallback: true,
                            ..ParkStats::default()
                        },
                    });
                }

                let (mut count, mut skipped) = append_sibling_tids(&SLOTS, my_tid, 0);
                SLOT_COUNT.store(count, Ordering::Relaxed);
                ACK_COUNT.store(0, Ordering::Relaxed);
                let gen = NEXT_GEN.fetch_add(1, Ordering::Relaxed) + 1;
                RELEASE_GEN.store(gen - 1, Ordering::Relaxed);
                ACTIVE_GEN.store(gen, Ordering::SeqCst);

                let park_start = Instant::now();
                let mut parked = Self {
                    gen,
                    park_start,
                    stats: ParkStats {
                        attempts: attempt,
                        ..ParkStats::default()
                    },
                };

                let mut expected = signal_range(pid, sig, 0, count, &mut skipped);
                let deadline = park_start + ACK_TIMEOUT;
                wait_for_acks(pid, count, &mut expected, deadline);

                // Catch threads spawned during pass 1 via a lock-free/alloc-free `getdents64` check.
                if ACK_COUNT.load(Ordering::Acquire) >= expected && Instant::now() < deadline {
                    let (new_count, extra_overflow) = append_sibling_tids(&SLOTS, my_tid, count);
                    skipped += extra_overflow;
                    if new_count > count {
                        SLOT_COUNT.store(new_count, Ordering::Release);
                        expected += signal_range(pid, sig, count, new_count, &mut skipped);
                        count = new_count;
                        wait_for_acks(pid, count, &mut expected, deadline);
                    }
                }

                let acked = ACK_COUNT.load(Ordering::Acquire);
                let timed_out = expected.saturating_sub(acked);
                parked.stats.parked = acked;
                parked.stats.skipped = skipped;
                parked.stats.timed_out = timed_out;

                let mut conflict = false;
                for slot in &SLOTS[..count] {
                    if slot.state.load(Ordering::Acquire) == SLOT_PARKED {
                        let pc = slot.pc.load(Ordering::Acquire);
                        if pc >= target && pc < patch_end {
                            conflict = true;
                            break;
                        }
                    }
                }

                if !conflict {
                    if timed_out > 0 {
                        UNACKED_THREAD_TIMEOUTS.fetch_add(timed_out as u64, Ordering::Relaxed);
                    }
                    return Ok(parked);
                }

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
                code: libc::EBUSY,
            })
        }

        pub(in super::super) fn stats(&self) -> ParkStats {
            self.stats
        }

        pub(in super::super) fn park_start(&self) -> Instant {
            self.park_start
        }
    }

    impl Drop for ParkedThreads {
        fn drop(&mut self) {
            if self.gen != 0 {
                ACTIVE_GEN.store(0, Ordering::SeqCst);
                RELEASE_GEN.store(self.gen, Ordering::SeqCst);
                let _ = wait_in_handler_zero(EXIT_WAIT_TIMEOUT);
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub(super) use linux_impl::{
    fallback_writes, record_last_park_attempts, unacked_thread_timeouts, ParkedThreads, ThreadSlot,
    MAX_SLOTS, SLOT_SIGNALED,
};
#[cfg(all(test, target_os = "linux"))]
pub(crate) use linux_impl::{conflicts_seen, last_park_attempts};
#[cfg(all(test, target_os = "linux"))]
pub(super) use linux_impl::park_handler_addr;

#[cfg(not(target_os = "linux"))]
mod fallback {
    use std::time::Instant;

    use crate::Result;

    #[derive(Clone, Copy, Debug, Default)]
    pub(in super::super) struct ParkStats {
        pub parked: usize,
        pub skipped: usize,
        pub timed_out: usize,
        pub attempts: u32,
        pub fallback: bool,
    }

    pub(in super::super) fn unacked_thread_timeouts() -> u64 {
        0
    }

    pub(in super::super) fn fallback_writes() -> u64 {
        0
    }

    pub(in super::super) fn record_last_park_attempts(_attempts: u32) {}

    pub(in super::super) struct ParkedThreads {
        park_start: Instant,
    }

    impl ParkedThreads {
        pub(in super::super) unsafe fn suspend_others(
            _target: usize,
            _patch_len: usize,
        ) -> Result<Self> {
            Ok(Self {
                park_start: Instant::now(),
            })
        }

        pub(in super::super) fn stats(&self) -> ParkStats {
            ParkStats {
                attempts: 1,
                fallback: true,
                ..ParkStats::default()
            }
        }

        pub(in super::super) fn park_start(&self) -> Instant {
            self.park_start
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub(super) use fallback::{
    fallback_writes, record_last_park_attempts, unacked_thread_timeouts, ParkedThreads,
};
