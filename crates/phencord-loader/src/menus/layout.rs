//! Memory layouts, Discord-allocator `SharedString`/`RcBox` helpers, aligned item buffers, and
//! static vtables for Discord Phoenix's two native context-menu pipelines:
//! - Pipeline 1: `app_api::menu::MenuItem::Action` (`0x210` bytes, align 8)
//! - Pipeline 2: `leyline::hosted::menu::Menu` (`0xB0`), `MenuItem` (`0xE0`), `RowData` (`0x178`)

use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{fence, AtomicUsize, Ordering};

use crate::gpui::SharedString;

use super::registry::{self, PreparedMenuItem};

pub(super) const APP_ITEM_SIZE: usize = 0x210;
pub(super) const HOSTED_ITEM_SIZE: usize = 0xE0;
pub(super) const ROW_DATA_SIZE: usize = 0x178;
const RC_HEADER_SIZE: usize = 16;

/// 8-byte-aligned buffer matching `app_api::menu::MenuItem` (`0x210` bytes, align 8) so typed
/// pointer writes and `&[MenuItem]` slices always satisfy Rust alignment invariants.
#[repr(C, align(8))]
#[derive(Clone, Copy)]
pub(super) struct AppMenuItemBuf(pub(super) [u8; APP_ITEM_SIZE]);

impl AppMenuItemBuf {
    pub(super) const fn zeroed() -> Self {
        Self([0u8; APP_ITEM_SIZE])
    }
    pub(super) fn as_ptr(&self) -> *const u8 {
        self.0.as_ptr()
    }
    pub(super) fn as_mut_ptr(&mut self) -> *mut u8 {
        self.0.as_mut_ptr()
    }
}

/// 8-byte-aligned buffer matching `leyline::hosted::menu::MenuItem` (`0xE0` bytes, align 8).
#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct HostedMenuItemBuf([u8; HOSTED_ITEM_SIZE]);

type AllocFn = unsafe extern "C" fn(usize, usize) -> *mut u8;
type DeallocFn = unsafe extern "C" fn(*mut u8, usize, usize);

static DISCORD_ALLOC: AtomicUsize = AtomicUsize::new(0);
static DISCORD_DEALLOC: AtomicUsize = AtomicUsize::new(0);

/// Sets Discord's `__rust_alloc` and `__rust_dealloc` function addresses for menu allocations.
///
/// # Safety
/// Both addresses must be valid Discord allocator entry points matching `(size, align) -> *mut u8`
/// and `(*mut u8, size, align)` in the current process.
pub(super) unsafe fn set_allocator(alloc: usize, dealloc: usize) {
    DISCORD_ALLOC.store(alloc, Ordering::Release);
    DISCORD_DEALLOC.store(dealloc, Ordering::Release);
}

/// Allocates `size` bytes aligned to `align` from Discord's heap.
pub(super) fn discord_alloc(size: usize, align: usize) -> Option<*mut u8> {
    let f = DISCORD_ALLOC.load(Ordering::Acquire);
    if f == 0 || size == 0 {
        return None;
    }
    // SAFETY: `f` is Discord's `__rust_alloc` installed by `set_allocator` for valid `(size, align)`.
    let ptr = unsafe { std::mem::transmute::<usize, AllocFn>(f)(size, align) };
    (!ptr.is_null()).then_some(ptr)
}

/// Frees memory previously obtained from [`discord_alloc`] with the exact same `(size, align)`.
///
/// # Safety
/// `ptr` must have been returned by `discord_alloc(size, align)` and must not be used afterward.
pub(super) unsafe fn discord_dealloc(ptr: *mut u8, size: usize, align: usize) {
    let f = DISCORD_DEALLOC.load(Ordering::Acquire);
    if f != 0 && !ptr.is_null() {
        // SAFETY: `f` is Discord's `__rust_dealloc`; caller upholds layout and uniqueness.
        unsafe { std::mem::transmute::<usize, DeallocFn>(f)(ptr, size, align) };
    }
}

const fn arc_str_size(len: usize) -> usize {
    (RC_HEADER_SIZE + len).next_multiple_of(8)
}

/// Builds an owned `SharedString` (inline when `<= 23` bytes, else `Arc<str>` on Discord's heap).
pub(super) fn owned_shared_string(s: &str) -> Option<SharedString> {
    if let Some(inline) = SharedString::from_inline(s) {
        return Some(inline);
    }
    let ptr = discord_alloc(arc_str_size(s.len()), 8)?;
    // SAFETY: `ptr` is a fresh `arc_str_size(len)`-byte, 8-byte-aligned buffer from Discord's heap.
    unsafe {
        ptr.cast::<usize>().write(1);
        ptr.add(8).cast::<usize>().write(1);
        std::ptr::copy_nonoverlapping(s.as_ptr(), ptr.add(RC_HEADER_SIZE), s.len());
    }
    Some(SharedString::from_arc_parts(ptr, s.len()))
}

