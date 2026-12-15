//! macOS runtime unit tests for custom flipped `PhencordToastView`, non-activating `NSPanel`,
//! and offscreen 2x Retina PNG visual proof rendering (NEVER opens a visible window on screen).

use std::ffi::c_void;
use std::fs;
use std::path::PathBuf;
use std::ptr;

use super::super::anim::ToastAnimState;
use super::super::layout::{
    PromptHit, ToastPlacement, ToastRect, PROMPT_HEIGHT, PROMPT_WIDTH, TOAST_HEIGHT, TOAST_WIDTH,
};
use super::super::macos_classes::{render_view_to_retina_png, toast_view_class};
use super::super::macos_draw_card::RenderMode;
use super::super::macos_events::{toast_view_mouse_down, view_callbacks};
use super::super::macos_objc::{
    class_getMethodImplementation, cls, msg_send, sel, AutoreleasePool, CGRect, Id, Sel,
};
use super::super::macos_window::{
    toast_window_spec, NS_WINDOW_STYLE_BORDERLESS, NS_WINDOW_STYLE_NONACTIVATING_PANEL,
};
use super::super::PromptProgress;
use super::TEST_RENDER_OVERRIDE;

#[test]
fn macos_toast_view_overrides_flipped_first_mouse_and_mouse_down() {
    // SAFETY: Registers `PhencordToastView` and inspects IMPs on offscreen views without any window.
    unsafe {
        let _pool = AutoreleasePool::new();
        let ns_view_cls = cls(c"NSView");
        assert!(!ns_view_cls.is_null(), "NSView class must exist");
        let view_cls = toast_view_class(view_callbacks());
        assert!(!view_cls.is_null(), "PhencordToastView must register");

        let sel_first = sel(c"acceptsFirstMouse:");
        let sel_down = sel(c"mouseDown:");
        let sel_flip = sel(c"isFlipped");

        assert_ne!(
            class_getMethodImplementation(view_cls, sel_first),
            class_getMethodImplementation(ns_view_cls, sel_first),
            "PhencordToastView must override acceptsFirstMouse:"
        );
        assert_eq!(
            class_getMethodImplementation(view_cls, sel_down),
            toast_view_mouse_down as *const c_void,
            "PhencordToastView mouseDown: must invoke toast_view_mouse_down"
        );

        let frame = CGRect::new(0.0, 0.0, PROMPT_WIDTH, PROMPT_HEIGHT);
        let alloc: Id = msg_send!(view_cls, sel(c"alloc") => Id);
        let view: Id = msg_send!(alloc, sel(c"initWithFrame:"); (frame, CGRect) => Id);
        assert!(!view.is_null());

        let flipped: i8 = msg_send!(view, sel_flip => i8);
        assert_ne!(flipped, 0, "PhencordToastView must be top-left flipped");
        let accepts: i8 = msg_send!(view, sel_first; (ptr::null_mut(), Id) => i8);
        assert_ne!(accepts, 0, "PhencordToastView must accept first mouse click");

        // Unattached mouseDown: handles null window cleanly.
        msg_send!(view, sel_down; (ptr::null_mut(), Id) => ());
        msg_send!(view, sel(c"release") => ());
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

#[test]
fn macos_offscreen_renders_discord_update_popup_ready_and_progress_pngs() {
    // Render both Ready and Active-Progress states completely offscreen via `cacheDisplayInRect:toBitmapImageRep:`
    // so NO window ever appears on screen. Optionally writes PNGs when PHENCORD_CAPTURE_POPUP_DIR is set.
    let capture_dir = std::env::var_os("PHENCORD_CAPTURE_POPUP_DIR").map(PathBuf::from);
    if let Some(ref dir) = capture_dir {
        let _ = fs::create_dir_all(dir);
    }

    let ready_mode = RenderMode::InteractivePrompt {
        title: "Phencord Update Available".to_owned(),
        current_version: "v1.0.1".to_owned(),
        target_version: "v1.0.2 · Stable".to_owned(),
        body: "Download the verified update in place and restart Discord automatically.".to_owned(),
        primary_label: "Update & Restart".to_owned(),
        secondary_label: "Later".to_owned(),
        progress: PromptProgress::Hidden,
        is_busy: false,
        is_error: false,
        is_complete: false,
        hover: PromptHit::None,
        displayed_progress: 0.0,
        shimmer_pos: 0.0,
        icon_bob_px: 0.0,
        medallion_pulse: 0.0,
    };

    let prog_state = PromptProgress::Determinate {
        fraction: 0.65,
        meta: Some("65% · 4.2 / 6.5 MB".to_owned()),
    };
    let anim = ToastAnimState::settled(&prog_state);
    let progress_mode = RenderMode::InteractivePrompt {
        title: "Updating Phencord".to_owned(),
        current_version: "v1.0.1".to_owned(),
        target_version: "v1.0.2 · Stable".to_owned(),
        body: "Downloading verified update...".to_owned(),
        primary_label: "Updating...".to_owned(),
        secondary_label: "Later".to_owned(),
        progress: prog_state,
        is_busy: true,
        is_error: false,
        is_complete: false,
        hover: PromptHit::None,
        displayed_progress: anim.displayed_progress,
        shimmer_pos: anim.shimmer_pos,
        icon_bob_px: 0.8,
        medallion_pulse: 0.6,
    };

    // SAFETY: Offscreen `NSView` + `NSBitmapImageRep` capture inside an autorelease pool; zero windows opened.
    unsafe {
        let _pool = AutoreleasePool::new();
        let view_cls = toast_view_class(view_callbacks());
        let frame = CGRect::new(0.0, 0.0, PROMPT_WIDTH, PROMPT_HEIGHT);
        let alloc: Id = msg_send!(view_cls, sel(c"alloc") => Id);
        let view: Id = msg_send!(alloc, sel(c"initWithFrame:"); (frame, CGRect) => Id);
        assert!(!view.is_null());

        let complete_mode = RenderMode::InteractivePrompt {
            title: "Update Verified".to_owned(),
            current_version: "v1.0.1".to_owned(),
            target_version: "v1.0.2 · Stable".to_owned(),
            body: "Verified — restarting Discord...".to_owned(),
            primary_label: "Restarting...".to_owned(),
            secondary_label: "Later".to_owned(),
            progress: PromptProgress::Complete,
            is_busy: true,
            is_error: false,
            is_complete: true,
            hover: PromptHit::None,
            displayed_progress: 1.0,
            shimmer_pos: 0.0,
            icon_bob_px: 0.0,
            medallion_pulse: 0.0,
        };

        for (fname, mode, write_disk) in [
            ("update-popup-ready.png", ready_mode, true),
            ("update-popup-progress.png", progress_mode, true),
            ("update-popup-complete.png", complete_mode, false),
        ] {
            *TEST_RENDER_OVERRIDE.lock().unwrap() = Some(mode);
            let png = render_view_to_retina_png(view, PROMPT_WIDTH, PROMPT_HEIGHT)
                .expect("offscreen Retina PNG render must succeed");
            assert!(png.len() > 2048, "PNG {fname} unexpectedly tiny ({} bytes)", png.len());
            assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n", "{fname} must be valid PNG");
            // Check 2x Retina IHDR dimensions: 368*2 = 736, 156*2 = 312.
            let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
            let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
            assert_eq!((w, h), (736, 312), "expected 2x Retina dimensions for {fname}");
            if write_disk {
                if let Some(ref dir) = capture_dir {
                    fs::write(dir.join(fname), &png).unwrap();
                }
            }
        }
        *TEST_RENDER_OVERRIDE.lock().unwrap() = None;
        msg_send!(view, sel(c"release") => ());
    }
}
