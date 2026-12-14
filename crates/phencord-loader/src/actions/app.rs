//! Live Discord `App` pointer, `ActionSigs` live address table, GPUI `App` update wrapper,
//! Discord heap/ABI helpers, and signed-in account lookup.

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{PoisonError, RwLock};

use phencord_sigscan::ActionSigs;

use crate::gpui::SharedString;

/// Offset from `&App` back to `&AppCell` (`App - 0x70`).
const APP_CELL_BACK_OFF: usize = 0x70;
/// Offset from `&App` back to the `RefCell` borrow flag (`App - 8`, `i64`: `0` free, `-1` mut).
const BORROW_FLAG_BACK_OFF: usize = 8;
/// `ArcInner` / `RcBox` header size: `strong: usize` + `weak: usize`.
const RC_HEADER_BYTES: usize = 16;

/// Live runtime addresses and offsets resolved from `ActionSigs` + `base_live`.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ResolvedActions {
    pub app_borrow_mut: Option<usize>,
    pub app_finish_update: Option<usize>,
    pub app_guard_drop: Option<usize>,
    pub pending_updates_off: Option<usize>,
    pub location: Option<usize>,
    pub entity_map_read: Option<usize>,
    pub app_notify: Option<usize>,
    pub try_global_accounts: Option<usize>,
    pub first_account: Option<usize>,
    #[allow(dead_code)]
    pub shared_client: Option<usize>,
    pub account_key: Option<usize>,
    pub deep_link: Option<usize>,
    pub platform_state: Option<usize>,
    pub window_workspace: Option<usize>,
    pub entry_window_off: Option<usize>,
    pub composer_mention: Option<usize>,
    pub workspace_panes_off: Option<usize>,
    pub toast: Option<usize>,
    pub confirm: Option<usize>,
    pub clipboard_new_string: Option<usize>,
    pub write_to_clipboard: Option<usize>,
    pub task_detach: Option<usize>,
    pub open_url: Option<usize>,
    pub alloc: Option<usize>,
    pub dealloc: Option<usize>,
}

impl ResolvedActions {
    pub(super) fn from_sigs(base_live: usize, s: &ActionSigs) -> Self {
        let live = |rva: Option<u64>| rva.map(|r| base_live.wrapping_add(r as usize));
        Self {
            app_borrow_mut: live(s.app_borrow_mut_rva),
            app_finish_update: live(s.app_finish_update_rva),
            app_guard_drop: live(s.app_guard_drop_rva),
            pending_updates_off: s.pending_updates_off,
            location: live(s.location_rva),
            entity_map_read: live(s.entity_map_read_rva),
            app_notify: live(s.app_notify_rva),
            try_global_accounts: live(s.try_global_accounts_rva),
            first_account: live(s.first_account_rva),
            shared_client: live(s.shared_client_rva),
            account_key: live(s.account_key_rva),
            deep_link: live(s.deep_link_rva),
            platform_state: live(s.platform_state_rva),
            window_workspace: live(s.window_workspace_rva),
            entry_window_off: s.entry_window_off,
            composer_mention: live(s.composer_mention_rva),
            workspace_panes_off: s.workspace_panes_off,
            toast: live(s.toast_rva),
            confirm: live(s.confirm_rva),
            clipboard_new_string: live(s.clipboard_new_string_rva),
            write_to_clipboard: live(s.write_to_clipboard_rva),
            task_detach: live(s.task_detach_rva),
            open_url: live(s.open_url_rva),
            alloc: live(s.alloc_rva),
            dealloc: live(s.dealloc_rva),
        }
    }

    pub(super) fn has_update_wrapper(&self) -> bool {
        self.app_borrow_mut.is_some()
            && self.app_finish_update.is_some()
            && self.app_guard_drop.is_some()
            && self.pending_updates_off.is_some()
            && self.location.is_some()
    }
}

static ADDRS: RwLock<Option<ResolvedActions>> = RwLock::new(None);
static APP_PTR: AtomicUsize = AtomicUsize::new(0);

/// Registers validated live addresses from sigscan during loader bootstrap.
///
/// # Safety
/// Every RVA in `sigs` must come from a `ScanReport` of the current process image at `base_live`.
pub(super) unsafe fn init(base_live: usize, sigs: &ActionSigs) {
    let resolved = ResolvedActions::from_sigs(base_live, sigs);
    *ADDRS.write().unwrap_or_else(PoisonError::into_inner) = Some(resolved);
    log::info!(
        "actions: initialized ({}/25 addresses, wrapper={})",
        sigs.resolved_count(),
        resolved.has_update_wrapper(),
    );
}

