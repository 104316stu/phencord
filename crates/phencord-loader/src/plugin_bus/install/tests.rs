//! Live hook of a stand-in for Discord's edit poll, which returns its result indirectly.

use std::ffi::c_void;
use std::sync::atomic::Ordering;

use super::{attach_edit_message_poll, ORIG_EDIT_MSG_POLL};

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
