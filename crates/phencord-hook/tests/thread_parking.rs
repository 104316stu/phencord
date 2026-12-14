use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use phencord_hook::memory::{page_size, write_code, TrampolinePage};
use phencord_hook::HookError;

static TEST_SERIAL: Mutex<()> = Mutex::new(());

fn test_lock() -> MutexGuard<'static, ()> {
    TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(all(target_arch = "x86_64", windows))]
const SPIN_LOOP_CODE: [u8; 16] = [
    0xc6, 0x02, 0x01, // mov byte ptr [rdx], 1
    0x80, 0x39, 0x00, // cmp byte ptr [rcx], 0
    0x75, 0x04, // jne +4 -> ret
    0xf3, 0x90, // pause
    0xeb, 0xf7, // jmp -9 -> cmp
    0xc3, // ret
    0x90, 0x90, 0x90,
];

#[cfg(all(target_arch = "x86_64", unix))]
const SPIN_LOOP_CODE: [u8; 16] = [
    0xc6, 0x06, 0x01, // mov byte ptr [rsi], 1
    0x80, 0x3f, 0x00, // cmp byte ptr [rdi], 0
    0x75, 0x04, // jne +4 -> ret
    0xf3, 0x90, // pause
    0xeb, 0xf7, // jmp -9 -> cmp
    0xc3, // ret
    0x90, 0x90, 0x90,
];

#[cfg(target_arch = "x86_64")]
const SAFE_RET_PATCH: [u8; 16] = [0xc3; 16];

#[cfg(target_arch = "x86_64")]
const STRESS_CODE_A: [u8; 16] = [
    0xeb, 0x06, // jmp short +6 -> mov eax, 1
    0x0f, 0x0b, // ud2
    0x0f, 0x0b, // ud2
    0x0f, 0x0b, // ud2
    0xb8, 0x01, 0x00, 0x00, 0x00, // mov eax, 1
    0xc3, // ret
    0x90, 0x90,
];

#[cfg(target_arch = "x86_64")]
const STRESS_CODE_B: [u8; 16] = [
    0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, // nop x8
    0xb8, 0x02, 0x00, 0x00, 0x00, // mov eax, 2
    0xc3, // ret
    0x90, 0x90,
];

#[cfg(target_arch = "aarch64")]
const SPIN_LOOP_CODE: [u8; 24] = [
    0x22, 0x00, 0x80, 0x52, // mov w2, #1
    0x22, 0xfc, 0x9f, 0x08, // stlrb w2, [x1]
    0x02, 0xfc, 0xdf, 0x08, // ldarb w2, [x0]
    0x42, 0x00, 0x00, 0x35, // cbnz w2, +8 -> ret
    0xfe, 0xff, 0xff, 0x17, // b -8 -> ldarb
    0xc0, 0x03, 0x5f, 0xd6, // ret
];

#[cfg(target_arch = "aarch64")]
const SAFE_RET_PATCH: [u8; 24] = [
    0xc0, 0x03, 0x5f, 0xd6, 0xc0, 0x03, 0x5f, 0xd6, 0xc0, 0x03, 0x5f, 0xd6, 0xc0, 0x03, 0x5f,
    0xd6, 0xc0, 0x03, 0x5f, 0xd6, 0xc0, 0x03, 0x5f, 0xd6,
];

#[cfg(target_arch = "aarch64")]
const STRESS_CODE_A: [u8; 24] = [
    0x04, 0x00, 0x00, 0x14, // b +16 -> mov w0, #1
    0x00, 0x00, 0x20, 0xd4, // brk #0
    0x00, 0x00, 0x20, 0xd4, // brk #0
    0x00, 0x00, 0x20, 0xd4, // brk #0
    0x20, 0x00, 0x80, 0x52, // mov w0, #1
    0xc0, 0x03, 0x5f, 0xd6, // ret
];

#[cfg(target_arch = "aarch64")]
const STRESS_CODE_B: [u8; 24] = [
    0x1f, 0x20, 0x03, 0xd5, // nop
    0x1f, 0x20, 0x03, 0xd5, // nop
    0x1f, 0x20, 0x03, 0xd5, // nop
    0x1f, 0x20, 0x03, 0xd5, // nop
    0x40, 0x00, 0x80, 0x52, // mov w0, #2
    0xc0, 0x03, 0x5f, 0xd6, // ret
];

fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        thread::sleep(Duration::from_millis(1));
    }
    pred()
}

fn spawn_spin_worker(
    code_addr: usize,
) -> (
    Arc<AtomicBool>,
    Arc<AtomicBool>,
    Arc<AtomicBool>,
    thread::JoinHandle<()>,
) {
    let stop = Arc::new(AtomicBool::new(false));
    let entered = Arc::new(AtomicBool::new(false));
    let exited = Arc::new(AtomicBool::new(false));
    let stop_c = Arc::clone(&stop);
    let entered_c = Arc::clone(&entered);
    let exited_c = Arc::clone(&exited);

    let handle = thread::spawn(move || {
        // SAFETY: `code_addr` points to `SPIN_LOOP_CODE` on an executable `TrampolinePage`
        // matching `extern "C" fn(*const AtomicBool, *const AtomicBool)`.
        let spin_fn: extern "C" fn(*const AtomicBool, *const AtomicBool) =
            unsafe { std::mem::transmute(code_addr) };
        spin_fn(Arc::as_ptr(&stop_c), Arc::as_ptr(&entered_c));
        exited_c.store(true, Ordering::Release);
    });
    assert!(
        wait_until(Duration::from_secs(2), || entered.load(Ordering::Acquire)),
        "spin worker never entered executable page"
    );
    (stop, entered, exited, handle)
}

#[test]
fn write_code_detects_thread_spinning_in_target_range() {
    let _serial = test_lock();
    let page = TrampolinePage::from_code(&SPIN_LOOP_CODE).expect("alloc spin page");
    let addr = page.as_ptr() as usize;
    let (stop, _entered, exited, handle) = spawn_spin_worker(addr);

    let t0 = Instant::now();
    // SAFETY: `addr` points to a mapped executable page of at least `SAFE_RET_PATCH.len()` bytes.
    let res = unsafe { write_code(addr, &SAFE_RET_PATCH) };
    let elapsed = t0.elapsed();

    stop.store(true, Ordering::Release);
    let worker_exited = wait_until(Duration::from_secs(2), || exited.load(Ordering::Acquire));

    assert!(
        worker_exited,
        "spin worker stayed stuck (likely left suspended) after write_code returned"
    );
    handle.join().expect("join spin worker");

    assert!(
        matches!(res, Err(HookError::MemoryProtect { addr: err_addr, .. }) if err_addr == addr),
        "expected write_code to refuse patching over a live spinning thread, got {res:?}"
    );
    // SAFETY: `page` is still live and readable for `SPIN_LOOP_CODE.len()` bytes.
    let after = unsafe { std::slice::from_raw_parts(page.as_ptr(), SPIN_LOOP_CODE.len()) };
    assert_eq!(
        after, &SPIN_LOOP_CODE,
        "target code bytes must remain untouched when a thread is inside the patch range"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "retry bound took too long: {elapsed:?}"
    );
}