/// Writes an owned `SharedString` to `dst` (24 bytes).
///
/// # Safety
/// `dst` must point to 24 writable bytes.
unsafe fn write_shared_string(dst: *mut u8, ss: SharedString) {
    // SAFETY: caller guarantees 24 writable bytes; `SharedString` is `#[repr(C, align(8))]` (24 B).
    unsafe {
        std::ptr::copy_nonoverlapping((&raw const ss).cast::<u8>(), dst, 24);
    }
}

/// Drops one local reference to a `SharedString` created via [`owned_shared_string`].
///
/// # Safety
/// `ss` must point to a valid 24-byte `SharedString` whose local ownership is being released.
pub(super) unsafe fn drop_owned_shared_string(ss: *const u8) {
    // SAFETY: caller guarantees `ss` points at a valid 24-byte `SharedString`.
    let (tag, inner, len) = unsafe {
        (
            *ss,
            ss.add(8).cast::<*mut u8>().read_unaligned(),
            ss.add(16).cast::<usize>().read_unaligned(),
        )
    };
    if tag != SharedString::ARC || inner.is_null() {
        return;
    }
    // SAFETY: `inner` is a live `ArcInner<str>` with atomic strong/weak counts at `+0` and `+8`.
    let (strong, weak) = unsafe {
        (
            &*inner.cast::<AtomicUsize>(),
            &*inner.add(8).cast::<AtomicUsize>(),
        )
    };
    if strong.fetch_sub(1, Ordering::Release) != 1 {
        return;
    }
    fence(Ordering::Acquire);
    if weak.fetch_sub(1, Ordering::Release) != 1 {
        return;
    }
    fence(Ordering::Acquire);
    // SAFETY: final ref dropped; `inner` came from `discord_alloc(arc_str_size(len), 8)`.
    unsafe { discord_dealloc(inner, arc_str_size(len), 8) };
}

/// Reads a Discord `gpui::SharedString` (24 bytes) without taking ownership.
///
/// # Safety
/// `p` must be null or point to a valid live 24-byte `SharedString`.
pub(super) unsafe fn read_shared_str<'a>(p: *const u8) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    // SAFETY: caller guarantees `p` is a live `SharedString`.
    unsafe {
        let tag = *p;
        let (ptr, len) = match tag {
            0..=0x17 => (p.add(1), tag as usize),
            0x18 => (
                p.add(8).cast::<*const u8>().read_unaligned(),
                p.add(16).cast::<usize>().read_unaligned(),
            ),
            0x19 => {
                let inner = p.add(8).cast::<*const u8>().read_unaligned();
                if (inner as usize) <= 0x10000 {
                    return None;
                }
                (
                    inner.add(RC_HEADER_SIZE),
                    p.add(16).cast::<usize>().read_unaligned(),
                )
            }
            _ => return None,
        };
        if len == 0 {
            return Some("");
        }
        if (ptr as usize) <= 0x10000 || len > 64 * 1024 {
            return None;
        }
        std::str::from_utf8(std::slice::from_raw_parts(ptr, len)).ok()
    }
}

/// Payload stored inside Discord's `RcBox<MenuActionPayload>` (`size = 8`, `align = 8`).
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct MenuActionPayload {
    pub(super) slot_id: u64,
}

const RC_PAYLOAD_SIZE: usize = RC_HEADER_SIZE + std::mem::size_of::<MenuActionPayload>();
const RC_PAYLOAD_ALIGN: usize = 8;

/// Allocates an `RcBox<MenuActionPayload>` (`strong = 1`, `weak = 1`) on Discord's heap.
fn alloc_action_rc(slot_id: u64) -> Option<*mut u8> {
    let ptr = discord_alloc(RC_PAYLOAD_SIZE, RC_PAYLOAD_ALIGN)?;
    // SAFETY: `ptr` is a fresh 24-byte, 8-byte-aligned buffer for `{ strong, weak, slot_id }`.
    unsafe {
        ptr.cast::<usize>().write(1);
        ptr.add(8).cast::<usize>().write(1);
        ptr.add(RC_HEADER_SIZE)
            .cast::<MenuActionPayload>()
            .write(MenuActionPayload { slot_id });
    }
    Some(ptr)
}

