//! Native macOS floating bottom-right update toast with screen fallback and click-to-dismiss.

use std::ffi::{c_void, CString};
use std::panic::{self, AssertUnwindSafe};
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::layout::{
    resolve_toast_placement, ToastLifecycle, ToastPlacement, ToastRect, TOAST_HEIGHT, TOAST_WIDTH,
};
use super::macos_objc::{
    click_view_class, cls, dispatch_async_f, fallback_screen_visible_frame, msg_send,
    msg_send_rect, ns_str, sel, AutoreleasePool, CGPoint, CGRect, CGSize, Id, Sel,
    _dispatch_main_q,
};

/// `NSFloatingWindowLevel` (`3`): floats standalone fallback toast cleanly above normal windows.
const NS_FLOATING_WINDOW_LEVEL: isize = 3;
/// `NSWindowStyleMaskBorderless` (`0`): child toast anchored to an active Discord window.
const NS_WINDOW_STYLE_BORDERLESS: usize = 0;
/// `NSWindowStyleMaskNonactivatingPanel` (`1 << 7`): standalone `NSPanel` receives clicks without
/// activating or unhiding Discord.
const NS_WINDOW_STYLE_NONACTIVATING_PANEL: usize = 1 << 7;
/// `CanJoinAllSpaces (1 << 0) | IgnoresCycle (1 << 6) | FullScreenAuxiliary (1 << 8)`.
const STANDALONE_COLLECTION_BEHAVIOR: usize = (1 << 0) | (1 << 6) | (1 << 8);

fn toast_window_spec(placement: ToastPlacement) -> (&'static std::ffi::CStr, usize, bool) {
    match placement {
        ToastPlacement::ChildOfHost { .. } => (c"NSWindow", NS_WINDOW_STYLE_BORDERLESS, false),
        ToastPlacement::StandaloneOnScreen { .. } => {
            (c"NSPanel", NS_WINDOW_STYLE_NONACTIVATING_PANEL, true)
        }
    }
}

static ACTIVE_TOAST: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_HOST: AtomicUsize = AtomicUsize::new(0);
static TOAST_LIFECYCLE: Mutex<ToastLifecycle> = Mutex::new(ToastLifecycle::new());

struct DismissTimerState {
    mu: Mutex<Option<(Instant, u64)>>,
    cv: Condvar,
}

static DISMISS_TIMER: OnceLock<Arc<DismissTimerState>> = OnceLock::new();

fn schedule_coalesced_dismiss(gen: u64) {
    let timer = DISMISS_TIMER
        .get_or_init(|| {
            let st = Arc::new(DismissTimerState {
                mu: Mutex::new(None),
                cv: Condvar::new(),
            });
            let worker_st = Arc::clone(&st);
            let _ = std::thread::Builder::new()
                .name("phencord-toast-dismiss".to_owned())
                .spawn(move || loop {
                    let fire_gen = {
                        let mut guard = worker_st
                            .mu
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner);
                        loop {
                            match *guard {
                                None => {
                                    guard = worker_st
                                        .cv
                                        .wait(guard)
                                        .unwrap_or_else(PoisonError::into_inner);
                                }
                                Some((deadline, target_gen)) => {
                                    let now = Instant::now();
                                    if now >= deadline {
                                        *guard = None;
                                        break target_gen;
                                    }
                                    let rem = deadline.saturating_duration_since(now);
                                    guard = worker_st
                                        .cv
                                        .wait_timeout(guard, rem)
                                        .unwrap_or_else(PoisonError::into_inner)
                                        .0;
                                }
                            }
                        }
                    };
                    // SAFETY: Dispatches integer `fire_gen` by value to `dismiss_if_matching` on main queue.
                    unsafe {
                        dispatch_async_f(
                            &_dispatch_main_q as *const c_void,
                            fire_gen as usize as *mut c_void,
                            dismiss_if_matching,
                        );
                    }
                });
            st
        })
        .clone();

    let mut guard = timer.mu.lock().unwrap_or_else(PoisonError::into_inner);
    *guard = Some((Instant::now() + Duration::from_secs(7), gen));
    timer.cv.notify_one();
}

