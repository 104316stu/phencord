//! Discord's own allocator. Everything Phencord puts into Discord's elements and Discord frees
//! later (strings, `Rc` closures) has to come from it: Discord's `__rust_alloc` counts sizes and
//! is a different heap than the loader's.

use std::sync::atomic::{fence, AtomicUsize, Ordering};

use crate::gpui::SharedString;

type AllocFn = unsafe extern "C" fn(usize, usize) -> *mut u8;
type DeallocFn = unsafe extern "C" fn(*mut u8, usize, usize);

static ALLOC: AtomicUsize = AtomicUsize::new(0);
static DEALLOC: AtomicUsize = AtomicUsize::new(0);

/// Header of `ArcInner` and `RcBox`: the strong and the weak count.
const COUNTS: usize = 16;

/// # Safety
/// `alloc` and `dealloc` must be Discord's `__rust_alloc(size, align)` and
/// `__rust_dealloc(ptr, size, align)` in the running process.
pub(super) unsafe fn set(alloc: usize, dealloc: usize) {
    ALLOC.store(alloc, Ordering::Release);
    DEALLOC.store(dealloc, Ordering::Release);
}

fn alloc(size: usize, align: usize) -> Option<*mut u8> {
    let f = ALLOC.load(Ordering::Acquire);
    if f == 0 {
        return None;
    }
    // SAFETY: `f` is Discord's `__rust_alloc` (see `set`); size and align form a valid layout.
    let p = unsafe { std::mem::transmute::<usize, AllocFn>(f)(size, align) };
    (!p.is_null()).then_some(p)
}

/// # Safety
/// `p` must come from [`alloc`] with the same `size` and `align` and must not be used afterwards.
unsafe fn dealloc(p: *mut u8, size: usize, align: usize) {
    let f = DEALLOC.load(Ordering::Acquire);
    if f != 0 {
        // SAFETY: `f` is Discord's `__rust_dealloc`; the caller upholds the layout contract.
        unsafe { std::mem::transmute::<usize, DeallocFn>(f)(p, size, align) };
    }
}

/// Size of `ArcInner<str>` for `len` bytes of text, as `Arc<str>` computes it when it frees.
const fn arc_str_size(len: usize) -> usize {
    (COUNTS + len).next_multiple_of(8)
}

/// A `SharedString` Discord can own and free: inline up to 23 bytes, otherwise an `Arc<str>`
/// from Discord's allocator. `None` before the UI tap knows the allocator.
pub(crate) fn owned_shared_string(s: &str) -> Option<SharedString> {
    if let Some(inline) = SharedString::from_inline(s) {
        return Some(inline);
    }
    let p = alloc(arc_str_size(s.len()), 8)?;
    // SAFETY: `p` is a fresh allocation of `arc_str_size(len)` bytes aligned to 8: the two
    // counts and then the text fit.
    unsafe {
        p.cast::<usize>().write(1);
        p.add(8).cast::<usize>().write(1);
        std::ptr::copy_nonoverlapping(s.as_ptr(), p.add(COUNTS), s.len());
    }
    Some(SharedString::from_arc_parts(p, s.len()))
}

/// Drops a `SharedString` the way Discord does: only the `Arc<str>` variant owns memory.
///
/// # Safety
/// `ss` must point at an owned, initialised `SharedString` that nobody reads afterwards.
pub(super) unsafe fn drop_shared_string(ss: *mut u8) {
    // SAFETY: `ss` is a valid `SharedString` per the contract; tag at 0, `(inner, len)` at 8.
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
    // SAFETY: `inner` is a live `ArcInner<str>`: strong count at 0, weak count at 8.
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
    // SAFETY: last reference gone; Discord's allocator gave `inner` with exactly this layout.
    unsafe { dealloc(inner, arc_str_size(len), 8) };
}

/// `RcBox { strong: 1, weak: 1, value }` from Discord's allocator for an `Rc<dyn Fn>` whose vtable
/// reports `size_of::<T>()` and `align_of::<T>()`, so that Discord frees it with the same layout.
pub(crate) fn rc_box<T: Copy>(value: T) -> Option<*mut u8> {
    let (size, align, offset) = rc_box_layout::<T>();
    let p = alloc(size, align)?;
    // SAFETY: fresh allocation of `size` bytes aligned to `align`, large enough for the counts
    // and `value` at `offset`, which is aligned for `T`.
    unsafe {
        p.cast::<usize>().write(1);
        p.add(8).cast::<usize>().write(1);
        p.add(offset).cast::<T>().write(value);
    }
    Some(p)
}

/// `(size, align, value offset)` of `RcBox<T>`, the way `Rc` lays it out.
const fn rc_box_layout<T>() -> (usize, usize, usize) {
    let value_align = std::mem::align_of::<T>();
    let align = if value_align > 8 { value_align } else { 8 };
    let offset = COUNTS.next_multiple_of(value_align);
    (
        (offset + std::mem::size_of::<T>()).next_multiple_of(align),
        align,
        offset,
    )
}

/// Gives up one reference of an `Rc` whose value needs no drop (`Rc<Cell<bool>>`, 24 bytes).
///
/// # Safety
/// `rc` must point at a live `RcBox` of that type, used on the current thread only.
pub(super) unsafe fn rc_release_flag(rc: *mut usize) {
    // SAFETY: per the contract `rc` points at `RcBox { strong, weak, Cell<bool> }`.
    unsafe {
        let strong = *rc - 1;
        *rc = strong;
        if strong != 0 {
            return;
        }
        let weak = *rc.add(1) - 1;
        *rc.add(1) = weak;
        if weak == 0 {
            let (size, align, _) = rc_box_layout::<std::cell::Cell<bool>>();
            dealloc(rc.cast(), size, align);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{arc_str_size, rc_box_layout};

    #[test]
    fn layouts_match_std() {
        assert_eq!(arc_str_size(0), 16);
        assert_eq!(arc_str_size(24), 40);
        assert_eq!(arc_str_size(25), 48);
        assert_eq!(rc_box_layout::<[u64; 2]>(), (32, 8, 16));
        assert_eq!(rc_box_layout::<std::cell::Cell<bool>>(), (24, 8, 16));
        #[allow(dead_code)]
        #[repr(align(16))]
        struct A16([u8; 16]);
        assert_eq!(rc_box_layout::<A16>(), (32, 16, 16));
    }
}
