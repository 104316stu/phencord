//! Native OS speech synthesis backend for `VcNarrator` (`vcNarrator`).
//!
//! Strictly lazy and non-blocking: zero threads or OS speech objects are created until
//! `VcNarrator` is enabled and actually speaks a voice-channel announcement.
//! - macOS: AppKit `NSSpeechSynthesizer` dispatched safely on `_dispatch_main_q`.
//! - Windows: native SAPI 5 COM `ISpVoice` on a dedicated STA worker thread (zero console flash).

use crate::plugins::voice_audio::NarratorUtterance;

/// Enqueues a `VcNarrator` utterance for asynchronous native OS speech playback.
#[cfg_attr(test, allow(dead_code))]
pub fn speak(utterance: NarratorUtterance) {
    if utterance.text.trim().is_empty() || utterance.volume <= 0.0 {
        return;
    }
    #[cfg(all(target_os = "macos", not(test)))]
    macos::speak(utterance);
    #[cfg(all(target_os = "windows", not(test)))]
    windows::speak(utterance);
    #[cfg(not(all(any(target_os = "macos", target_os = "windows"), not(test))))]
    let _ = utterance;
}

#[cfg(all(target_os = "macos", not(test)))]
mod macos {
    use std::ffi::{c_char, c_void, CStr, CString};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::NarratorUtterance;

    static SYNTH_PTR: AtomicUsize = AtomicUsize::new(0);

    #[link(name = "AppKit", kind = "framework")]
    #[link(name = "objc")]
    unsafe extern "C" {
        static _dispatch_main_q: c_void;
        fn dispatch_async_f(
            queue: *const c_void,
            context: *mut c_void,
            work: unsafe extern "C" fn(*mut c_void),
        );
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    #[inline]
    unsafe fn sel(name: &CStr) -> *mut c_void {
        // SAFETY: `name` is a NUL-terminated static ObjC selector name.
        unsafe { sel_registerName(name.as_ptr()) }
    }

    unsafe fn rust_to_nsstring(s: &str) -> *mut c_void {
        let Ok(cstr) = CString::new(s) else {
            return std::ptr::null_mut();
        };
        // SAFETY: Invoking `+[NSString stringWithUTF8String:]` with a valid NUL-terminated UTF-8 string.
        unsafe {
            let cls = objc_getClass(c"NSString".as_ptr());
            if cls.is_null() {
                return std::ptr::null_mut();
            }
            let f: unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const ());
            f(cls, sel(c"stringWithUTF8String:"), cstr.as_ptr())
        }
    }