pub(super) fn addrs() -> Option<ResolvedActions> {
    *ADDRS.read().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
pub(super) fn set_addrs_for_tests(val: Option<ResolvedActions>) {
    *ADDRS.write().unwrap_or_else(PoisonError::into_inner) = val;
}

#[cfg(test)]
pub(super) fn set_app_ptr_for_tests(ptr: usize) {
    APP_PTR.store(ptr, Ordering::Release);
}

/// Records the live `&App` pointer observed on every frame in `theme_hook::active_theme_detour`.
pub(crate) fn record_app_ptr(app: *const c_void) {
    let raw = app as usize;
    if raw < 0x10000 {
        return;
    }
    if APP_PTR.load(Ordering::Relaxed) != raw {
        APP_PTR.store(raw, Ordering::Release);
    }
    super::jobs::notify_app_ready();
}

pub(super) fn app_ptr() -> Option<usize> {
    let raw = APP_PTR.load(Ordering::Acquire);
    (raw >= 0x10000).then_some(raw)
}

/// Reads Discord's `AppCell` `RefCell` borrow flag at `[App - 8]`. `0` = free, `-1` = mutably borrowed.
pub(super) fn borrow_flag(app: usize) -> i64 {
    #[cfg(test)]
    if let Some(flag) = super::tests::fake_borrow_flag() {
        return flag;
    }
    if app < 0x10000 {
        return -1;
    }
    // SAFETY: `App` lives inside `RcBox<AppCell>` for the lifetime of the process; the `RefCell`
    // borrow flag is the `i64` immediately preceding `App` (`App - 8`).
    unsafe { *((app - BORROW_FLAG_BACK_OFF) as *const i64) }
}

/// Runs `f(app, addrs)` inside Discord's real GPUI `App` update wrapper (facts/actions.md 0.2):
/// checks `[App - 8] == 0`, calls `AppCell::borrow_mut`, increments `App::pending_updates`,
/// invokes `f`, calls `finish_update`, and drops the borrow guard.
pub(super) fn with_app_update<R>(f: impl FnOnce(usize, &ResolvedActions) -> R) -> Option<R> {
    let addrs = addrs()?;
    if !addrs.has_update_wrapper() {
        return None;
    }
    let app = app_ptr()?;
    if borrow_flag(app) != 0 {
        return None;
    }
    #[cfg(test)]
    if super::tests::intercept_update_wrapper() {
        return Some(f(app, &addrs));
    }
    let borrow_fn = addrs.app_borrow_mut?;
    let finish_fn = addrs.app_finish_update?;
    let drop_fn = addrs.app_guard_drop?;
    let pending_off = addrs.pending_updates_off?;
    let loc = addrs.location?;

    // SAFETY: Running on Discord's UI thread with `[App - 8] == 0`; `borrow_fn`, `finish_fn`,
    // `drop_fn`, `pending_off`, and `loc` were verified by sigscan for this process image.
    unsafe {
        let (borrowed_app, flag_ptr) = call_ret2_2(borrow_fn, app - APP_CELL_BACK_OFF, loc);
        let pending_ptr = (borrowed_app + pending_off) as *mut u64;
        *pending_ptr = (*pending_ptr).wrapping_add(1);

        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(borrowed_app, &addrs)));

        let finish: unsafe extern "C" fn(usize) = std::mem::transmute(finish_fn);
        finish(borrowed_app);

        let guard = [borrowed_app, flag_ptr];
        let drop_guard: unsafe extern "C" fn(*const [usize; 2]) = std::mem::transmute(drop_fn);
        drop_guard(&guard);

        match res {
            Ok(v) => Some(v),
            Err(_) => {
                log::error!("actions: panic inside App update wrapper (guard released)");
                None
            }
        }
    }
}

/// Rust `String` / `Vec<T>` layout inside Discord's heap (`{ cap, ptr, len }`).
#[repr(C)]
pub(super) struct DiscordString {
    pub cap: usize,
    pub ptr: *mut u8,
    pub len: usize,
}

impl DiscordString {
    pub(super) const fn empty() -> Self {
        Self {
            cap: 0,
            ptr: ptr::dangling_mut(),
            len: 0,
        }
    }
}

pub(super) unsafe fn discord_alloc(addrs: &ResolvedActions, size: usize, align: usize) -> Option<*mut u8> {
    let f = addrs.alloc?;
    if size == 0 {
        return Some(align as *mut u8);
    }
    // SAFETY: `f` is Discord's `__rust_alloc(size, align)` verified by sigscan.
    let p = unsafe {
        let alloc: unsafe extern "C" fn(usize, usize) -> *mut u8 = std::mem::transmute(f);
        alloc(size, align)
    };
    (!p.is_null()).then_some(p)
}

