use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use super::windows_threads::ParkedThreads;

#[test]
fn windows_park_freezes_workers_until_drop() {
    let _serial = super::tests::test_lock();
    let _patch = super::windows::lock_patch();
    let stop = Arc::new(AtomicBool::new(false));
    let mut counters = Vec::new();
    let mut workers = Vec::new();
    for _ in 0..3 {
        let stop_c = Arc::clone(&stop);
        let ctr = Arc::new(AtomicU64::new(0));
        let ctr_c = Arc::clone(&ctr);
        counters.push(ctr);
        workers.push(thread::spawn(move || {
            while !stop_c.load(Ordering::Acquire) {
                ctr_c.fetch_add(1, Ordering::Relaxed);
                thread::yield_now();
            }
        }));
    }

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !counters.iter().all(|c| c.load(Ordering::Relaxed) > 0) {
        thread::sleep(Duration::from_millis(1));
    }

    // SAFETY: Target address `0x1000` is outside any worker PC; verifies parking freezes workers.
    let parked = unsafe { ParkedThreads::suspend_others(0x1000, 16) }.expect("suspend_others");
    assert!(
        parked.stats().parked >= 3,
        "expected >= 3 parked workers, got {:?}",
        parked.stats()
    );
    let frozen: Vec<u64> = counters.iter().map(|c| c.load(Ordering::Relaxed)).collect();
    thread::sleep(Duration::from_millis(15));
    let still_frozen: Vec<u64> = counters.iter().map(|c| c.load(Ordering::Relaxed)).collect();
    drop(parked);

    assert_eq!(frozen, still_frozen, "workers kept running while parked");

    let resume_deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < resume_deadline
        && !counters
            .iter()
            .zip(&still_frozen)
            .all(|(c, &prev)| c.load(Ordering::Relaxed) > prev)
    {
        thread::sleep(Duration::from_millis(1));
    }
    assert!(
        counters
            .iter()
            .zip(&still_frozen)
            .all(|(c, &prev)| c.load(Ordering::Relaxed) > prev),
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
        // SAFETY: `0x1000` is outside worker PCs; exercises snapshot/open/suspend races.
        let parked = unsafe { ParkedThreads::suspend_others(0x1000, 16) }.expect("suspend_others");
        drop(parked);
    }

    stop.store(true, Ordering::Release);
    churn.join().expect("join churn");
}
