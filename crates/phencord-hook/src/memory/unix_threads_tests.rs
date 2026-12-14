use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::tests::retry_tests::{spawn_spin_worker, wait_until, SAFE_RET_PATCH, SPIN_LOOP_CODE};
use super::unix_threads::ParkedThreads;
use super::unix_threads_proc::{
    parse_status_masks, parse_syscall_state, NonResponderState, ThreadComm,
};
use super::unix_threads_state::{active_park_signal, park_handler_addr};
use super::unix_threads_sys::{find_and_install_unused_rt_signal, get_errno, set_errno};
use crate::memory::{write_code, TrampolinePage};
use crate::HookError;

extern "C" fn dummy_existing_handler(
    _sig: libc::c_int,
    _info: *mut libc::siginfo_t,
    _uctx: *mut c_void,
) {
}

fn block_all_rt_signals() -> libc::sigset_t {
    // SAFETY: `sigset_t` is POD and initialized by `sigemptyset` before `pthread_sigmask`.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        for s in libc::SIGRTMIN()..=libc::SIGRTMAX() {
            libc::sigaddset(&mut set, s);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    }
}

fn unblock_sigset(set: &libc::sigset_t) {
    // SAFETY: `set` is an initialized `sigset_t`.
    unsafe {
        libc::pthread_sigmask(libc::SIG_UNBLOCK, set, std::ptr::null_mut());
    }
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

    assert!(wait_until(Duration::from_secs(2), || {
        counter.load(Ordering::Relaxed) > 0
    }));

    let parked = ParkedThreads::suspend_others(0x1000, 16).expect("suspend_others");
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
    assert!(
        wait_until(Duration::from_secs(2), || {
            counter.load(Ordering::Relaxed) > still_frozen
        }),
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
fn blocked_signal_sleeping_in_syscall_succeeds() {
    let _serial = super::tests::test_lock();
    let _patch = super::unix::lock_patch();

    let mut fds = [-1i32; 2];
    // SAFETY: `fds` is a valid 2-element array for `pipe`.
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    let (rfd, wfd) = (fds[0], fds[1]);

    let ready = Arc::new(AtomicBool::new(false));
    let ready_c = Arc::clone(&ready);
    let worker = thread::spawn(move || {
        let set = block_all_rt_signals();
        ready_c.store(true, Ordering::Release);
        let mut byte = 0u8;
        // SAFETY: `rfd` is a valid pipe read fd and `byte` is a writable stack buffer.
        let _ = unsafe { libc::read(rfd, (&mut byte as *mut u8).cast::<c_void>(), 1) };
        unblock_sigset(&set);
    });

    assert!(wait_until(Duration::from_secs(2), || {
        ready.load(Ordering::Acquire)
    }));
    thread::sleep(Duration::from_millis(5));

    let t0 = Instant::now();
    let parked = ParkedThreads::suspend_others(0x1000, 16).expect("syscall-blocked thread is safe");
    let elapsed = t0.elapsed();
    let stats = parked.stats();
    drop(parked);

    let wake = 1u8;
    // SAFETY: `wfd`/`rfd` are valid pipe fds closed once here.
    unsafe {
        let _ = libc::write(wfd, (&wake as *const u8).cast::<c_void>(), 1);
        libc::close(wfd);
        libc::close(rfd);
    }
    worker.join().expect("join blocked worker");

    assert!(
        stats.blocked_in_syscall >= 1,
        "expected >= 1 blocked_in_syscall thread, got {stats:?}"
    );
    assert!(
        elapsed < Duration::from_millis(500),
        "blocked-syscall classification took too long: {elapsed:?}"
    );
}

#[test]
fn blocked_signal_running_in_userspace_fails_closed() {
    let _serial = super::tests::test_lock();
    let page = TrampolinePage::from_code(&SPIN_LOOP_CODE).expect("alloc page");
    let addr = page.as_ptr() as usize;

    let stop = Arc::new(AtomicBool::new(false));
    let ready = Arc::new(AtomicBool::new(false));
    let stop_c = Arc::clone(&stop);
    let ready_c = Arc::clone(&ready);
    let worker = thread::spawn(move || {
        let set = block_all_rt_signals();
        ready_c.store(true, Ordering::Release);
        while !stop_c.load(Ordering::Acquire) {
            std::hint::spin_loop();
        }
        unblock_sigset(&set);
    });

    assert!(wait_until(Duration::from_secs(2), || {
        ready.load(Ordering::Acquire)
    }));

    // SAFETY: `addr` points to a mapped executable page.
    let res = unsafe { write_code(addr, &SAFE_RET_PATCH) };
    stop.store(true, Ordering::Release);
    worker.join().expect("join running blocked worker");

    assert!(
        matches!(res, Err(HookError::Busy { addr: a }) if a == addr),
        "running signal-blocking thread must fail closed with Busy, got {res:?}"
    );
    // SAFETY: `addr` is still mapped; verify bytes were NOT overwritten.
    let current = unsafe { std::slice::from_raw_parts(addr as *const u8, SPIN_LOOP_CODE.len()) };
    assert_eq!(current, &SPIN_LOOP_CODE, "bytes were torn on fail-closed");
}

#[test]
fn proc_status_and_syscall_parsers_cover_blocked_states() {
    let status = b"Name:\tpulse-mainloop\nState:\tS (sleeping)\nSigBlk:\tfffffffe7ffbfeff\nSigIgn:\t0000000000001000\n";
    let (comm, blk, ign) = parse_status_masks(status).expect("parse status");
    assert_eq!(comm.as_str(), "pulse-mainloop");
    assert_eq!(blk, 0xfffffffe_7ffbfeff);
    assert_eq!(ign, 0x1000);

    assert_eq!(
        parse_syscall_state(b"running\n", comm),
        NonResponderState::BlockedRunning
    );
    assert_eq!(
        parse_syscall_state(
            b"63 0x3 0xffffac61a0c0 0x1 0x0 0x0 0x0 0xffffac562500 0x7f0012345678\n",
            comm
        ),
        NonResponderState::BlockedInSyscall {
            pc: 0x7f00_1234_5678
        }
    );
    let mut expected_comm = ThreadComm::default();
    expected_comm.bytes[..14].copy_from_slice(b"pulse-mainloop");
    expected_comm.len = 14;
    assert_eq!(
        parse_syscall_state(b"-1 0x0 0x0\n", comm),
        NonResponderState::BlockedUnknown {
            comm: expected_comm
        }
    );
}

type SleeperGate = Arc<(Mutex<bool>, Condvar)>;

fn spawn_idle_sleepers(n: usize) -> (SleeperGate, Vec<thread::JoinHandle<()>>) {
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let mut sleepers = Vec::with_capacity(n);
    for _ in 0..n {
        let gate_c = Arc::clone(&gate);
        sleepers.push(thread::spawn(move || {
            let (lock, cv) = &*gate_c;
            let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !*done {
                done = cv.wait(done).unwrap_or_else(|e| e.into_inner());
            }
        }));
    }
    thread::sleep(Duration::from_millis(20));
    (gate, sleepers)
}

fn join_idle_sleepers(gate: SleeperGate, sleepers: Vec<thread::JoinHandle<()>>) {
    {
        let (lock, cv) = &*gate;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
        cv.notify_all();
    }
    for h in sleepers {
        h.join().expect("join sleeper");
    }
}

#[test]
fn many_idle_threads_and_spinner_fail_closed_fast() {
    let _serial = super::tests::test_lock();
    let (gate, sleepers) = spawn_idle_sleepers(60);

    let page = TrampolinePage::from_code(&SPIN_LOOP_CODE).expect("alloc spin page");
    let addr = page.as_ptr() as usize;
    let (stop, exited, spinner) = spawn_spin_worker(addr);

    let t0 = Instant::now();
    for i in 0..10 {
        // SAFETY: `addr` points to a mapped executable page.
        let res = unsafe { write_code(addr, &SAFE_RET_PATCH) };
        assert!(
            matches!(res, Err(HookError::Busy { addr: a }) if a == addr),
            "iteration {i}: write landed on spinner with 60 idle threads: {res:?}"
        );
    }
    let elapsed = t0.elapsed();

    stop.store(true, Ordering::Release);
    assert!(wait_until(Duration::from_secs(2), || {
        exited.load(Ordering::Acquire)
    }));
    spinner.join().expect("join spinner");
    join_idle_sleepers(gate, sleepers);

    assert!(
        elapsed < Duration::from_secs(3),
        "10 busy writes with 60 idle threads took too long: {elapsed:?}"
    );
}

#[test]
fn many_idle_threads_succeed_without_starvation() {
    let _serial = super::tests::test_lock();
    let (gate, sleepers) = spawn_idle_sleepers(120);

    let page = TrampolinePage::from_code(&SAFE_RET_PATCH).expect("alloc page");
    let addr = page.as_ptr() as usize;

    let t0 = Instant::now();
    for i in 0..10 {
        // SAFETY: `addr` points to a mapped executable page with zero threads inside it.
        let res = unsafe { write_code(addr, &SAFE_RET_PATCH) };
        assert!(
            res.is_ok(),
            "iteration {i}: write_code starved with 120 idle threads: {res:?}"
        );
    }
    let elapsed = t0.elapsed();
    join_idle_sleepers(gate, sleepers);

    assert!(
        elapsed < Duration::from_millis(200),
        "10 writes with 120 idle threads exceeded 200 ms (spin starvation?): {elapsed:?}"
    );
}

#[test]
fn clobbered_signal_handler_is_detected_and_not_sent() {
    let _serial = super::tests::test_lock();
    let _patch = super::unix::lock_patch();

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

    let parked1 = ParkedThreads::suspend_others(0x1000, 16).expect("initial park");
    drop(parked1);
    let sig1 = active_park_signal();
    assert!(sig1 > 0, "expected active park signal, got {sig1}");

    // Reset the cached signal to SIG_DFL externally; next park must NOT send `sig1`!
    // SAFETY: Setting `sig1` to `SIG_DFL` simulates an external library clobbering our handler.
    unsafe {
        let mut dfl: libc::sigaction = std::mem::zeroed();
        dfl.sa_sigaction = libc::SIG_DFL;
        libc::sigemptyset(&mut dfl.sa_mask);
        assert_eq!(libc::sigaction(sig1, &dfl, std::ptr::null_mut()), 0);
    }

    let parked2 = ParkedThreads::suspend_others(0x1000, 16).expect("reselected park");
    let stats2 = parked2.stats();
    drop(parked2);

    stop.store(true, Ordering::Release);
    worker.join().expect("join worker");

    let sig2 = active_park_signal();
    assert!(
        sig2 > 0 && sig2 != sig1,
        "expected switch from clobbered signal {sig1}, got {sig2}"
    );
    assert!(stats2.parked >= 1, "expected parked >= 1, got {stats2:?}");
}

#[test]
fn emfile_proc_open_failure_fails_closed() {
    let _serial = super::tests::test_lock();
    let _patch = super::unix::lock_patch();

    struct NofileGuard(libc::rlimit);
    impl Drop for NofileGuard {
        fn drop(&mut self) {
            // SAFETY: Restoring previously queried valid `RLIMIT_NOFILE`.
            unsafe {
                libc::setrlimit(libc::RLIMIT_NOFILE, &self.0);
            }
        }
    }

    // SAFETY: Querying and temporarily lowering soft `RLIMIT_NOFILE` while keeping `rlim_max`.
    let orig = unsafe {
        let mut rlim: libc::rlimit = std::mem::zeroed();
        assert_eq!(libc::getrlimit(libc::RLIMIT_NOFILE, &mut rlim), 0);
        rlim
    };
    let guard = NofileGuard(orig);
    let low = libc::rlimit {
        rlim_cur: 0,
        rlim_max: orig.rlim_max,
    };
    // SAFETY: `rlim_cur = 0 <= rlim_max` forces `open("/proc/self/task")` to fail with `EMFILE`.
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &low) }, 0);

    let res = ParkedThreads::suspend_others(0x1000, 16);
    drop(guard);

    assert!(
        matches!(res, Err(HookError::Busy { addr: 0x1000 })),
        "EMFILE opening /proc/self/task must fail closed, got {res:?}"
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

        let chosen =
            find_and_install_unused_rt_signal(&[sig_taken, sig_free], park_handler_addr(), 0);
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

#[test]
fn read_pipe_restarts_under_sa_restart() {
    let _serial = super::tests::test_lock();
    let _patch = super::unix::lock_patch();

    let mut fds = [-1i32; 2];
    // SAFETY: `fds` is a valid 2-element array for `pipe`.
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    let (rfd, wfd) = (fds[0], fds[1]);

    let ready = Arc::new(AtomicBool::new(false));
    let ready_c = Arc::clone(&ready);
    let reader = thread::spawn(move || {
        ready_c.store(true, Ordering::Release);
        let mut byte = 0u8;
        // SAFETY: `rfd` is a valid pipe read fd and `byte` is a writable stack buffer.
        let n = unsafe { libc::read(rfd, (&mut byte as *mut u8).cast::<c_void>(), 1) };
        (n, byte)
    });

    assert!(wait_until(Duration::from_secs(2), || {
        ready.load(Ordering::Acquire)
    }));
    thread::sleep(Duration::from_millis(5));

    for _ in 0..5 {
        let parked = ParkedThreads::suspend_others(0x1000, 16).expect("park over pipe read");
        drop(parked);
    }

    let wake = 0x5au8;
    // SAFETY: `wfd`/`rfd` are valid pipe fds closed once here.
    unsafe {
        assert_eq!(libc::write(wfd, (&wake as *const u8).cast::<c_void>(), 1), 1);
        libc::close(wfd);
    }
    let (n, byte) = reader.join().expect("join pipe reader");
    // SAFETY: `rfd` is closed once after reader exits.
    unsafe {
        libc::close(rfd);
    }
    assert_eq!(n, 1, "read(pipe) should restart cleanly under SA_RESTART");
    assert_eq!(byte, wake);
}

#[test]
fn concurrent_thread_spawns_converge() {
    let _serial = super::tests::test_lock();
    let _patch = super::unix::lock_patch();

    let stop = Arc::new(AtomicBool::new(false));
    let stop_c = Arc::clone(&stop);
    let spawner = thread::spawn(move || {
        while !stop_c.load(Ordering::Acquire) {
            let t = thread::spawn(|| std::hint::black_box(7u32));
            let _ = t.join();
            thread::sleep(Duration::from_millis(2));
        }
    });

    for _ in 0..10 {
        let parked = ParkedThreads::suspend_others(0x1000, 16).expect("converge with spawner");
        drop(parked);
    }

    stop.store(true, Ordering::Release);
    spawner.join().expect("join spawner");
}
