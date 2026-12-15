//! Live hook of a stand-in for Discord's edit poll, which returns its result indirectly.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use phencord_common::health::{self, HookState};
use phencord_hook::memory::TrampolinePage;
use phencord_sigscan::{ClientActionSigs, PluginHookSigs, PresenceLoopSigs};

use crate::plugin_bus::retry::{clear_caps_retry, wait_worker_idle};
use crate::plugin_bus::{
    attached_caps, init_plugin_hooks, presence_loop, set_active_caps, ATTACHED_CAPS,
    ORIG_AFK_DISCONNECT, ORIG_AFK_MOVE, ORIG_CALL_IDLE_POLL, ORIG_PRESENCE_UPDATE,
    PLUGIN_HOOK_TARGETS,
};
use crate::plugins::api::HookCaps;

use super::{
    attach_edit_message_poll, ensure_caps, BUS_HEALTH_REPORTED, DESIRED_CAPS, ORIG_EDIT_MSG_POLL,
};

#[cfg(target_arch = "aarch64")]
pub(in crate::plugin_bus) const RELOCATABLE_BUSY_STUB: [u8; 36] = [
    0xdf, 0x3f, 0x03, 0xd5, // +0:  isb
    0xdf, 0x3f, 0x03, 0xd5, // +4:  isb
    0xdf, 0x3f, 0x03, 0xd5, // +8:  isb
    0xdf, 0x3f, 0x03, 0xd5, // +12: isb
    0x22, 0x00, 0x80, 0x52, // +16: mov w2, #1
    0x22, 0xfc, 0x9f, 0x08, // +20: stlrb w2, [x1]
    0x02, 0xfc, 0xdf, 0x08, // +24: ldarb w2, [x0]
    0x22, 0xff, 0xff, 0x34, // +28: cbz w2, -28 (-> +0)
    0xc0, 0x03, 0x5f, 0xd6, // +32: ret
];

#[cfg(all(target_arch = "x86_64", unix))]
pub(in crate::plugin_bus) const RELOCATABLE_BUSY_STUB: [u8; 24] = [
    0xf3, 0x90, 0xf3, 0x90, 0xf3, 0x90, 0xf3, 0x90, // +0..+8:  pause x4
    0xf3, 0x90, 0xf3, 0x90, 0xf3, 0x90, // +8..+14: pause x3
    0xc6, 0x06, 0x01, // +14: mov byte ptr [rsi], 1
    0x80, 0x3f, 0x00, // +17: cmp byte ptr [rdi], 0
    0x74, 0xea, // +20: je -22 (-> +0)
    0xc3, 0x90, // +22: ret; nop
];

#[cfg(all(target_arch = "x86_64", windows))]
pub(in crate::plugin_bus) const RELOCATABLE_BUSY_STUB: [u8; 24] = [
    0xf3, 0x90, 0xf3, 0x90, 0xf3, 0x90, 0xf3, 0x90, // +0..+8:  pause x4
    0xf3, 0x90, 0xf3, 0x90, 0xf3, 0x90, // +8..+14: pause x3
    0xc6, 0x02, 0x01, // +14: mov byte ptr [rdx], 1
    0x80, 0x39, 0x00, // +17: cmp byte ptr [rcx], 0
    0x74, 0xea, // +20: je -22 (-> +0)
    0xc3, 0x90, // +22: ret; nop
];

pub(in crate::plugin_bus) struct BusyWorkers {
    stop: Arc<AtomicBool>,
    handles: Vec<thread::JoinHandle<()>>,
}

