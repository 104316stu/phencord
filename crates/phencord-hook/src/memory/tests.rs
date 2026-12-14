use std::sync::{Mutex, MutexGuard};

static TEST_SERIAL: Mutex<()> = Mutex::new(());

pub(super) fn test_lock() -> MutexGuard<'static, ()> {
    TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) mod retry_tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::test_lock;
    use crate::memory::{write_code, TrampolinePage};
    use crate::HookError;

    #[cfg(all(target_arch = "x86_64", windows))]
    pub(in super::super) const SPIN_LOOP_CODE: [u8; 16] = [
        0xc6, 0x02, 0x01, 0x80, 0x39, 0x00, 0x75, 0x04, 0xf3, 0x90, 0xeb, 0xf7, 0xc3, 0x90, 0x90,
        0x90,
    ];

    #[cfg(all(target_arch = "x86_64", unix))]
    pub(in super::super) const SPIN_LOOP_CODE: [u8; 16] = [
        0xc6, 0x06, 0x01, 0x80, 0x3f, 0x00, 0x75, 0x04, 0xf3, 0x90, 0xeb, 0xf7, 0xc3, 0x90, 0x90,
        0x90,
    ];

    #[cfg(target_arch = "x86_64")]
    pub(in super::super) const SAFE_RET_PATCH: [u8; 16] = [0xc3; 16];

    #[cfg(target_arch = "aarch64")]
    pub(in super::super) const SPIN_LOOP_CODE: [u8; 24] = [
        0x22, 0x00, 0x80, 0x52, 0x22, 0xfc, 0x9f, 0x08, 0x02, 0xfc, 0xdf, 0x08, 0x42, 0x00, 0x00,
        0x35, 0xfe, 0xff, 0xff, 0x17, 0xc0, 0x03, 0x5f, 0xd6,
    ];

    #[cfg(target_arch = "aarch64")]
    pub(in super::super) const SAFE_RET_PATCH: [u8; 24] = [
        0xc0, 0x03, 0x5f, 0xd6, 0xc0, 0x03, 0x5f, 0xd6, 0xc0, 0x03, 0x5f, 0xd6, 0xc0, 0x03, 0x5f,
        0xd6, 0xc0, 0x03, 0x5f, 0xd6, 0xc0, 0x03, 0x5f, 0xd6,
    ];

    fn current_conflicts_seen() -> u64 {
        #[cfg(target_os = "windows")]
        {
            crate::memory::windows_threads::conflicts_seen()
        }
        #[cfg(target_os = "linux")]
        {
            crate::memory::unix_threads::conflicts_seen()
        }
    }

    fn current_last_attempts() -> u32 {
        #[cfg(target_os = "windows")]
        {
            crate::memory::windows_threads::last_park_attempts()
        }
        #[cfg(target_os = "linux")]
        {
            crate::memory::unix_threads::last_park_attempts()
        }
    }

    pub(in super::super) fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if pred() {
                return true;
            }
            thread::sleep(Duration::from_millis(1));
        }
        pred()
    }

    pub(in super::super) fn spawn_spin_worker(
        code_addr: usize,
    ) -> (Arc<AtomicBool>, Arc<AtomicBool>, thread::JoinHandle<()>) {
        let stop = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(AtomicBool::new(false));
        let exited = Arc::new(AtomicBool::new(false));
        let stop_c = Arc::clone(&stop);
        let entered_c = Arc::clone(&entered);
        let exited_c = Arc::clone(&exited);

        let handle = thread::spawn(move || {
            // SAFETY: `code_addr` points to `SPIN_LOOP_CODE` on an executable `TrampolinePage`.
            let spin_fn: extern "C" fn(*const AtomicBool, *const AtomicBool) =
                unsafe { std::mem::transmute(code_addr) };
            spin_fn(Arc::as_ptr(&stop_c), Arc::as_ptr(&entered_c));
            exited_c.store(true, Ordering::Release);
        });
        assert!(
            wait_until(Duration::from_secs(2), || entered.load(Ordering::Acquire)),
            "spin worker never entered executable page"
        );
        (stop, exited, handle)
    }

    #[test]
    fn write_code_retry_bound_holds_on_persistent_conflict() {
        let _serial = test_lock();
        let page = TrampolinePage::from_code(&SPIN_LOOP_CODE).expect("alloc spin page");
        let addr = page.as_ptr() as usize;
        let (stop, exited, handle) = spawn_spin_worker(addr);

        let t0 = Instant::now();
        // SAFETY: `addr` points to a mapped executable page.
        let res = unsafe { write_code(addr, &SAFE_RET_PATCH) };
        let elapsed = t0.elapsed();
        let attempts = current_last_attempts();

        stop.store(true, Ordering::Release);
        assert!(
            wait_until(Duration::from_secs(2), || exited.load(Ordering::Acquire)),
            "spin worker stayed stuck after retry exhaustion"
        );
        handle.join().expect("join spin worker");

        assert!(
            matches!(res, Err(HookError::Busy { addr: err_addr }) if err_addr == addr),
            "expected HookError::Busy, got {res:?}"
        );
        assert_eq!(attempts, 8, "expected full bounded retry count (8)");
        assert!(elapsed < Duration::from_secs(2), "retry bound too slow: {elapsed:?}");
    }

    #[test]
    fn write_code_retries_and_succeeds_when_thread_leaves_target() {
        let _serial = test_lock();
        let page = TrampolinePage::from_code(&SPIN_LOOP_CODE).expect("alloc spin page");
        let addr = page.as_ptr() as usize;
        let (stop, exited, handle) = spawn_spin_worker(addr);
        let conflicts_before = current_conflicts_seen();

        let stop_releaser = Arc::clone(&stop);
        let done_calling = Arc::new(AtomicBool::new(false));
        let done_calling_c = Arc::clone(&done_calling);
        let releaser = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline && !done_calling_c.load(Ordering::Acquire) {
                if current_conflicts_seen() > conflicts_before {
                    stop_releaser.store(true, Ordering::Release);
                    return;
                }
                thread::yield_now();
            }
            stop_releaser.store(true, Ordering::Release);
        });

        // SAFETY: `addr` is a mapped executable page; worker exits once attempt 1 detects conflict.
        let res = unsafe { write_code(addr, &SAFE_RET_PATCH) };
        let released_before_write_finished = stop.load(Ordering::Acquire);
        let attempts = current_last_attempts();
        done_calling.store(true, Ordering::Release);
        releaser.join().expect("join releaser");
        assert!(
            wait_until(Duration::from_secs(2), || exited.load(Ordering::Acquire)),
            "spin worker did not exit after stop flag"
        );
        handle.join().expect("join spin worker");

        assert!(res.is_ok(), "expected write_code retry to succeed, got {res:?}");
        assert!(
            released_before_write_finished,
            "write_code returned before spinning thread left"
        );
        assert!(
            current_conflicts_seen() > conflicts_before,
            "expected at least one PC conflict before succeeding"
        );
        assert!(attempts >= 2, "expected at least 2 attempts, got {attempts}");
    }
}