/// Drops one local strong reference to an `RcBox<MenuActionPayload>` created by [`alloc_action_rc`].
///
/// # Safety
/// `rc_ptr` must be a live `RcBox<MenuActionPayload>` from [`alloc_action_rc`] used on the UI thread.
pub(super) unsafe fn release_local_action_rc(rc_ptr: *mut u8) {
    if rc_ptr.is_null() {
        return;
    }
    // SAFETY: `rc_ptr` holds non-atomic `Rc` strong/weak `usize` counts at `+0` and `+8`.
    unsafe {
        let strong_ptr = rc_ptr.cast::<usize>();
        let strong = (*strong_ptr).saturating_sub(1);
        *strong_ptr = strong;
        if strong != 0 {
            return;
        }
        menu_action_drop(rc_ptr.add(RC_HEADER_SIZE));
        let weak_ptr = rc_ptr.add(8).cast::<usize>();
        let weak = (*weak_ptr).saturating_sub(1);
        *weak_ptr = weak;
        if weak == 0 {
            discord_dealloc(rc_ptr, RC_PAYLOAD_SIZE, RC_PAYLOAD_ALIGN);
        }
    }
}

unsafe extern "C" fn menu_action_drop(data: *mut u8) {
    if data.is_null() {
        return;
    }
    // SAFETY: Discord invokes vtable `drop_in_place` with `rc_ptr + 16`, pointing to `MenuActionPayload`.
    let payload = unsafe { data.cast::<MenuActionPayload>().read() };
    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
        registry::release_slot(payload.slot_id);
    }));
}

unsafe extern "C" fn app_menu_call(data: *const u8, _window: *mut u8, _app: *mut u8) {
    if data.is_null() {
        return;
    }
    // SAFETY: Discord invokes Pipeline 1 `Fn(&mut Window, &mut App)` with a live `MenuActionPayload`.
    let payload = unsafe { data.cast::<MenuActionPayload>().read() };
    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
        registry::invoke_slot(payload.slot_id);
    }));
}

unsafe extern "C" fn hosted_menu_call(
    data: *const u8,
    _event: *const u8,
    _window: *mut u8,
    _app: *mut u8,
) {
    if data.is_null() {
        return;
    }
    // SAFETY: Discord invokes Pipeline 2 `Fn(&MenuActionEvent, &mut Window, &mut App)` with a live payload.
    let payload = unsafe { data.cast::<MenuActionPayload>().read() };
    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
        registry::invoke_slot(payload.slot_id);
    }));
}

#[repr(C)]
pub(super) struct AppActionFnVtable {
    pub(super) drop_fn: unsafe extern "C" fn(*mut u8),
    pub(super) size: usize,
    pub(super) align: usize,
    pub(super) call_once: unsafe extern "C" fn(*const u8, *mut u8, *mut u8),
    pub(super) call_mut: unsafe extern "C" fn(*const u8, *mut u8, *mut u8),
    pub(super) call: unsafe extern "C" fn(*const u8, *mut u8, *mut u8),
}

pub(super) static APP_MENU_VT: AppActionFnVtable = AppActionFnVtable {
    drop_fn: menu_action_drop,
    size: std::mem::size_of::<MenuActionPayload>(),
    align: std::mem::align_of::<MenuActionPayload>(),
    call_once: app_menu_call,
    call_mut: app_menu_call,
    call: app_menu_call,
};

#[repr(C)]
pub(super) struct HostedActionFnVtable {
    pub(super) drop_fn: unsafe extern "C" fn(*mut u8),
    pub(super) size: usize,
    pub(super) align: usize,
    pub(super) call_once: unsafe extern "C" fn(*const u8, *const u8, *mut u8, *mut u8),
    pub(super) call_mut: unsafe extern "C" fn(*const u8, *const u8, *mut u8, *mut u8),
    pub(super) call: unsafe extern "C" fn(*const u8, *const u8, *mut u8, *mut u8),
}

pub(super) static HOSTED_MENU_VT: HostedActionFnVtable = HostedActionFnVtable {
    drop_fn: menu_action_drop,
    size: std::mem::size_of::<MenuActionPayload>(),
    align: std::mem::align_of::<MenuActionPayload>(),
    call_once: hosted_menu_call,
    call_mut: hosted_menu_call,
    call: hosted_menu_call,
};