impl BusyWorkers {
    pub(in crate::plugin_bus) fn spawn(code_addr: usize, count: usize) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let mut entered = Vec::with_capacity(count);
        let mut handles = Vec::with_capacity(count);
        for _ in 0..count {
            let stop_c = Arc::clone(&stop);
            let ent = Arc::new(AtomicBool::new(false));
            let ent_c = Arc::clone(&ent);
            entered.push(ent);
            handles.push(thread::spawn(move || {
                // SAFETY: `code_addr` holds `RELOCATABLE_BUSY_STUB` on a live `TrampolinePage`.
                let stub: extern "C" fn(*const AtomicBool, *const AtomicBool) =
                    unsafe { std::mem::transmute(code_addr) };
                stub(Arc::as_ptr(&stop_c), Arc::as_ptr(&ent_c));
            }));
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !entered.iter().all(|e| e.load(Ordering::Acquire)) {
            thread::sleep(Duration::from_millis(1));
        }
        assert!(
            entered.iter().all(|e| e.load(Ordering::Acquire)),
            "busy workers did not enter stub"
        );
        Self { stop, handles }
    }
}

impl Drop for BusyWorkers {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
    }
}

/// 32 bytes, returned through the indirect-result register (`x8` on arm64, a hidden first
/// argument on x86-64), like `Poll<Result<..>>` of the edit poll.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PollOut {
    tag: u64,
    fut: u64,
    cx: u64,
    mix: u64,
}

#[inline(never)]
extern "C" fn fake_edit_poll(fut: *mut c_void, cx: *mut c_void) -> PollOut {
    let fut = std::hint::black_box(fut as u64);
    let cx = std::hint::black_box(cx as u64);
    PollOut {
        tag: 0xffff_fffe,
        fut,
        cx,
        mix: fut.rotate_left(7) ^ cx,
    }
}

#[test]
fn edit_poll_hook_keeps_the_indirect_result_register() {
    let poll: extern "C" fn(*mut c_void, *mut c_void) -> PollOut =
        std::hint::black_box(fake_edit_poll);
    let fut = 0x1111_2222_3333_4444_usize as *mut c_void;
    let cx = 0x5555_6666_7777_8888_usize as *mut c_void;
    let direct = poll(fut, cx);
    // SAFETY: `fake_edit_poll` is a live function with the edit poll ABI; the hook is detached
    // (original prologue restored) before the test returns.
    let hook = unsafe { attach_edit_message_poll(fake_edit_poll as *const () as usize) }
        .expect("attach edit poll hook");
    let hooked = poll(fut, cx);
    drop(hook);
    ORIG_EDIT_MSG_POLL.store(0, Ordering::Release);
    assert_eq!(hooked, direct);
    assert_eq!(poll(fut, cx), direct);
}

