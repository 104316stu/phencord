//! Live UI tap: `HookCaps::UI` plugins see and change Discord's element tree while it is laid out.
//!
//! Two inline hooks, attached only once an enabled plugin asks for `HookCaps::UI`:
//! - every `Div` passes `Window::with_image_cache` (`UiTapSigs::div_layout_rva`) right before its
//!   children are laid out; plugins get it in `on_ui` and may insert, remove or hide there,
//! - every text passes the text model builder (`UiTapSigs::text_model_rva`); after the original
//!   ran, plugins may rewrite it in `on_ui_text`.
//!
//! A per-thread stack of the `Div`s being laid out gives ancestors (`msg#<id>` around a hover bar)
//! and text scopes. Discord reuses unchanged views between frames, so a change of plugins or of
//! their data needs a full re-layout of the main window ([`request_refresh`]).

mod alloc;
mod hook;
mod node;
mod raw;
mod table;
mod text;

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

use phencord_hook::InlineHook;
use phencord_sigscan::GpuiSigs;

pub(crate) use alloc::{owned_shared_string, rc_box};
pub use node::UiNode;
pub use text::UiText;

use table::Table;

type DivInteractivityFn = unsafe extern "C" fn(*mut u8) -> *mut u8;

/// Resolved addresses and offsets for this Discord build.
pub(crate) struct TapSyms {
    div_layout: usize,
    text_model: Option<usize>,
    div_interactivity: DivInteractivityFn,
    element_id_off: usize,
    style_off: usize,
    automation_id_off: Option<usize>,
    display_off: Option<usize>,
}

static SYMS: OnceLock<TapSyms> = OnceLock::new();
static ATTACH_LOCK: Mutex<()> = Mutex::new(());
/// Plugins are called only while this is set; the hooks stay attached once attached.
static ACTIVE: AtomicBool = AtomicBool::new(false);
static TABLE: RwLock<Option<Arc<Table>>> = RwLock::new(None);
/// Bumped with every new [`TABLE`]; the UI thread reloads its snapshot when it changes.
static GENERATION: AtomicU64 = AtomicU64::new(0);
/// The `gpui::Window` the `workspace` element was laid out in.
static MAIN_WINDOW: AtomicUsize = AtomicUsize::new(0);
static REFRESH_PENDING: AtomicBool = AtomicBool::new(false);
static REFRESH_RETRIES: AtomicU32 = AtomicU32::new(0);
/// Busy windows are retried this many times before the refresh is dropped.
const MAX_REFRESH_RETRIES: u32 = 8;

/// Stores the UI tap addresses. Attaches nothing.
///
/// # Safety
/// `base_live` must be the live base address of the running Discord image and `sigs` the GPUI
/// signatures sigscan verified against it.
pub unsafe fn init(base_live: usize, sigs: &GpuiSigs) {
    let Some(t) = sigs.ui_tap else {
        log::info!("ui_tap: not available in this Discord build, UI plugins stay inactive");
        return;
    };
    let Some(inter_rva) = sigs.div_interactivity_rva else {
        log::info!("ui_tap: Div::interactivity not found, UI plugins stay inactive");
        return;
    };
    let at = |rva: u64| base_live.wrapping_add(rva as usize);
    // SAFETY: both are Discord's allocator entry points verified by sigscan (`locate_ui_tap`).
    unsafe { alloc::set(at(t.alloc_rva), at(t.dealloc_rva)) };
    let _ = SYMS.set(TapSyms {
        div_layout: at(t.div_layout_rva),
        text_model: t.text_model_rva.map(at),
        // SAFETY: `inter_rva` is the verified `Div::interactivity` accessor.
        div_interactivity: unsafe {
            std::mem::transmute::<usize, DivInteractivityFn>(at(inter_rva))
        },
        element_id_off: t.element_id_off,
        style_off: t.style_off,
        automation_id_off: t.automation_id_off,
        display_off: sigs.style.as_ref().and_then(|s| s.display),
    });
}

