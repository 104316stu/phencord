//! macOS runtime unit tests for toast click-view overrides and non-activating `NSPanel` setup.

use std::ffi::c_void;
use std::ptr;

use super::super::layout::{ToastPlacement, ToastRect, TOAST_HEIGHT, TOAST_WIDTH};
use super::super::macos_objc::{
    class_getMethodImplementation, click_view_class, cls, msg_send, sel, AutoreleasePool, CGPoint,
    CGRect, CGSize, Id, Sel,
};
use super::{
    toast_click_mouse_down, toast_window_spec, NS_WINDOW_STYLE_BORDERLESS,
    NS_WINDOW_STYLE_NONACTIVATING_PANEL,
};

#[test]
fn macos_click_view_overrides_accepts_first_mouse_and_mouse_down() {
    // SAFETY: Registers `PhencordToastClickView`, compares method IMPs against `NSView`, and
    // instantiates offscreen views inside an autorelease pool without opening any window.
    unsafe {
        let _pool = AutoreleasePool::new();
        let ns_view_cls = cls(c"NSView");
        assert!(!ns_view_cls.is_null(), "NSView class must exist");
        let view_cls = click_view_class(toast_click_mouse_down);
        assert!(!view_cls.is_null(), "PhencordToastClickView must register");

        let sel_first = sel(c"acceptsFirstMouse:");
        let sel_down = sel(c"mouseDown:");
        let base_first_imp = class_getMethodImplementation(ns_view_cls, sel_first);
        let click_first_imp = class_getMethodImplementation(view_cls, sel_first);
        assert_ne!(
            click_first_imp, base_first_imp,
            "PhencordToastClickView must override NSView's acceptsFirstMouse:"
        );

        let base_down_imp = class_getMethodImplementation(ns_view_cls, sel_down);
        let click_down_imp = class_getMethodImplementation(view_cls, sel_down);
        assert_ne!(
            click_down_imp, base_down_imp,
            "PhencordToastClickView must override NSView's mouseDown:"
        );
        assert_eq!(
            click_down_imp,
            toast_click_mouse_down as *const c_void,
            "PhencordToastClickView mouseDown: must invoke toast_click_mouse_down"
        );

        let frame = CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize {
                width: TOAST_WIDTH,
                height: TOAST_HEIGHT,
            },
        };
        let plain_alloc: Id = msg_send!(ns_view_cls, sel(c"alloc") => Id);
        let plain_view: Id = msg_send!(plain_alloc, sel(c"initWithFrame:"); (frame, CGRect) => Id);
        let click_alloc: Id = msg_send!(view_cls, sel(c"alloc") => Id);
        let click_view: Id = msg_send!(click_alloc, sel(c"initWithFrame:"); (frame, CGRect) => Id);
        assert!(!plain_view.is_null());
        assert!(!click_view.is_null());

        let plain_accepts: i8 =
            msg_send!(plain_view, sel_first; (ptr::null_mut(), Id) => i8);
        let click_accepts: i8 =
            msg_send!(click_view, sel_first; (ptr::null_mut(), Id) => i8);
        assert_eq!(plain_accepts, 0, "plain NSView rejects first mouse click");
        assert_ne!(
            click_accepts, 0,
            "PhencordToastClickView must accept first mouse click when inactive"
        );

        // Exercising `mouseDown:` on an unattached view hits `toast_click_mouse_down` cleanly.
        msg_send!(click_view, sel_down; (ptr::null_mut(), Id) => ());

        msg_send!(plain_view, sel(c"release") => ());
        msg_send!(click_view, sel(c"release") => ());
    }
}

#[test]
fn macos_standalone_toast_uses_nonactivating_nspanel() {
    let rect = ToastRect {
        x: 0.0,
        y: 0.0,
        width: TOAST_WIDTH,
        height: TOAST_HEIGHT,
    };
    assert_eq!(
        toast_window_spec(ToastPlacement::ChildOfHost { frame: rect }),
        (c"NSWindow", NS_WINDOW_STYLE_BORDERLESS, false)
    );
    assert_eq!(
        toast_window_spec(ToastPlacement::StandaloneOnScreen { frame: rect }),
        (c"NSPanel", NS_WINDOW_STYLE_NONACTIVATING_PANEL, true)
    );
    assert_eq!(NS_WINDOW_STYLE_NONACTIVATING_PANEL, 1 << 7);

    // SAFETY: Read-only AppKit class hierarchy and selector queries inside an autorelease pool.
    unsafe {
        let _pool = AutoreleasePool::new();
        let panel_cls = cls(c"NSPanel");
        let win_cls = cls(c"NSWindow");
        assert!(!panel_cls.is_null() && !win_cls.is_null());
        let is_sub: i8 = msg_send!(panel_cls, sel(c"isSubclassOfClass:"); (win_cls, Id) => i8);
        assert_ne!(is_sub, 0, "NSPanel must be an NSWindow subclass");
        let responds: i8 = msg_send!(
            panel_cls,
            sel(c"instancesRespondToSelector:");
            (sel(c"setBecomesKeyOnlyIfNeeded:"), Sel)
            => i8
        );
        assert_ne!(
            responds, 0,
            "NSPanel must respond to setBecomesKeyOnlyIfNeeded:"
        );
    }
}