/// Temporary Pipeline 1 `app_api::menu::MenuItem::Action` with RAII cleanup of local strong refs.
///
/// Dropping this value releases Phencord's local references to `label`, `id`, and `action` even if
/// `convert_app_menu` unwinds across `C-unwind`.
pub(super) struct BuiltAppMenuItem {
    pub(super) buf: AppMenuItemBuf,
    rc_ptr: *mut u8,
}

impl Drop for BuiltAppMenuItem {
    fn drop(&mut self) {
        // SAFETY: `self.buf` holds owned `SharedString`s at `+0xB0`/`+0xC8` and `self.rc_ptr`
        // holds one local strong ref allocated in `build_app_api_menu_item`.
        unsafe {
            let base = self.buf.as_ptr();
            drop_owned_shared_string(base.add(0xB0));
            drop_owned_shared_string(base.add(0xC8));
            release_local_action_rc(self.rc_ptr);
        }
    }
}

/// Builds a temporary Pipeline 1 `app_api::menu::MenuItem::Action` (`0x210` bytes, align 8).
pub(super) fn build_app_api_menu_item(item: &PreparedMenuItem) -> Option<BuiltAppMenuItem> {
    let label_ss = owned_shared_string(&item.label)?;
    let Some(id_ss) = owned_shared_string(&item.id) else {
        // SAFETY: release `label_ss` on partial failure.
        unsafe { drop_owned_shared_string((&raw const label_ss).cast()) };
        return None;
    };
    let Some(rc_ptr) = alloc_action_rc(item.slot_id) else {
        // SAFETY: release both owned strings on partial failure.
        unsafe {
            drop_owned_shared_string((&raw const label_ss).cast());
            drop_owned_shared_string((&raw const id_ss).cast());
        }
        return None;
    };

    let icon_id = item.icon.and_then(crate::gpui::icon_id);
    let mut buf = AppMenuItemBuf::zeroed();
    // SAFETY: `buf` is 8-byte aligned and `APP_ITEM_SIZE` (`0x210`) bytes; every typed write
    // hits an aligned offset matching `app_api::menu::MenuItem::Action` on Windows x64 & macOS arm64.
    unsafe {
        let base = buf.as_mut_ptr();
        base.cast::<u64>().write(2); // MenuItem::Action
        base.add(8).cast::<u64>().write(1); // Action::WithWindow
        base.add(0x10).cast::<usize>().write(rc_ptr as usize);
        base.add(0x18).cast::<usize>().write((&raw const APP_MENU_VT) as usize);

        let meta = base.add(0x20);
        if let Some(icon) = icon_id {
            meta.cast::<u64>().write(5); // Leading::Icon
            meta.add(8).cast::<u16>().write(icon);
        } else {
            meta.cast::<u64>().write(0xFFFF_FFFF_FFFF_FFFE); // Leading::None
        }
        meta.add(0x38).cast::<usize>().write(0);
        meta.add(0x40).cast::<usize>().write(8);
        meta.add(0x48).cast::<usize>().write(0);
        *meta.add(0x68) = 2;
        *meta.add(0x88) = 0xFF;
        write_shared_string(meta.add(0x90), label_ss);
        write_shared_string(meta.add(0xA8), id_ss);
        for off in [0xC0, 0xD8, 0xF0, 0x108, 0x120, 0x138, 0x158] {
            *meta.add(off) = 0xFF;
        }
        meta.add(0x1C8).cast::<u64>().write(u64::MAX);
        *meta.add(0x1D8) = u8::from(item.danger);
        *meta.add(0x1DE) = 0xFF;
    }

    Some(BuiltAppMenuItem { buf, rc_ptr })
}

