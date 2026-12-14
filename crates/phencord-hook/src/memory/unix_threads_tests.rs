use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use super::unix_threads::{park_handler_addr, unacked_thread_timeouts, ParkedThreads};
use super::unix_threads_sys::{find_and_install_unused_rt_signal, get_errno, set_errno};

extern "C" fn dummy_existing_handler(
    _sig: libc::c_int,
    _info: *mut libc::siginfo_t,
    _uctx: *mut c_void,
) {
}

#[test]
fn signal_handler_acknowledges_waits_and_preserves_errno() {
    let _serial = super::tests::test_lock();
    let _patch = super::unix::lock_patch();
    let stop = Arc::new(AtomicBool::new(false));
    let counter = Arc::new(AtomicU64::new(0));
    let errno_clobbered = Arc::new(AtomicBool::new(false));

    let stop_c = Arc::clone(&stop);
    let counter_c = Arc::clone(&counter);
    let clobbered_c = Arc::clone(&errno_clobbered);
    let worker = thread::spawn(move || {
        set_errno(libc::ENOENT);
        while !stop_c.load(Ordering::Acquire) {
            if get_errno() != libc::ENOENT {
                clobbered_c.store(true, Ordering::Release);
            }
            counter_c.fetch_add(1, Ordering::Relaxed);
            std::hint::spin_loop();
        }
    });

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && counter.load(Ordering::Relaxed) == 0 {
        thread::sleep(Duration::from_millis(1));
    }

    // SAFETY: `0x1000` is outside worker PC; exercises signal ack, wait, release, and errno.
    let parked = unsafe { ParkedThreads::suspend_others(0x1000, 16) }.expect("suspend_others");
    assert!(
        parked.stats().parked >= 1,
        "expected signal handler to acknowledge worker, got {:?}",
        parked.stats()
    );
    let frozen = counter.load(Ordering::Relaxed);
    thread::sleep(Duration::from_millis(15));
    let still_frozen = counter.load(Ordering::Relaxed);
    drop(parked);

    assert_eq!(frozen, still_frozen, "worker kept executing while parked");

    let resume_deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < resume_deadline && counter.load(Ordering::Relaxed) == still_frozen {
        thread::sleep(Duration::from_millis(1));
    }
    assert!(
        counter.load(Ordering::Relaxed) > still_frozen,
        "worker did not resume after release"
    );

    stop.store(true, Ordering::Release);
    worker.join().expect("join worker");
    assert!(
        !errno_clobbered.load(Ordering::Acquire),
        "signal handler clobbered worker thread errno"
    );
}

#[test]
fn blocked_signal_thread_hits_bounded_timeout_and_records_counter() {
    let _serial = super::tests::test_lock();
    let _patch = super::unix::lock_patch();
    let ready = Arc::new(AtomicBool::new(false));
    let unblock = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));

    let ready_c = Arc::clone(&ready);
    let unblock_c = Arc::clone(&unblock);
    let done_c = Arc::clone(&done);
    let worker = thread::spawn(move || {
        // SAFETY: Block all RT signals on this worker thread to simulate a signal-blocking thread.
        unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            for s in libc::SIGRTMIN()..=libc::SIGRTMAX() {
                libc::sigaddset(&mut set, s);
            }
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
            ready_c.store(true, Ordering::Release);
            while !unblock_c.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(1));
            }
            // Unblock RT signals so any pending signal delivers after release; must not crash.
            libc::pthread_sigmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut());
        }
        done_c.store(true, Ordering::Release);
    });

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !ready.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(1));
    }
    assert!(ready.load(Ordering::Acquire));

    let before_timeouts = unacked_thread_timeouts();
    let t0 = Instant::now();
    // SAFETY: `0x1000` is outside worker PC; blocked worker must time out cleanly.
    let parked = unsafe { ParkedThreads::suspend_others(0x1000, 16) }.expect("suspend_others");
    let elapsed = t0.elapsed();
    let stats = parked.stats();
    drop(parked);

    unblock.store(true, Ordering::Release);
    worker.join().expect("join blocked worker");
    assert!(done.load(Ordering::Acquire));

    assert!(
        stats.timed_out >= 1,
        "expected >= 1 timed_out thread, got {stats:?}"
    );
    assert!(
        unacked_thread_timeouts() > before_timeouts,
        "expected UNACKED_THREAD_TIMEOUTS counter to increment"
    );
    assert!(
        elapsed < Duration::from_millis(500),
        "timeout wait was not properly bounded: {elapsed:?}"
    );
}

#[test]
fn signal_selection_does_not_clobber_existing_handler() {
    let _serial = super::tests::test_lock();
    let _patch = super::unix::lock_patch();
    let rtmin = libc::SIGRTMIN();
    let rtmax = libc::SIGRTMAX();
    assert!(rtmax - rtmin >= 3, "need at least 4 RT signals for test");
    let sig_taken = rtmin + 1;
    let sig_free = rtmin + 2;

    let sentinel = dummy_existing_handler as *const () as usize;
    // SAFETY: Install a temporary custom handler on `sig_taken`, verify selection skips it.
    unsafe {
        let mut act: libc::sigaction = std::mem::zeroed();
        act.sa_sigaction = sentinel;
        act.sa_flags = libc::SA_SIGINFO;
        libc::sigemptyset(&mut act.sa_mask);
        assert_eq!(libc::sigaction(sig_taken, &act, std::ptr::null_mut()), 0);

        let chosen = find_and_install_unused_rt_signal(&[sig_taken, sig_free], park_handler_addr());
        assert_eq!(chosen, Some(sig_free));

        let mut check: libc::sigaction = std::mem::zeroed();
        assert_eq!(libc::sigaction(sig_taken, std::ptr::null(), &mut check), 0);
        assert_eq!(
            check.sa_sigaction, sentinel,
            "existing handler on sig_taken was clobbered"
        );

        let mut dfl: libc::sigaction = std::mem::zeroed();
        dfl.sa_sigaction = libc::SIG_DFL;
        libc::sigemptyset(&mut dfl.sa_mask);
        let _ = libc::sigaction(sig_taken, &dfl, std::ptr::null_mut());
        let _ = libc::sigaction(sig_free, &dfl, std::ptr::null_mut());
    }
}