fn cancel_dismiss_timer() {
    if let Some(timer) = DISMISS_TIMER.get() {
        let mut guard = timer.mu.lock().unwrap_or_else(PoisonError::into_inner);
        *guard = None;
    }
}

struct ToastPayload {
    title: CString,
    body: CString,
    gen: u64,
}

/// Checks by raw pointer identity whether `target` is still an active window in `NSApp.windows`.
unsafe fn is_window_in_app(app: Id, target: Id) -> bool {
    if app.is_null() || target.is_null() {
        return false;
    }
    // SAFETY: Caller runs on main queue with a valid `NSApplication` instance.
    unsafe {
        let windows: Id = msg_send!(app, sel(c"windows") => Id);
        if windows.is_null() {
            return false;
        }
        let count: usize = msg_send!(windows, sel(c"count") => usize);
        for i in 0..count {
            let w: Id = msg_send!(windows, sel(c"objectAtIndex:"); (i, usize) => Id);
            if w == target {
                return true;
            }
        }
    }
    false
}

/// Detaches, closes, and releases any active toast and releases our retained host reference.
unsafe fn dismiss_active_toast(app: Id) {
    TOAST_LIFECYCLE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear_active_window();
    let win = ACTIVE_TOAST.swap(0, Ordering::AcqRel) as Id;
    let host = ACTIVE_HOST.swap(0, Ordering::AcqRel) as Id;
    if !win.is_null() {
        // SAFETY: Main queue; `win` has `setReleasedWhenClosed:NO` (+1 owned) and `host` is
        // retained (+1 owned) and verified present in `NSApp.windows` before `removeChildWindow:`.
        unsafe {
            if !host.is_null() && is_window_in_app(app, host) {
                msg_send!(host, sel(c"removeChildWindow:"); (win, Id) => ());
            }
            msg_send!(win, sel(c"orderOut:"); (ptr::null_mut(), Id) => ());
            msg_send!(win, sel(c"close") => ());
            msg_send!(win, sel(c"release") => ());
        }
    }
    if !host.is_null() {
        // SAFETY: Releases the +1 `retain` stored in `ACTIVE_HOST`.
        unsafe { msg_send!(host, sel(c"release") => ()) };
    }
}

extern "C" fn dismiss_if_matching(raw_gen: *mut c_void) {
    let target_gen = raw_gen as usize as u64;
    let should_teardown = TOAST_LIFECYCLE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .should_teardown_for_gen(target_gen);
    if !should_teardown {
        return;
    }
    // SAFETY: Runs on `_dispatch_main_q` inside an autorelease pool.
    unsafe {
        let _pool = AutoreleasePool::new();
        let app: Id = msg_send!(cls(c"NSApplication"), sel(c"sharedApplication") => Id);
        dismiss_active_toast(app);
    }
}

/// `-[PhencordToastClickView mouseDown:]`: hides immediately and schedules safe teardown after
/// AppKit finishes unwinding `sendEvent:` on the toast window.
extern "C" fn toast_click_mouse_down(this: Id, _cmd: Sel, _event: Id) {
    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: Invoked by AppKit on the main thread during `sendEvent:` with a live `NSView`.
        unsafe {
            let _pool = AutoreleasePool::new();
            if this.is_null() {
                return;
            }
            let win: Id = msg_send!(this, sel(c"window") => Id);
            if win.is_null() {
                return;
            }
            let target_gen = TOAST_LIFECYCLE
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .request_click_dismiss(win as usize);
            let Some(gen) = target_gen else {
                return;
            };
            msg_send!(win, sel(c"setIgnoresMouseEvents:"); (1i8, i8) => ());
            msg_send!(win, sel(c"orderOut:"); (ptr::null_mut(), Id) => ());
            cancel_dismiss_timer();
            dispatch_async_f(
                &_dispatch_main_q as *const c_void,
                gen as usize as *mut c_void,
                dismiss_if_matching,
            );
        }
    }));
}