pub(super) unsafe fn discord_dealloc(
    addrs: &ResolvedActions,
    p: *mut u8,
    size: usize,
    align: usize,
) {
    if p.is_null() || size == 0 {
        return;
    }
    if let Some(f) = addrs.dealloc {
        // SAFETY: `f` is Discord's `__rust_dealloc(ptr, size, align)`; caller guarantees matching layout.
        unsafe {
            let dealloc: unsafe extern "C" fn(*mut u8, usize, usize) = std::mem::transmute(f);
            dealloc(p, size, align);
        }
    }
}

/// Allocates a `String` owned by Discord's allocator (`{ cap, ptr, len }`).
pub(super) unsafe fn discord_string_from_str(
    addrs: &ResolvedActions,
    s: &str,
) -> Option<DiscordString> {
    if s.is_empty() {
        return Some(DiscordString::empty());
    }
    // SAFETY: allocates `s.len()` bytes with align 1 from Discord's allocator and copies UTF-8 bytes.
    let ptr = unsafe { discord_alloc(addrs, s.len(), 1)? };
    // SAFETY: `ptr` is non-null with `s.len()` writable bytes.
    unsafe { ptr::copy_nonoverlapping(s.as_ptr(), ptr, s.len()) };
    Some(DiscordString {
        cap: s.len(),
        ptr,
        len: s.len(),
    })
}

/// Builds an owned GPUI `SharedString` that Discord can safely store and drop later (inline up to
/// 23 bytes, otherwise an `Arc<str>` allocated from Discord's allocator).
pub(super) unsafe fn discord_shared_string(
    addrs: &ResolvedActions,
    s: &str,
) -> Option<SharedString> {
    if let Some(inline) = SharedString::from_inline(s) {
        return Some(inline);
    }
    let total = (RC_HEADER_BYTES + s.len()).next_multiple_of(8);
    // SAFETY: allocates `ArcInner<str>` with align 8 from Discord's allocator.
    let p = unsafe { discord_alloc(addrs, total, 8)? };
    // SAFETY: `p` has `total` writable bytes aligned to 8 (`strong`, `weak`, then UTF-8 bytes).
    unsafe {
        p.cast::<usize>().write(1);
        p.add(8).cast::<usize>().write(1);
        ptr::copy_nonoverlapping(s.as_ptr(), p.add(RC_HEADER_BYTES), s.len());
    }
    Some(SharedString::from_arc_parts(p, s.len()))
}

/// Allocates `RcBox<u64> { strong: 1, weak: 1, value }` from Discord's allocator (24 bytes, align 8).
pub(super) unsafe fn discord_rc_box_u64(addrs: &ResolvedActions, value: u64) -> Option<*mut u8> {
    // SAFETY: allocates 24 bytes aligned to 8 from Discord's allocator.
    let p = unsafe { discord_alloc(addrs, 24, 8)? };
    // SAFETY: `p` has 24 writable bytes aligned to 8.
    unsafe {
        p.cast::<usize>().write(1);
        p.add(8).cast::<usize>().write(1);
        p.add(16).cast::<u64>().write(value);
    }
    Some(p)
}

/// Resolves `&Shared` of the first signed-in account, or `None` if signed out.
pub(super) unsafe fn first_account_shared(app: usize, addrs: &ResolvedActions) -> Option<usize> {
    let try_global = addrs.try_global_accounts?;
    let first_acct = addrs.first_account?;
    // SAFETY: `try_global` and `first_account` were located by sigscan and return 0 when absent.
    unsafe {
        let tg: unsafe extern "C" fn(usize) -> usize = std::mem::transmute(try_global);
        let accounts = tg(app);
        if accounts == 0 {
            return None;
        }
        let fa: unsafe extern "C" fn(usize) -> usize = std::mem::transmute(first_acct);
        let shared = fa(accounts);
        (shared != 0).then_some(shared)
    }
}

/// Calls a 1-arg Rust-ABI function returning two 64-bit words in `rax:rdx` (x64) / `x0:x1` (arm64).
pub(super) unsafe fn call_ret2_1(f: usize, a0: usize) -> (usize, usize) {
    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    unsafe {
        let (r0, r1): (usize, usize);
        std::arch::asm!(
            "sub rsp, 0x20",
            "call {f}",
            "add rsp, 0x20",
            f = in(reg) f,
            inout("rcx") a0 => _,
            lateout("rax") r0,
            lateout("rdx") r1,
            clobber_abi("win64"),
        );
        (r0, r1)
    }
    #[cfg(all(target_arch = "x86_64", not(target_os = "windows")))]
    unsafe {
        let (r0, r1): (usize, usize);
        std::arch::asm!(
            "call {f}",
            f = in(reg) f,
            inout("rdi") a0 => _,
            lateout("rax") r0,
            lateout("rdx") r1,
            clobber_abi("sysv64"),
        );
        (r0, r1)
    }
    #[cfg(target_arch = "aarch64")]
    unsafe {
        let (r0, r1): (usize, usize);
        std::arch::asm!(
            "blr {f}",
            f = in(reg) f,
            inout("x0") a0 => r0,
            lateout("x1") r1,
            clobber_abi("C"),
        );
        (r0, r1)
    }
}

