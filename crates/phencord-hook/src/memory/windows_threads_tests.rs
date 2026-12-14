use std::ffi::c_void;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use super::tests::retry_tests::{wait_until, SAFE_RET_PATCH, SPIN_LOOP_CODE};
use super::windows_threads::{last_park_attempts, ParkedThreads};
use super::windows_threads_sys::{am_i_last_thread, set_force_ctx_fail};
use crate::memory::{write_code, TrampolinePage};
use crate::HookError;

#[link(name = "kernel32")]
extern "system" {
    fn GetProcessHeap() -> *mut c_void;
    fn HeapLock(h_heap: *mut c_void) -> i32;
    fn HeapUnlock(h_heap: *mut c_void) -> i32;
}

#[test]
fn windows_park_freezes_workers_until_drop() {
    let _serial = super::tests::test_lock();
    let _patch = super::windows::lock_patch();
    let stop = Arc::new(AtomicBool::new(false));
    let counters: [Arc<AtomicU64>; 3] = std::array::from_fn(|_| Arc::new(AtomicU64::new(0)));
    let mut workers = Vec::with_capacity(3);
    for ctr in &counters {
        let stop_c = Arc::clone(&stop);
        let ctr_c = Arc::clone(ctr);
        workers.push(thread::spawn(move || {
            while !stop_c.load(Ordering::Acquire) {
                ctr_c.fetch_add(1, Ordering::Relaxed);
                thread::yield_now();
            }
        }));
    }

    assert!(wait_until(Duration::from_secs(2), || {
        counters.iter().all(|c| c.load(Ordering::Relaxed) > 0)
    }));

    // Stack-only snapshots inside the parked window: zero heap allocations, zero asserts until drop.
    let parked = ParkedThreads::suspend_others(0x1000, 16).expect("suspend_others");
    let stats = parked.stats();
    let frozen: [u64; 3] = std::array::from_fn(|i| counters[i].load(Ordering::Relaxed));
    thread::sleep(Duration::from_millis(15));
    let still_frozen: [u64; 3] = std::array::from_fn(|i| counters[i].load(Ordering::Relaxed));
    drop(parked);

    assert!(
        stats.parked >= 3,
        "expected >= 3 parked workers, got {stats:?}"
    );
    assert_eq!(frozen, still_frozen, "workers kept running while parked");

    assert!(
        wait_until(Duration::from_secs(2), || {
            counters
                .iter()
                .zip(still_frozen)
                .all(|(c, prev)| c.load(Ordering::Relaxed) > prev)
        }),
        "workers did not resume after ParkedThreads dropped"
    );

    stop.store(true, Ordering::Release);
    for w in workers {
        w.join().expect("join worker");
    }
}

#[test]
fn windows_park_handles_short_lived_exiting_threads() {
    let _serial = super::tests::test_lock();
    let _patch = super::windows::lock_patch();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_c = Arc::clone(&stop);
    let churn = thread::spawn(move || {
        while !stop_c.load(Ordering::Acquire) {
            let t = thread::spawn(|| {
                std::hint::black_box(42u32);
            });
            let _ = t.join();
        }
    });

    for _ in 0..20 {
        let parked = ParkedThreads::suspend_others(0x1000, 16).expect("suspend_others");
        drop(parked);
    }

    stop.store(true, Ordering::Release);
    churn.join().expect("join churn");
}

#[test]
fn windows_failed_get_thread_context_retries_and_fails_closed() {
    let _serial = super::tests::test_lock();

    struct CtxFailGuard;
    impl Drop for CtxFailGuard {
        fn drop(&mut self) {
            set_force_ctx_fail(false);
        }
    }

    let page = TrampolinePage::from_code(&SPIN_LOOP_CODE).expect("alloc page");
    let addr = page.as_ptr() as usize;

    let stop = Arc::new(AtomicBool::new(false));
    let ready = Arc::new(AtomicBool::new(false));
    let stop_c = Arc::clone(&stop);
    let ready_c = Arc::clone(&ready);
    let worker = thread::spawn(move || {
        ready_c.store(true, Ordering::Release);
        while !stop_c.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(1));
        }
    });
    assert!(wait_until(Duration::from_secs(2), || {
        ready.load(Ordering::Acquire)
    }));

    set_force_ctx_fail(true);
    let _guard = CtxFailGuard;
    // SAFETY: `addr` points to a mapped executable page.
    let res = unsafe { write_code(addr, &SAFE_RET_PATCH) };
    let attempts = last_park_attempts();
    drop(_guard);

    stop.store(true, Ordering::Release);
    worker.join().expect("join worker");

    assert!(
        matches!(res, Err(HookError::Busy { addr: a }) if a == addr),
        "failed GetThreadContext must retry and fail closed with Busy, got {res:?}"
    );
    assert_eq!(attempts, 8, "expected full 8 retry attempts on ctx failure");
    // SAFETY: `addr` is still mapped; bytes must remain untouched on fail-closed.
    let current = unsafe { std::slice::from_raw_parts(addr as *const u8, SPIN_LOOP_CODE.len()) };
    assert_eq!(current, &SPIN_LOOP_CODE, "bytes modified despite ctx fail");
}