/// Finds a visible, non-miniaturized titled Discord host window (excluding our own toast).
unsafe fn find_visible_host_window(app: Id) -> Option<(Id, ToastRect)> {
    let current_toast = ACTIVE_TOAST.load(Ordering::Acquire) as Id;
    // SAFETY: Caller runs on main queue inside an autorelease pool with valid `NSApplication`.
    unsafe {
        let windows: Id = msg_send!(app, sel(c"windows") => Id);
        if windows.is_null() {
            return None;
        }
        let count: usize = msg_send!(windows, sel(c"count") => usize);
        for i in 0..count {
            let w: Id = msg_send!(windows, sel(c"objectAtIndex:"); (i, usize) => Id);
            if w.is_null() || w == current_toast {
                continue;
            }
            let visible: i8 = msg_send!(w, sel(c"isVisible") => i8);
            let miniaturized: i8 = msg_send!(w, sel(c"isMiniaturized") => i8);
            let style: usize = msg_send!(w, sel(c"styleMask") => usize);
            if visible != 0 && miniaturized == 0 && (style & 1) != 0 {
                let rect: ToastRect = msg_send_rect(w, sel(c"frame")).into();
                if rect.is_valid() {
                    return Some((w, rect));
                }
            }
        }
    }
    None
}

unsafe fn populate_toast_views(content: Id, payload: &ToastPayload) {
    // SAFETY: Caller runs on main queue inside an autorelease pool with valid `NSView`.
    unsafe {
        msg_send!(content, sel(c"setWantsLayer:"); (1i8, i8) => ());
        let layer: Id = msg_send!(content, sel(c"layer") => Id);
        if !layer.is_null() {
            let bg: Id = msg_send!(
                cls(c"NSColor"),
                sel(c"colorWithRed:green:blue:alpha:");
                (0.09f64, f64), (0.10f64, f64), (0.16f64, f64), (0.96f64, f64)
                => Id
            );
            let cg_bg: Id = msg_send!(bg, sel(c"CGColor") => Id);
            msg_send!(layer, sel(c"setBackgroundColor:"); (cg_bg, Id) => ());
            msg_send!(layer, sel(c"setCornerRadius:"); (12.0f64, f64) => ());
            let border: Id = msg_send!(
                cls(c"NSColor"),
                sel(c"colorWithRed:green:blue:alpha:");
                (0.49f64, f64), (0.36f64, f64), (1.0f64, f64), (0.65f64, f64)
                => Id
            );
            let cg_border: Id = msg_send!(border, sel(c"CGColor") => Id);
            msg_send!(layer, sel(c"setBorderColor:"); (cg_border, Id) => ());
            msg_send!(layer, sel(c"setBorderWidth:"); (1.2f64, f64) => ());
        }

        let title_lbl: Id = msg_send!(
            cls(c"NSTextField"),
            sel(c"labelWithString:");
            (ns_str(&payload.title), Id)
            => Id
        );
        let white: Id = msg_send!(cls(c"NSColor"), sel(c"whiteColor") => Id);
        let bold_font: Id =
            msg_send!(cls(c"NSFont"), sel(c"boldSystemFontOfSize:"); (13.0f64, f64) => Id);
        msg_send!(title_lbl, sel(c"setTextColor:"); (white, Id) => ());
        msg_send!(title_lbl, sel(c"setFont:"); (bold_font, Id) => ());
        msg_send!(
            title_lbl,
            sel(c"setFrame:");
            (CGRect { origin: CGPoint { x: 14.0, y: 50.0 }, size: CGSize { width: TOAST_WIDTH - 28.0, height: 22.0 } }, CGRect)
            => ()
        );
        msg_send!(content, sel(c"addSubview:"); (title_lbl, Id) => ());

        let body_lbl: Id = msg_send!(
            cls(c"NSTextField"),
            sel(c"wrappingLabelWithString:");
            (ns_str(&payload.body), Id)
            => Id
        );
        let muted: Id = msg_send!(
            cls(c"NSColor"),
            sel(c"colorWithRed:green:blue:alpha:");
            (0.65f64, f64), (0.69f64, f64), (0.80f64, f64), (1.0f64, f64)
            => Id
        );
        let reg_font: Id =
            msg_send!(cls(c"NSFont"), sel(c"systemFontOfSize:"); (11.5f64, f64) => Id);
        msg_send!(body_lbl, sel(c"setTextColor:"); (muted, Id) => ());
        msg_send!(body_lbl, sel(c"setFont:"); (reg_font, Id) => ());
        msg_send!(
            body_lbl,
            sel(c"setFrame:");
            (CGRect { origin: CGPoint { x: 14.0, y: 10.0 }, size: CGSize { width: TOAST_WIDTH - 28.0, height: 38.0 } }, CGRect)
            => ()
        );
        msg_send!(content, sel(c"addSubview:"); (body_lbl, Id) => ());

        // Transparent top-most click-catcher view covering the full toast so clicking anywhere
        // dismisses the toast on first click instead of eating clicks.
        let click_cls = click_view_class(toast_click_mouse_down);
        if !click_cls.is_null() {
            let alloc: Id = msg_send!(click_cls, sel(c"alloc") => Id);
            if !alloc.is_null() {
                let bounds = CGRect {
                    origin: CGPoint { x: 0.0, y: 0.0 },
                    size: CGSize {
                        width: TOAST_WIDTH,
                        height: TOAST_HEIGHT,
                    },
                };
                let click_view: Id =
                    msg_send!(alloc, sel(c"initWithFrame:"); (bounds, CGRect) => Id);
                if !click_view.is_null() {
                    msg_send!(content, sel(c"addSubview:"); (click_view, Id) => ());
                    msg_send!(click_view, sel(c"release") => ());
                }
            }
        }
    }
}