/// Calls a 2-arg Rust-ABI function returning two 64-bit words in `rax:rdx` (x64) / `x0:x1` (arm64).
pub(super) unsafe fn call_ret2_2(f: usize, a0: usize, a1: usize) -> (usize, usize) {
    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    unsafe {
        let (r0, r1): (usize, usize);
        std::arch::asm!(
            "sub rsp, 0x20",
            "call {f}",
            "add rsp, 0x20",
            f = in(reg) f,
            inout("rcx") a0 => _,
            inout("rdx") a1 => r1,
            lateout("rax") r0,
            clobber_abi("win64"),
        );
        (r0, r1)
    }
    #[cfg(all(target_arch = "x86_64", not(target_os = "windows")))]
    unsafe {
        let (r0, r1): (usize, usize);
        std::arch::asm!(
            "call {f}",
            f = in(reg) f,
            inout("rdi") a0 => _,
            inout("rsi") a1 => _,
            lateout("rax") r0,
            lateout("rdx") r1,
            clobber_abi("sysv64"),
        );
        (r0, r1)
    }
    #[cfg(target_arch = "aarch64")]
    unsafe {
        let (r0, r1): (usize, usize);
        std::arch::asm!(
            "blr {f}",
            f = in(reg) f,
            inout("x0") a0 => r0,
            inout("x1") a1 => r1,
            clobber_abi("C"),
        );
        (r0, r1)
    }
}

/// Calls a 3-arg Rust-ABI function returning two 64-bit words in `rax:rdx` (x64) / `x0:x1` (arm64).
pub(super) unsafe fn call_ret2_3(f: usize, a0: usize, a1: usize, a2: usize) -> (usize, usize) {
    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    unsafe {
        let (r0, r1): (usize, usize);
        std::arch::asm!(
            "sub rsp, 0x20",
            "call {f}",
            "add rsp, 0x20",
            f = in(reg) f,
            inout("rcx") a0 => _,
            inout("rdx") a1 => r1,
            inout("r8") a2 => _,
            lateout("rax") r0,
            clobber_abi("win64"),
        );
        (r0, r1)
    }
    #[cfg(all(target_arch = "x86_64", not(target_os = "windows")))]
    unsafe {
        let (r0, r1): (usize, usize);
        std::arch::asm!(
            "call {f}",
            f = in(reg) f,
            inout("rdi") a0 => _,
            inout("rsi") a1 => _,
            inout("rdx") a2 => r1,
            lateout("rax") r0,
            clobber_abi("sysv64"),
        );
        (r0, r1)
    }
    #[cfg(target_arch = "aarch64")]
    unsafe {
        let (r0, r1): (usize, usize);
        std::arch::asm!(
            "blr {f}",
            f = in(reg) f,
            inout("x0") a0 => r0,
            inout("x1") a1 => r1,
            inout("x2") a2 => _,
            clobber_abi("C"),
        );
        (r0, r1)
    }
}

/// Calls an indirect-return (`sret`) function taking `(out, a0)` (`rcx`/`rdi` on x64, `x8` on arm64).
pub(super) unsafe fn call_sret_1(f: usize, out: *mut u8, a0: usize) {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        let func: unsafe extern "C" fn(*mut u8, usize) = std::mem::transmute(f);
        func(out, a0);
    }
    #[cfg(target_arch = "aarch64")]
    unsafe {
        std::arch::asm!(
            "blr {f}",
            f = in(reg) f,
            inout("x8") out => _,
            inout("x0") a0 => _,
            clobber_abi("C"),
        );
    }
}

/// Calls an indirect-return (`sret`) function taking `(out, a0, a1)` (`rcx`/`rdi` on x64, `x8` on arm64).
pub(super) unsafe fn call_sret_2(f: usize, out: *mut u8, a0: usize, a1: usize) {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        let func: unsafe extern "C" fn(*mut u8, usize, usize) = std::mem::transmute(f);
        func(out, a0, a1);
    }
    #[cfg(target_arch = "aarch64")]
    unsafe {
        std::arch::asm!(
            "blr {f}",
            f = in(reg) f,
            inout("x8") out => _,
            inout("x0") a0 => _,
            inout("x1") a1 => _,
            clobber_abi("C"),
        );
    }
}