#[test]
fn windows_am_i_last_thread_returns_false_with_sibling() {
    let _serial = super::tests::test_lock();
    let stop = Arc::new(AtomicBool::new(false));
    let ready = Arc::new(AtomicBool::new(false));
    let stop_c = Arc::clone(&stop);
    let ready_c = Arc::clone(&ready);
    let worker = thread::spawn(move || {
        ready_c.store(true, Ordering::Release);
        while !stop_c.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(1));
        }
    });
    assert!(wait_until(Duration::from_secs(2), || {
        ready.load(Ordering::Acquire)
    }));

    assert!(
        !am_i_last_thread(),
        "ThreadAmILastThread must return false while a sibling thread is alive"
    );

    stop.store(true, Ordering::Release);
    worker.join().expect("join worker");
}

#[test]
fn windows_no_heap_alloc_while_parked_under_heap_lock() {
    if std::env::var_os("PHENCORD_HEAPLOCK_CHILD").is_some() {
        let page = TrampolinePage::from_code(&SPIN_LOOP_CODE).expect("alloc page");
        let addr = page.as_ptr() as usize;
        // Warm `PARK_BUF` once before the heap-lock worker starts.
        // SAFETY: `addr` is a mapped executable page.
        unsafe { write_code(addr, &SPIN_LOOP_CODE) }.expect("warm write_code");

        let stop = Arc::new(AtomicBool::new(false));
        let locks = Arc::new(AtomicU64::new(0));
        let stop_c = Arc::clone(&stop);
        let locks_c = Arc::clone(&locks);
        let worker = thread::spawn(move || {
            // SAFETY: `GetProcessHeap` returns the default process heap valid for process life.
            let heap = unsafe { GetProcessHeap() };
            while !stop_c.load(Ordering::Acquire) {
                // SAFETY: Balanced `HeapLock`/`HeapUnlock` on the default process heap.
                unsafe {
                    if HeapLock(heap) != 0 {
                        locks_c.fetch_add(1, Ordering::Relaxed);
                        for _ in 0..400 {
                            std::hint::spin_loop();
                        }
                        HeapUnlock(heap);
                    }
                }
                thread::yield_now();
            }
        });

        assert!(wait_until(Duration::from_secs(2), || {
            locks.load(Ordering::Relaxed) >= 5
        }));

        for _ in 0..25 {
            // SAFETY: `addr` is a mapped executable page; zero Win32 heap allocs allowed inside park.
            unsafe { write_code(addr, &SPIN_LOOP_CODE) }.expect("write_code under HeapLock");
        }

        stop.store(true, Ordering::Release);
        worker.join().expect("join heap-lock worker");
        return;
    }

    let exe = std::env::current_exe().expect("current_exe");
    let mut child = Command::new(exe)
        .env("PHENCORD_HEAPLOCK_CHILD", "1")
        .args([
            "--exact",
            "memory::windows_threads_tests::windows_no_heap_alloc_while_parked_under_heap_lock",
            "--test-threads=1",
        ])
        .spawn()
        .expect("spawn heaplock child");

    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(st) = child.try_wait().expect("try_wait") {
            break Some(st);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let st = status.expect("child deadlocked on HeapLock while threads were parked");
    assert!(st.success(), "heaplock child failed with {st:?}");
}

#[test]
fn windows_spawning_threads_converge_during_park() {
    let _serial = super::tests::test_lock();
    let page = TrampolinePage::from_code(&SAFE_RET_PATCH).expect("alloc page");
    let addr = page.as_ptr() as usize;

    let stop = Arc::new(AtomicBool::new(false));
    let spawned = Arc::new(AtomicU64::new(0));
    let stop_c = Arc::clone(&stop);
    let spawned_c = Arc::clone(&spawned);
    let spawner = thread::spawn(move || {
        while !stop_c.load(Ordering::Acquire) {
            let t = thread::spawn(|| std::hint::black_box(99u32));
            let _ = t.join();
            spawned_c.fetch_add(1, Ordering::Relaxed);
            thread::sleep(Duration::from_millis(1));
        }
    });

    assert!(wait_until(Duration::from_secs(2), || {
        spawned.load(Ordering::Relaxed) >= 2
    }));

    for _ in 0..10 {
        // SAFETY: `addr` is a mapped executable page.
        unsafe { write_code(addr, &SAFE_RET_PATCH) }.expect("converge during spawns");
    }

    stop.store(true, Ordering::Release);
    spawner.join().expect("join spawner");
}