/// Appends a Pipeline 2 `leyline::hosted::menu::MenuItem::Row` (`0xE0` B + `Box<RowData 0x178>`)
/// onto `Menu.items` (`menu + 0x00`), transferring full ownership to Discord.
///
/// # Safety
/// `menu` must point to a valid mutable `leyline::hosted::menu::Menu` whose `items` `Vec` uses
/// Discord's allocator.
pub(super) unsafe fn append_hosted_menu_item(menu: *mut u8, item: &PreparedMenuItem) -> bool {
    if menu.is_null() {
        return false;
    }
    let Some(id_ss) = owned_shared_string(&item.id) else {
        return false;
    };
    let Some(label_ss) = owned_shared_string(&item.label) else {
        // SAFETY: release `id_ss` on partial failure.
        unsafe { drop_owned_shared_string((&raw const id_ss).cast()) };
        return false;
    };
    let Some(rc_ptr) = alloc_action_rc(item.slot_id) else {
        // SAFETY: release both owned strings on partial failure.
        unsafe {
            drop_owned_shared_string((&raw const id_ss).cast());
            drop_owned_shared_string((&raw const label_ss).cast());
        }
        return false;
    };
    let Some(row_ptr) = discord_alloc(ROW_DATA_SIZE, 8) else {
        // SAFETY: release owned strings and `rc_ptr` on allocation failure.
        unsafe {
            drop_owned_shared_string((&raw const id_ss).cast());
            drop_owned_shared_string((&raw const label_ss).cast());
            release_local_action_rc(rc_ptr);
        }
        return false;
    };

    // SAFETY: `menu` is a valid mutable `Menu`; grow `Menu.items` BEFORE committing `RowData` so
    // an allocation failure can unwind cleanly with zero leaks.
    let dst_slot = unsafe {
        let cap = menu.cast::<usize>().read();
        let ptr = menu.add(8).cast::<*mut u8>().read();
        let len = menu.add(0x10).cast::<usize>().read();
        if len >= cap {
            let new_cap = cap.saturating_mul(2).max(4);
            let Some(new_buf) = discord_alloc(new_cap * HOSTED_ITEM_SIZE, 8) else {
                drop_owned_shared_string((&raw const id_ss).cast());
                drop_owned_shared_string((&raw const label_ss).cast());
                release_local_action_rc(rc_ptr);
                discord_dealloc(row_ptr, ROW_DATA_SIZE, 8);
                return false;
            };
            if len > 0 && !ptr.is_null() {
                std::ptr::copy_nonoverlapping(ptr, new_buf, len * HOSTED_ITEM_SIZE);
            }
            if cap > 0 && !ptr.is_null() {
                discord_dealloc(ptr, cap * HOSTED_ITEM_SIZE, 8);
            }
            menu.cast::<usize>().write(new_cap);
            menu.add(8).cast::<*mut u8>().write(new_buf);
            new_buf.add(len * HOSTED_ITEM_SIZE)
        } else {
            ptr.add(len * HOSTED_ITEM_SIZE)
        }
    };

    let icon_id = item.icon.and_then(crate::gpui::icon_id);
    // SAFETY: `row_ptr` is an 8-byte-aligned `ROW_DATA_SIZE`-byte allocation, `hosted` is
    // 8-byte aligned, and `dst_slot` points to an uninitialized `HOSTED_ITEM_SIZE`-byte slot.
    unsafe {
        std::ptr::write_bytes(row_ptr, 0, ROW_DATA_SIZE);
        row_ptr.cast::<u64>().write(0xFFFF_FFFF_FFFF_FFFE);
        row_ptr.add(0x38).cast::<usize>().write(0);
        row_ptr.add(0x40).cast::<usize>().write(8);
        row_ptr.add(0x48).cast::<usize>().write(0);
        *row_ptr.add(0x68) = 0xFF;
        write_shared_string(row_ptr.add(0x70), id_ss);
        write_shared_string(row_ptr.add(0x88), label_ss);
        for off in [0xA0, 0xB8, 0xD0, 0xE8] {
            *row_ptr.add(off) = 0xFF;
        }
        row_ptr.add(0x100).cast::<usize>().write(rc_ptr as usize);
        row_ptr.add(0x108).cast::<usize>().write((&raw const HOSTED_MENU_VT) as usize);
        row_ptr.add(0x160).cast::<u64>().write(u64::MAX);
        if let Some(icon) = icon_id {
            row_ptr.add(0x160).cast::<u16>().write(icon);
        }
        *row_ptr.add(0x168) = 0; // selection_kind = None
        *row_ptr.add(0x16E) = 0; // disabled = false
        *row_ptr.add(0x16F) = 2; // close_on_select = None (auto-dismiss)
        *row_ptr.add(0x170) = if item.danger { 2 } else { 0 }; // 0 = Default, 2 = Danger

        let mut hosted = HostedMenuItemBuf([0u8; HOSTED_ITEM_SIZE]);
        hosted.0[0x18] = 2;
        hosted.0[0x30] = 0x1A; // HostedMenuItem::Row
        hosted.0.as_mut_ptr().add(0x38).cast::<*mut u8>().write(row_ptr);
        hosted.0[0x68] = 0xFF;
        hosted.0[0x80] = 0;
        hosted.0[0xD8] = 0xFF;
        hosted.0[0xD9] = 0x00;

        std::ptr::copy_nonoverlapping(hosted.0.as_ptr(), dst_slot, HOSTED_ITEM_SIZE);
        let len_ptr = menu.add(0x10).cast::<usize>();
        *len_ptr += 1;
    }
    true
}