#[test]
fn companion_hooks_busy_retry_attaches_and_marks_active_only_when_complete() {
    let _theme_lock = crate::plugins::api::THEME_TEST_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    assert!(
        wait_worker_idle(Duration::from_secs(3)),
        "prior retry worker did not settle"
    );

    // Keep target pages alive until AFTER the cleanup guard drains the retry worker.
    let call_idle_page = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
    let afk_move_page = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
    let afk_disc_page = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
    let presence_page = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
    let idle_poll_page = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
    let note_act_page = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");
    let publish_page = TrampolinePage::from_code(&RELOCATABLE_BUSY_STUB).expect("alloc page");

    struct BusResetGuard;
    impl Drop for BusResetGuard {
        fn drop(&mut self) {
            clear_caps_retry();
            DESIRED_CAPS.store(0, Ordering::Release);
            *PLUGIN_HOOK_TARGETS
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
            let _ = wait_worker_idle(Duration::from_secs(3));
            ATTACHED_CAPS.store(0, Ordering::Release);
            BUS_HEALTH_REPORTED.store(false, Ordering::Release);
            ORIG_CALL_IDLE_POLL.store(0, Ordering::Release);
            ORIG_AFK_MOVE.store(0, Ordering::Release);
            ORIG_AFK_DISCONNECT.store(0, Ordering::Release);
            ORIG_PRESENCE_UPDATE.store(0, Ordering::Release);
            presence_loop::reset_for_tests();
            set_active_caps(HookCaps::NONE);
        }
    }
    let _reset = BusResetGuard;

    let sigs = PluginHookSigs {
        call_idle_poll_rva: Some(call_idle_page.as_ptr() as u64),
        presence_update_rva: Some(presence_page.as_ptr() as u64),
        client: ClientActionSigs {
            afk_move_rva: Some(afk_move_page.as_ptr() as u64),
            afk_disconnect_rva: Some(afk_disc_page.as_ptr() as u64),
            ..ClientActionSigs::default()
        },
        presence_loop: PresenceLoopSigs {
            idle_task_poll_rva: Some(idle_poll_page.as_ptr() as u64),
            idle_threshold_ms: Some(600_000),
            presence_publish_rva: Some(publish_page.as_ptr() as u64),
            note_activity_rva: Some(note_act_page.as_ptr() as u64),
        },
        ..PluginHookSigs::default()
    };

    // SAFETY: Every RVA is a live `TrampolinePage` address with `base_live = 0`.
    unsafe { init_plugin_hooks(0, &sigs) };

    // Keep companion hooks (`afk_move` and `idle_task_poll`) busy while primary hooks succeed.
    let afk_busy = BusyWorkers::spawn(afk_move_page.as_ptr() as usize, 6);
    let idle_busy = BusyWorkers::spawn(idle_poll_page.as_ptr() as usize, 6);

    ensure_caps(HookCaps::CALL_IDLE.union(HookCaps::PRESENCE));

    assert_ne!(
        ORIG_CALL_IDLE_POLL.load(Ordering::Acquire),
        0,
        "primary call_idle_poll hook should attach"
    );
    assert_ne!(
        ORIG_AFK_DISCONNECT.load(Ordering::Acquire),
        0,
        "uncontested afk_disconnect hook should attach"
    );
    assert_ne!(
        ORIG_PRESENCE_UPDATE.load(Ordering::Acquire),
        0,
        "primary presence_update hook should attach"
    );
    assert_ne!(
        presence_loop::orig_note_activity_for_tests(),
        0,
        "uncontested note_activity hook should attach"
    );
    assert_eq!(
        ORIG_AFK_MOVE.load(Ordering::Acquire),
        0,
        "busy companion afk_move must remain unattached while contested"
    );
    assert_eq!(
        presence_loop::orig_idle_poll_for_tests(),
        0,
        "busy companion idle_task_poll must remain unattached while contested"
    );

    let caps_while_busy = attached_caps();
    assert!(
        !caps_while_busy.contains(HookCaps::CALL_IDLE),
        "CALL_IDLE must not be marked attached while companion afk_move is Busy: {caps_while_busy:?}"
    );
    assert!(
        !caps_while_busy.contains(HookCaps::PRESENCE),
        "PRESENCE must not be marked attached while companion idle_task_poll is Busy: {caps_while_busy:?}"
    );
    assert_eq!(
        health::snapshot()
            .subsystems
            .get("plugin_bus")
            .map(|s| s.state),
        Some(HookState::Pending),
        "plugin_bus health must stay Pending while companion hooks await retry"
    );

    // Release the busy companions and let the real background `phencord-hook-retry` worker retry.
    drop(afk_busy);
    drop(idle_busy);

    assert!(
        wait_worker_idle(Duration::from_secs(3)),
        "background retry worker did not complete within 3s"
    );

    assert_ne!(
        ORIG_AFK_MOVE.load(Ordering::Acquire),
        0,
        "retry worker must attach companion afk_move once uncontested"
    );
    assert_ne!(
        presence_loop::orig_idle_poll_for_tests(),
        0,
        "retry worker must attach companion idle_task_poll once uncontested"
    );
    let caps_after = attached_caps();
    assert!(
        caps_after.contains(HookCaps::CALL_IDLE) && caps_after.contains(HookCaps::PRESENCE),
        "both CALL_IDLE and PRESENCE must be marked attached once all companions succeed: {caps_after:?}"
    );
    assert_eq!(
        health::snapshot()
            .subsystems
            .get("plugin_bus")
            .map(|s| s.state),
        Some(HookState::Active),
        "plugin_bus health must transition to Active once all companion hooks attach"
    );
}
