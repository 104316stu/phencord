use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use super::tests::retry_tests::{spawn_spin_worker, wait_until, SAFE_RET_PATCH, SPIN_LOOP_CODE};
use super::unix_threads_proc::{
    parse_status_masks, parse_syscall_state, NonResponderState, ThreadComm,
};
use super::unix_threads_state::set_after_claim_hook;
use super::unix_threads_sys::sleep_micros;
use crate::memory::{write_code, TrampolinePage};
use crate::HookError;

struct SpinGuard {
    stop: Arc<AtomicBool>,
    exited: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl SpinGuard {
    fn spawn(addr: usize) -> Self {
        let (stop, exited, handle) = spawn_spin_worker(addr);
        Self {
            stop,
            exited,
            handle: Some(handle),
        }
    }
}

impl Drop for SpinGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = wait_until(Duration::from_secs(2), || {
            self.exited.load(Ordering::Acquire)
        });
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn delay_after_claim_5ms() {
    sleep_micros(5_000);
}

#[test]
fn pc_published_before_slot_parked_under_handler_delay() {
    let _serial = super::tests::test_lock();
    struct ClaimHookGuard;
    impl Drop for ClaimHookGuard {
        fn drop(&mut self) {
            set_after_claim_hook(None);
        }
    }

    let page = TrampolinePage::from_code(&SPIN_LOOP_CODE).expect("alloc spin page");
    let addr = page.as_ptr() as usize;
    let _spinner = SpinGuard::spawn(addr);

    set_after_claim_hook(Some(delay_after_claim_5ms));
    let _hook_guard = ClaimHookGuard;

    for i in 0..3 {
        // SAFETY: `addr` points to our mapped executable page with a live spinning worker.
        let res = unsafe { write_code(addr, &SAFE_RET_PATCH) };
        assert!(
            matches!(res, Err(HookError::Busy { addr: a }) if a == addr),
            "iter {i}: patcher read unpublished pc==0 and overwrote spinning worker: {res:?}"
        );
        // SAFETY: `addr` stays mapped while `page` is alive.
        let live = unsafe { std::slice::from_raw_parts(addr as *const u8, SPIN_LOOP_CODE.len()) };
        assert_eq!(live, &SPIN_LOOP_CODE, "iter {i}: target bytes were torn");
    }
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
    assert_eq!(
        parse_syscall_state(b"-1 0x7fff12340000 0x7f00abcdef00\n", comm),
        NonResponderState::BlockedInSyscall {
            pc: 0x7f00_abcd_ef00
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
    assert_eq!(
        parse_syscall_state(b"-1\n", comm),
        NonResponderState::BlockedUnknown {
            comm: expected_comm
        }
    );
}