    unsafe extern "C" fn speak_on_main(ctx: *mut c_void) {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` was produced by `Box::into_raw(Box::new(utterance))` in `speak()` and runs once.
        let utt = unsafe { Box::from_raw(ctx.cast::<NarratorUtterance>()) };
        // SAFETY: Dispatched onto `_dispatch_main_q`; manages singleton `NSSpeechSynthesizer` via verified ObjC selectors.
        let _ = std::panic::catch_unwind(|| unsafe {
            let msg0_ptr: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const ());
            let msg0_void: unsafe extern "C" fn(*mut c_void, *mut c_void) =
                std::mem::transmute(objc_msgSend as *const ());
            let msg1_f32: unsafe extern "C" fn(*mut c_void, *mut c_void, f32) =
                std::mem::transmute(objc_msgSend as *const ());
            let msg1_bool: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> u8 =
                std::mem::transmute(objc_msgSend as *const ());

            let mut synth = SYNTH_PTR.load(Ordering::Acquire) as *mut c_void;
            if synth.is_null() {
                let cls = objc_getClass(c"NSSpeechSynthesizer".as_ptr());
                if cls.is_null() {
                    return;
                }
                let alloc = msg0_ptr(cls, sel(c"alloc"));
                if alloc.is_null() {
                    return;
                }
                synth = msg0_ptr(alloc, sel(c"init"));
                if synth.is_null() {
                    return;
                }
                SYNTH_PTR.store(synth as usize, Ordering::Release);
            }

            msg0_void(synth, sel(c"stopSpeaking"));
            if let Some(ref voice) = utt.voice {
                let ns_voice = rust_to_nsstring(voice);
                if !ns_voice.is_null() {
                    let _ = msg1_bool(synth, sel(c"setVoice:"), ns_voice);
                }
            }
            msg1_f32(synth, sel(c"setVolume:"), utt.volume.clamp(0.0, 1.0) as f32);
            let wpm = (180.0 * utt.rate.clamp(0.1, 2.0)) as f32;
            msg1_f32(synth, sel(c"setRate:"), wpm);

            let ns_text = rust_to_nsstring(&utt.text);
            if !ns_text.is_null() {
                let _ = msg1_bool(synth, sel(c"startSpeakingString:"), ns_text);
            }
        });
    }

    pub fn speak(utterance: NarratorUtterance) {
        let boxed = Box::into_raw(Box::new(utterance)).cast::<c_void>();
        // SAFETY: `_dispatch_main_q` is GCD's static main queue; `speak_on_main` reclaims `boxed`.
        unsafe {
            dispatch_async_f(&_dispatch_main_q as *const c_void, boxed, speak_on_main);
        }
    }
}

#[cfg(all(target_os = "windows", not(test)))]
mod windows {
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::mpsc::{self, SyncSender};
    use std::sync::OnceLock;

    use super::NarratorUtterance;

    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const CLSCTX_ALL: u32 = 23;
    const SPF_ASYNC: u32 = 1;
    const SPF_IS_NOT_XML: u32 = 16;

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    // CLSID_SpVoice {96749377-3391-11D2-9EE3-00C04F797396}
    const CLSID_SP_VOICE: Guid = Guid {
        data1: 0x9674_9377,
        data2: 0x3391,
        data3: 0x11d2,
        data4: [0x9e, 0xe3, 0x00, 0xc0, 0x4f, 0x79, 0x73, 0x96],
    };

    // IID_ISpVoice {6C44DF74-72B9-4992-A1EC-EF996E0422D4}
    const IID_ISP_VOICE: Guid = Guid {
        data1: 0x6c44_df74,
        data2: 0x72b9,
        data3: 0x4992,
        data4: [0xa1, 0xec, 0xef, 0x99, 0x6e, 0x04, 0x22, 0xd4],
    };

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        fn CoCreateInstance(
            rclsid: *const Guid,
            p_unk_outer: *mut c_void,
            dw_cls_context: u32,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> i32;
        fn CoUninitialize();
    }

    static TX: OnceLock<SyncSender<NarratorUtterance>> = OnceLock::new();

    fn sender() -> &'static SyncSender<NarratorUtterance> {
        TX.get_or_init(|| {
            let (tx, rx) = mpsc::sync_channel::<NarratorUtterance>(4);
            let _ = std::thread::Builder::new()
                .name("phencord-narrator".to_owned())
                // SAFETY: Dedicated STA COM thread initializes SAPI 5 `ISpVoice` using verified
                // `sapi.h` vtable slots (2=Release, 20=Speak, 28=SetRate, 30=SetVolume) and
                // balances `Release` + `CoUninitialize` before exit.
                .spawn(move || unsafe {
                    let hr_init = CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED);
                    let mut voice: *mut c_void = ptr::null_mut();
                    let hr = CoCreateInstance(
                        &CLSID_SP_VOICE,
                        ptr::null_mut(),
                        CLSCTX_ALL,
                        &IID_ISP_VOICE,
                        &mut voice,
                    );
                    if hr < 0 || voice.is_null() {
                        log::warn!("narrator: SAPI ISpVoice init failed (hr={hr:#x})");
                        if hr_init >= 0 {
                            CoUninitialize();
                        }
                        return;
                    }
                    let vtbl = *(voice as *const *const *const c_void);
                    let speak_fn: unsafe extern "system" fn(*mut c_void, *const u16, u32, *mut u32) -> i32 =
                        std::mem::transmute(*vtbl.add(20));
                    let set_rate_fn: unsafe extern "system" fn(*mut c_void, i32) -> i32 =
                        std::mem::transmute(*vtbl.add(28));
                    let set_vol_fn: unsafe extern "system" fn(*mut c_void, u16) -> i32 =
                        std::mem::transmute(*vtbl.add(30));
                    let release_fn: unsafe extern "system" fn(*mut c_void) -> u32 =
                        std::mem::transmute(*vtbl.add(2));

                    while let Ok(utt) = rx.recv() {
                        let vol = (utt.volume.clamp(0.0, 1.0) * 100.0).round() as u16;
                        let rate = ((utt.rate.clamp(0.1, 2.0) - 1.0) * 6.0)
                            .round()
                            .clamp(-10.0, 10.0) as i32;
                        let _ = set_vol_fn(voice, vol);
                        let _ = set_rate_fn(voice, rate);
                        let clean = utt.text.replace('\0', " ");
                        let wide: Vec<u16> = clean.encode_utf16().chain(Some(0)).collect();
                        // `SPF_ASYNC` queues the text after what is still being spoken, so several
                        // voice events in a row are all announced (SAPI synchronously copies `wide`
                        // before returning).
                        let _ = speak_fn(
                            voice,
                            wide.as_ptr(),
                            SPF_ASYNC | SPF_IS_NOT_XML,
                            ptr::null_mut(),
                        );
                    }
                    let _ = release_fn(voice);
                    if hr_init >= 0 {
                        CoUninitialize();
                    }
                });
            tx
        })
    }

    pub fn speak(utterance: NarratorUtterance) {
        let _ = sender().try_send(utterance);
    }
}