/// Attaches both hooks once. Returns whether the `Div` hook is live.
fn attach() -> bool {
    let Some(syms) = SYMS.get() else {
        return false;
    };
    let _guard = ATTACH_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if hook::ORIG_DIV_LAYOUT.load(Ordering::Acquire) == 0 {
        // SAFETY: `div_layout` is the verified `with_image_cache` entry; the trampoline is
        // published into `ORIG_DIV_LAYOUT` before the prologue is patched.
        match unsafe {
            InlineHook::attach_into(
                syms.div_layout,
                hook::div_layout_detour as *const () as usize,
                &hook::ORIG_DIV_LAYOUT,
            )
        } {
            Ok(h) => {
                let _ = h.leak();
                log::info!("ui_tap: attached Div layout hook");
            }
            Err(e) => {
                log::warn!("ui_tap: Div layout hook failed: {e}");
                return false;
            }
        }
    }
    if let Some(addr) = syms.text_model {
        if hook::ORIG_TEXT_MODEL.load(Ordering::Acquire) == 0 {
            // SAFETY: `addr` is the verified text model builder; trampoline published first.
            match unsafe {
                InlineHook::attach_into(
                    addr,
                    hook::text_model_detour as *const () as usize,
                    &hook::ORIG_TEXT_MODEL,
                )
            } {
                Ok(h) => {
                    let _ = h.leak();
                    log::info!("ui_tap: attached text model hook");
                }
                Err(e) => log::warn!("ui_tap: text model hook failed, text scopes inactive: {e}"),
            }
        }
    }
    true
}

/// Follows the active plugins (called by `plugin_bus::ensure_caps`): attaches the hooks the first
/// time a UI plugin is enabled, rebuilds the target table, and lays the window out again when the
/// set of UI plugins or the config they read changed.
pub fn sync(wanted: bool) {
    let live = wanted && attach();
    let (plugins, config) = if live {
        crate::plugins::ui_plugins()
    } else {
        (Vec::new(), Arc::default())
    };
    let relayout = {
        let mut table = TABLE.write().unwrap_or_else(PoisonError::into_inner);
        let relayout = changes_layout(table.as_deref(), live, &plugins, &config);
        *table = live.then(|| Arc::new(Table::new(plugins, config)));
        relayout
    };
    GENERATION.fetch_add(1, Ordering::AcqRel);
    ACTIVE.store(live, Ordering::Release);
    if relayout {
        request_refresh();
    }
}

/// Whether going from `old`, the table in use, to `plugins` reading `config` changes what the
/// window shows: UI plugins came or went, or the config they read is another one.
fn changes_layout(
    old: Option<&Table>,
    live: bool,
    plugins: &[crate::plugins::UiPlugin],
    config: &Arc<phencord_common::PhencordConfig>,
) -> bool {
    match old {
        None => live,
        Some(old) => {
            let same_plugins = old
                .plugins
                .iter()
                .map(|p| p.index)
                .eq(plugins.iter().map(|p| p.index));
            !live || !same_plugins || !Arc::ptr_eq(&old.config, config)
        }
    }
}

/// Asks for a full re-layout of Discord's main window, from any thread.
pub fn request_refresh() {
    if MAIN_WINDOW.load(Ordering::Acquire) == 0 {
        // Nothing laid out yet: the first frame shows the plugins anyway.
        return;
    }
    if !REFRESH_PENDING.swap(true, Ordering::AcqRel) {
        crate::native_input::schedule_ui_tap();
    }
}

/// Runs on Discord's UI thread for messages posted by [`request_refresh`].
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub fn on_ui_thread() {
    if !REFRESH_PENDING.swap(false, Ordering::AcqRel) {
        return;
    }
    let window = MAIN_WINDOW.load(Ordering::Acquire);
    if window == 0 {
        return;
    }
    if crate::settings::refresh_host_window(window as *mut c_void) {
        REFRESH_RETRIES.store(0, Ordering::Release);
    } else if REFRESH_RETRIES.fetch_add(1, Ordering::AcqRel) < MAX_REFRESH_RETRIES {
        REFRESH_PENDING.store(true, Ordering::Release);
        crate::native_input::schedule_ui_tap();
    } else {
        REFRESH_RETRIES.store(0, Ordering::Release);
    }
}

/// Forgets the main window when the host window is destroyed.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn forget_window() {
    MAIN_WINDOW.store(0, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use phencord_common::PhencordConfig;

    use super::changes_layout;
    use super::table::Table;
    use crate::plugins::UiPlugin;

    #[test]
    fn layout_follows_the_plugins_and_their_config() {
        let config: Arc<PhencordConfig> = Arc::default();
        let a = UiPlugin {
            index: 1,
            targets: &[],
            text_scopes: &[],
        };
        let b = UiPlugin { index: 2, ..a };
        let old = Table::new(vec![a], Arc::clone(&config));
        assert!(!changes_layout(Some(&old), true, &[a], &config));
        assert!(
            changes_layout(Some(&old), true, &[a], &Arc::default()),
            "new config"
        );
        assert!(
            changes_layout(Some(&old), true, &[a, b], &config),
            "plugin enabled"
        );
        assert!(changes_layout(Some(&old), false, &[], &config), "tap off");
        assert!(
            changes_layout(Some(&old), false, &[a], &config),
            "tap off, same plugins"
        );
        assert!(changes_layout(None, true, &[a], &config), "tap on");
        assert!(!changes_layout(None, false, &[], &config));
    }
}
