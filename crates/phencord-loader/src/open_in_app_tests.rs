use std::ffi::{c_char, c_void};
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::macos::{
    handle_open_url, is_http_scheme, open_rewritten_or_fallback, rust_to_nsurl, sel,
    workspace_has_handler, AutoreleasePool,
};

#[link(name = "AppKit", kind = "framework")]
#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn objc_msgSend();
}

unsafe fn shared_workspace() -> *mut c_void {
    // SAFETY: `+[NSWorkspace sharedWorkspace]` returns the AppKit singleton workspace.
    unsafe {
        let cls = objc_getClass(c"NSWorkspace".as_ptr());
        assert!(!cls.is_null());
        let msg: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        let ws = msg(cls, sel(c"sharedWorkspace"));
        assert!(!ws.is_null());
        ws
    }
}

#[test]
fn unregistered_scheme_fails_workspace_handler_check() {
    let _pool = AutoreleasePool::new();
    // SAFETY: Real `NSWorkspace` and `NSURL` created inside `_pool`.
    unsafe {
        let ws = shared_workspace();
        let url = rust_to_nsurl("phencord-unregistered-test-scheme://foo");
        assert!(!url.is_null());
        assert!(!workspace_has_handler(ws, url));
        assert!(!workspace_has_handler(ptr::null_mut(), url));
        assert!(!workspace_has_handler(ws, ptr::null_mut()));
    }
}

#[test]
fn http_and_https_pass_handler_checks() {
    assert!(is_http_scheme("http://example.com"));
    assert!(is_http_scheme("https://example.com"));
    assert!(is_http_scheme("HTTPS://example.com/path"));
    assert!(!is_http_scheme("phencord-unregistered-test-scheme://foo"));
    assert!(!is_http_scheme("spotify:track:123"));
    assert!(!is_http_scheme("no-scheme"));

    let _pool = AutoreleasePool::new();
    // SAFETY: Real `NSWorkspace` and HTTP(S) `NSURL`s created inside `_pool`.
    unsafe {
        let ws = shared_workspace();
        for u in ["http://example.com", "https://example.com"] {
            let url = rust_to_nsurl(u);
            assert!(!url.is_null());
            assert!(workspace_has_handler(ws, url), "expected handler for {u}");
        }
    }
}

#[test]
fn routing_skips_native_open_for_unregistered_scheme() {
    let _pool = AutoreleasePool::new();
    // SAFETY: Real `NSWorkspace` and `NSURL`s; mock `open` never invokes LaunchServices.
    unsafe {
        let ws = shared_workspace();
        let orig = rust_to_nsurl("https://example.com/game");
        let mut opened = Vec::new();
        let res = open_rewritten_or_fallback(
            Some("phencord-unregistered-test-scheme://foo"),
            orig,
            |uri| {
                let ptr = rust_to_nsurl(uri);
                (!ptr.is_null()).then_some(ptr)
            },
            |native_url| workspace_has_handler(ws, native_url),
            |url| {
                opened.push(url);
                1
            },
        );
        assert_eq!(res, 1);
        assert_eq!(opened, vec![orig]);
    }

    // Registered custom scheme opens native URL; failure falls back; HTTPS bypasses probe.
    let mut opened = Vec::new();
    let res = open_rewritten_or_fallback(
        Some("spotify:track:1"),
        "orig",
        Some,
        |_| true,
        |u| {
            opened.push(u);
            1
        },
    );
    assert_eq!((res, opened), (1, vec!["spotify:track:1"]));

    let mut opened = Vec::new();
    let res = open_rewritten_or_fallback(
        Some("spotify:track:1"),
        "orig",
        Some,
        |_| true,
        |u| {
            opened.push(u);
            u8::from(u == "orig")
        },
    );
    assert_eq!((res, opened), (1, vec!["spotify:track:1", "orig"]));

    let mut probed = false;
    let mut opened = Vec::new();
    let res = open_rewritten_or_fallback(
        Some("https://duckduckgo.com/?q=test"),
        "orig",
        Some,
        |_| {
            probed = true;
            false
        },
        |u| {
            opened.push(u);
            1
        },
    );
    assert_eq!(
        (res, probed, opened),
        (1, false, vec!["https://duckduckgo.com/?q=test"])
    );

    // No rewrite or invalid rewritten URL falls straight through to original URL.
    let mut opened = Vec::new();
    let res = open_rewritten_or_fallback(
        None,
        "orig",
        Some,
        |_| true,
        |u| {
            opened.push(u);
            1
        },
    );
    assert_eq!((res, opened), (1, vec!["orig"]));
}

#[test]
fn handle_open_url_drains_autorelease_pool_on_worker_thread() {
    static PROBE_OBJ: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" fn fake_orig(
        _this: *mut c_void,
        _cmd: *mut c_void,
        _url: *mut c_void,
    ) -> u8 {
        let obj = PROBE_OBJ.load(Ordering::Acquire) as *mut c_void;
        // SAFETY: `obj` is a retained `NSObject*`; `autorelease` registers it in the
        // active pool created by `handle_open_url`.
        unsafe {
            let msg: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const ());
            let _ = msg(obj, sel(c"autorelease"));
        }
        1
    }

    std::thread::spawn(|| {
        // SAFETY: Allocates a fresh `NSObject`, retains it once, lets `fake_orig`
        // autorelease one reference, then verifies `handle_open_url`'s pool drained it.
        unsafe {
            let cls = objc_getClass(c"NSObject".as_ptr());
            assert!(!cls.is_null());
            let msg_ptr: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const ());
            let msg_rc: unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize =
                std::mem::transmute(objc_msgSend as *const ());
            let msg_void: unsafe extern "C" fn(*mut c_void, *mut c_void) =
                std::mem::transmute(objc_msgSend as *const ());
            let obj = msg_ptr(msg_ptr(cls, sel(c"alloc")), sel(c"init"));
            assert!(!obj.is_null());
            let _ = msg_ptr(obj, sel(c"retain"));
            assert_eq!(msg_rc(obj, sel(c"retainCount")), 2);

            PROBE_OBJ.store(obj as usize, Ordering::Release);
            let res = handle_open_url(ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), fake_orig);
            PROBE_OBJ.store(0, Ordering::Release);
            assert_eq!(res, 1);

            let rc_after = msg_rc(obj, sel(c"retainCount"));
            msg_void(obj, sel(c"release"));
            assert_eq!(
                rc_after, 1,
                "expected handle_open_url autorelease pool to drain autoreleased object"
            );
        }
    })
    .join()
    .expect("worker thread panicked");
}