#[test]
fn write_code_resumes_all_threads_on_success_and_error() {
    let _serial = test_lock();
    let page = TrampolinePage::from_code(&SPIN_LOOP_CODE).expect("alloc spin page");
    let addr = page.as_ptr() as usize;
    let hb_stop = Arc::new(AtomicBool::new(false));

    let mut counters = Vec::new();
    let mut hb_handles = Vec::new();
    for _ in 0..4 {
        let stop_c = Arc::clone(&hb_stop);
        let ctr = Arc::new(AtomicU64::new(0));
        let ctr_c = Arc::clone(&ctr);
        counters.push(ctr);
        hb_handles.push(thread::spawn(move || {
            while !stop_c.load(Ordering::Acquire) {
                ctr_c.fetch_add(1, Ordering::Relaxed);
                thread::yield_now();
            }
        }));
    }

    let assert_all_advancing = |phase: &str| {
        let snap: Vec<u64> = counters.iter().map(|c| c.load(Ordering::Relaxed)).collect();
        let ok = wait_until(Duration::from_secs(2), || {
            counters
                .iter()
                .zip(&snap)
                .all(|(c, &prev)| c.load(Ordering::Relaxed) > prev)
        });
        assert!(ok, "one or more sibling threads stayed suspended after {phase}");
    };
    assert_all_advancing("initial startup");

    // 1) Error path: conflict retries exhausted while spin worker stays in target range.
    let (spin_stop, _entered, spin_exited, spin_handle) = spawn_spin_worker(addr);
    // SAFETY: `addr` points to a mapped executable page.
    let conflict_res = unsafe { write_code(addr, &SAFE_RET_PATCH) };
    spin_stop.store(true, Ordering::Release);
    assert!(
        wait_until(Duration::from_secs(2), || spin_exited.load(Ordering::Acquire)),
        "spin worker was left suspended after conflict error"
    );
    spin_handle.join().expect("join spin worker");
    assert!(conflict_res.is_err(), "expected conflict error, got {conflict_res:?}");
    assert_all_advancing("conflict error path");

    // 2) Error path: OS memory protection failure on unmapped address while threads are parked.
    let bad_addr = page_size();
    // SAFETY: Unmapped low address; VirtualProtect/mprotect returns error before any copy.
    let protect_err = unsafe { write_code(bad_addr, &[0x90; 4]) };
    assert!(
        matches!(protect_err, Err(HookError::MemoryProtect { .. })),
        "expected MemoryProtect on unmapped address, got {protect_err:?}"
    );
    assert_all_advancing("protection error path");

    // 3) Success path: normal write_code when no thread is in the target range.
    // SAFETY: `addr` points to a mapped executable page and spin worker has exited.
    unsafe { write_code(addr, &SAFE_RET_PATCH) }.expect("write_code on idle page");
    assert_all_advancing("success path");

    hb_stop.store(true, Ordering::Release);
    for h in hb_handles {
        h.join().expect("join heartbeat worker");
    }
}

#[test]
fn write_code_stress_concurrent_rewrites_never_crash() {
    let _serial = test_lock();
    let page = TrampolinePage::from_code(&STRESS_CODE_A).expect("alloc stress page");
    let addr = page.as_ptr() as usize;
    let stop = Arc::new(AtomicBool::new(false));
    let total_calls = Arc::new(AtomicU64::new(0));

    let mut workers = Vec::new();
    for _ in 0..4 {
        let stop_c = Arc::clone(&stop);
        let calls_c = Arc::clone(&total_calls);
        workers.push(thread::spawn(move || {
            // SAFETY: `addr` always holds either `STRESS_CODE_A` (returns 1) or `STRESS_CODE_B`
            // (returns 2), swapped only while all sibling threads are parked outside the range.
            let target_fn: extern "C" fn() -> u32 = unsafe { std::mem::transmute(addr) };
            while !stop_c.load(Ordering::Acquire) {
                let v = target_fn();
                assert!(v == 1 || v == 2, "corrupted return value {v} during concurrent rewrite");
                calls_c.fetch_add(1, Ordering::Relaxed);
            }
        }));
    }

    assert!(
        wait_until(Duration::from_secs(2), || total_calls.load(Ordering::Relaxed) > 0),
        "stress workers never started calling target function"
    );

    let mut successes = 0u32;
    let mut busy = 0u32;
    for i in 0..200u32 {
        let next = if i % 2 == 0 {
            &STRESS_CODE_B
        } else {
            &STRESS_CODE_A
        };
        // SAFETY: `addr` is a mapped executable page with enough bytes for `next`.
        match unsafe { write_code(addr, next) } {
            Ok(()) => successes += 1,
            Err(HookError::MemoryProtect { .. }) => busy += 1,
            Err(other) => panic!("unexpected hook error during stress test: {other}"),
        }
    }

    stop.store(true, Ordering::Release);
    for w in workers {
        w.join().expect("join stress worker");
    }

    assert!(
        successes >= 20,
        "expected at least 20 successful concurrent rewrites, got successes={successes} busy={busy}"
    );
    assert!(
        total_calls.load(Ordering::Relaxed) >= 1000,
        "stress workers barely ran"
    );
}