extern "C" fn show_on_main(raw: *mut c_void) {
    // SAFETY: `raw` was produced by `Box::into_raw(Box<ToastPayload>)` in `show_update_toast`.
    let payload = unsafe { Box::from_raw(raw as *mut ToastPayload) };
    let still_current = TOAST_LIFECYCLE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .should_present(payload.gen);
    if !still_current {
        return;
    }
    // SAFETY: Executed on `_dispatch_main_q` inside an autorelease pool; all AppKit objects are
    // null-checked and `toast_win`/`retained_host` +1 refs are balanced in `dismiss_active_toast`.
    unsafe {
        let _pool = AutoreleasePool::new();
        let app: Id = msg_send!(cls(c"NSApplication"), sel(c"sharedApplication") => Id);
        if app.is_null() {
            return;
        }
        let app_hidden: bool = msg_send!(app, sel(c"isHidden") => i8) != 0;
        let host = if app_hidden {
            None
        } else {
            find_visible_host_window(app)
        };
        let screen_frame = if host.is_none() {
            fallback_screen_visible_frame()
        } else {
            None
        };
        let Some(placement) =
            resolve_toast_placement(app_hidden, host.map(|(_, r)| r), screen_frame)
        else {
            // Current generation superseded any previously shown toast; dismiss it so it cannot orphan.
            dismiss_active_toast(app);
            return;
        };

        let frame: CGRect = placement.frame().into();
        let (win_cls_name, style_mask, is_panel) = toast_window_spec(placement);
        let win_cls = cls(win_cls_name);
        if win_cls.is_null() {
            dismiss_active_toast(app);
            return;
        }
        let win_alloc: Id = msg_send!(win_cls, sel(c"alloc") => Id);
        if win_alloc.is_null() {
            dismiss_active_toast(app);
            return;
        }
        let toast_win: Id = msg_send!(
            win_alloc,
            sel(c"initWithContentRect:styleMask:backing:defer:");
            (frame, CGRect),
            (style_mask, usize),
            (2usize, usize),
            (0i8, i8)
            => Id
        );
        if toast_win.is_null() {
            dismiss_active_toast(app);
            return;
        }
        if is_panel {
            msg_send!(toast_win, sel(c"setBecomesKeyOnlyIfNeeded:"); (1i8, i8) => ());
        }
        msg_send!(toast_win, sel(c"setReleasedWhenClosed:"); (0i8, i8) => ());
        msg_send!(toast_win, sel(c"setOpaque:"); (0i8, i8) => ());
        let clear: Id = msg_send!(cls(c"NSColor"), sel(c"clearColor") => Id);
        msg_send!(toast_win, sel(c"setBackgroundColor:"); (clear, Id) => ());
        msg_send!(toast_win, sel(c"setHasShadow:"); (1i8, i8) => ());

        let content: Id = msg_send!(toast_win, sel(c"contentView") => Id);
        if content.is_null() {
            msg_send!(toast_win, sel(c"close") => ());
            msg_send!(toast_win, sel(c"release") => ());
            dismiss_active_toast(app);
            return;
        }
        populate_toast_views(content, &payload);

        dismiss_active_toast(app);

        // Claim active ownership before ordering on screen; if a newer `show_update_toast` call
        // superseded this generation mid-construction, tear down immediately without showing.
        let marked = TOAST_LIFECYCLE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .mark_shown(payload.gen, toast_win as usize);
        if !marked {
            msg_send!(toast_win, sel(c"close") => ());
            msg_send!(toast_win, sel(c"release") => ());
            return;
        }

        ACTIVE_TOAST.store(toast_win as usize, Ordering::Release);
        match placement {
            ToastPlacement::ChildOfHost { .. } => {
                if let Some((host_win, _)) = host {
                    let retained_host: Id = msg_send!(host_win, sel(c"retain") => Id);
                    msg_send!(
                        host_win,
                        sel(c"addChildWindow:ordered:");
                        (toast_win, Id),
                        (1isize, isize)
                        => ()
                    );
                    msg_send!(toast_win, sel(c"orderFront:"); (ptr::null_mut(), Id) => ());
                    ACTIVE_HOST.store(retained_host as usize, Ordering::Release);
                }
            }
            ToastPlacement::StandaloneOnScreen { .. } => {
                // Non-activating borderless floating `NSPanel` visible even while Discord is hidden
                // (`Cmd+H`) or minimized to the Dock, without activating Discord on click.
                msg_send!(toast_win, sel(c"setCanHide:"); (0i8, i8) => ());
                msg_send!(toast_win, sel(c"setHidesOnDeactivate:"); (0i8, i8) => ());
                msg_send!(toast_win, sel(c"setLevel:"); (NS_FLOATING_WINDOW_LEVEL, isize) => ());
                msg_send!(
                    toast_win,
                    sel(c"setCollectionBehavior:");
                    (STANDALONE_COLLECTION_BEHAVIOR, usize)
                    => ()
                );
                msg_send!(toast_win, sel(c"orderFrontRegardless") => ());
                ACTIVE_HOST.store(0, Ordering::Release);
            }
        }

        schedule_coalesced_dismiss(payload.gen);
    }
}

pub fn show_update_toast(title: &str, body: &str) {
    let Ok(c_title) = CString::new(title) else {
        return;
    };
    let Ok(c_body) = CString::new(body) else {
        return;
    };
    let gen = TOAST_LIFECYCLE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .begin_show();
    let boxed = Box::new(ToastPayload {
        title: c_title,
        body: c_body,
        gen,
    });
    // SAFETY: Transfers ownership of `boxed` to `show_on_main` on `_dispatch_main_q`.
    unsafe {
        dispatch_async_f(
            &_dispatch_main_q as *const c_void,
            Box::into_raw(boxed).cast(),
            show_on_main,
        );
    }
}

#[cfg(test)]
#[path = "macos_tests.rs"]
mod tests;
