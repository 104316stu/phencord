//! ABI-verified Wave 3 native runtime detours (part 1):
//! - `pictureInPicture`: `media_pip_gate_2_rva`, `media_pip_gate_3_rva`
//! - `voiceMessages`: `voice_msg_recording_exp_rva`,
//!   `voice_msg_recording_gate_rva`
//! - `revealAllSpoilers`: `spoiler_inline_revealed_rva`,
//!   `spoiler_app_revealed_rva`, `spoiler_state_revealed_rva`
//! - `showHiddenThings`: `mod_view_perm_gate_rva`
//! - `alwaysTrust`: `suspicious_download_rva` (`sret` `Option`, `None =
//!   u64::MAX`)
//!
//! Every detour checks its lock-free policy atomic first and passes through
//! immediately to the original trampoline when disabled. Trampolines are
//! published strictly before patching via `InlineHook::attach_into` /
//! `attach_sret_into`.

use std::{
   ffi::c_void,
   sync::atomic::{
      AtomicUsize,
      Ordering,
   },
};

use phencord_sigscan::Wave3HookSigs;

use super::{
   install_plugin_hooks::attach_once,
   retry::SyncOutcome,
   wave3_hooks_part2,
   wave3_hooks_part3,
   wave3_policy::{
      POLICY_PICTURE_IN_PICTURE,
      POLICY_REVEAL_ALL_SPOILERS,
      POLICY_SHOW_HIDDEN_MOD_VIEW,
      POLICY_VOICE_MESSAGES,
      is_policy_enabled,
   },
};

/// Result of attempting to install ABI-verified Wave 3 runtime hooks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wave3InstallSummary {
   pub installed: usize,
   pub skipped:   usize,
   pub failed:    usize,
}

impl Wave3InstallSummary {
   pub(super) fn merge(&mut self, other: Self) {
      self.installed += other.installed;
      self.skipped += other.skipped;
      self.failed += other.failed;
   }
}

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
const MAX_URL_SLICE_BYTES: usize = 8192;
const SPOILER_KIND_USER: u8 = 4;

static ORIG_MEDIA_PIP_GATE_2: AtomicUsize = AtomicUsize::new(0);
static ORIG_MEDIA_PIP_GATE_3: AtomicUsize = AtomicUsize::new(0);
static ORIG_VOICE_MSG_EXP: AtomicUsize = AtomicUsize::new(0);
static ORIG_VOICE_MSG_GATE: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_SPOILER_INLINE: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_SPOILER_APP: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_SPOILER_STATE: AtomicUsize = AtomicUsize::new(0);
static ORIG_MOD_VIEW_PERM: AtomicUsize = AtomicUsize::new(0);
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
static ORIG_SUSPICIOUS_DOWNLOAD: AtomicUsize = AtomicUsize::new(0);

type SessionBoolFn = unsafe extern "C" fn(*const c_void) -> u8;
type SpoilerInlineFn = unsafe extern "C" fn(*const c_void, u64, u16) -> u8;
type SpoilerItemFn = unsafe extern "C" fn(*const c_void, u64, u64, u8, u8) -> u8;
type ModViewPermFn = unsafe extern "C" fn(*const c_void, u64) -> u8;
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
type SuspiciousDownloadFn = unsafe extern "C" fn(*mut u64, *const u8, usize) -> *mut u64;

/// Installs every ABI-verified Wave 3 hook whose RVA is present in `sigs`.
///
/// Safe to call with `Wave3HookSigs::default()` (all `None`, attaches zero
/// hooks). Non-`None` RVAs must belong to the live image at `base_live`.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn install_wave3_hooks(base_live: usize, sigs: &Wave3HookSigs) -> Wave3InstallSummary {
   let mut outcome = SyncOutcome::default();
   // SAFETY: Callers pass RVAs validated against `base_live` (or `None`).
   unsafe { sync_wave3_hooks_inner(base_live, sigs, &mut outcome, false) }
}

/// Lazily attaches only those ABI-verified Wave 3 detours whose own policy bit
/// is currently active and whose trampoline slot is still `0`, preserving
/// `HookError::Busy` retries.
///
/// # Safety
/// Every `Some(rva)` in `sigs` must point to the matching validated Discord
/// Phoenix function entry in the image loaded at `base_live`.
pub(super) unsafe fn sync_wave3_hooks(
   base_live: usize,
   sigs: &Wave3HookSigs,
   outcome: &mut SyncOutcome,
) -> Wave3InstallSummary {
   // SAFETY: Caller guarantees every `Some(rva)` in `sigs` matches `base_live`.
   unsafe { sync_wave3_hooks_inner(base_live, sigs, outcome, true) }
}

unsafe fn sync_wave3_hooks_inner(
   base_live: usize,
   sigs: &Wave3HookSigs,
   outcome: &mut SyncOutcome,
   only_active: bool,
) -> Wave3InstallSummary {
   let mut summary = Wave3InstallSummary::default();
   let attach_all = !only_active;
   let pip_on = attach_all || is_policy_enabled(POLICY_PICTURE_IN_PICTURE);
   let voice_on = attach_all || is_policy_enabled(POLICY_VOICE_MESSAGES);
   let spoilers_on = attach_all || is_policy_enabled(POLICY_REVEAL_ALL_SPOILERS);
   let mod_view_on = attach_all || is_policy_enabled(POLICY_SHOW_HIDDEN_MOD_VIEW);

   // SAFETY: Each target below has a verified scalar/sret ABI matching its
   // detour on both `arm64` and `x86_64` (SysV and Win64); macOS-arm64-only
   // `sret` niche layouts are cfg-gated.
   unsafe {
      attach_if_needed(
         &mut summary,
         pip_on,
         base_live,
         sigs.media_pip_gate_2_rva,
         detour_media_pip_gate_2 as *const () as usize,
         &ORIG_MEDIA_PIP_GATE_2,
         false,
         outcome,
      );
      attach_if_needed(
         &mut summary,
         pip_on,
         base_live,
         sigs.media_pip_gate_3_rva,
         detour_media_pip_gate_3 as *const () as usize,
         &ORIG_MEDIA_PIP_GATE_3,
         false,
         outcome,
      );
      attach_if_needed(
         &mut summary,
         voice_on,
         base_live,
         sigs.voice_msg_recording_exp_rva,
         detour_voice_msg_recording_exp as *const () as usize,
         &ORIG_VOICE_MSG_EXP,
         false,
         outcome,
      );
      attach_if_needed(
         &mut summary,
         voice_on,
         base_live,
         sigs.voice_msg_recording_gate_rva,
         detour_voice_msg_recording_gate as *const () as usize,
         &ORIG_VOICE_MSG_GATE,
         false,
         outcome,
      );
      attach_if_needed(
         &mut summary,
         spoilers_on,
         base_live,
         sigs.spoiler_inline_revealed_rva,
         detour_spoiler_inline_revealed as *const () as usize,
         &ORIG_SPOILER_INLINE,
         false,
         outcome,
      );
      attach_if_needed(
         &mut summary,
         spoilers_on,
         base_live,
         sigs.spoiler_app_revealed_rva,
         detour_spoiler_app_revealed as *const () as usize,
         &ORIG_SPOILER_APP,
         false,
         outcome,
      );
      attach_if_needed(
         &mut summary,
         spoilers_on,
         base_live,
         sigs.spoiler_state_revealed_rva,
         detour_spoiler_state_revealed as *const () as usize,
         &ORIG_SPOILER_STATE,
         false,
         outcome,
      );
      attach_if_needed(
         &mut summary,
         mod_view_on,
         base_live,
         sigs.mod_view_perm_gate_rva,
         detour_mod_view_perm_gate as *const () as usize,
         &ORIG_MOD_VIEW_PERM,
         false,
         outcome,
      );
      #[cfg(any(
         all(target_os = "macos", target_arch = "aarch64"),
         all(target_os = "windows", target_arch = "x86_64")
      ))]
      {
         let trust_on = attach_all || is_policy_enabled(super::wave3_policy::POLICY_ALWAYS_TRUST);
         attach_if_needed(
            &mut summary,
            trust_on,
            base_live,
            sigs.suspicious_download_rva,
            detour_suspicious_download as *const () as usize,
            &ORIG_SUSPICIOUS_DOWNLOAD,
            true,
            outcome,
         );
      }
      #[cfg(not(any(
         all(target_os = "macos", target_arch = "aarch64"),
         all(target_os = "windows", target_arch = "x86_64")
      )))]
      if attach_all {
         summary.skipped += usize::from(sigs.suspicious_download_rva.is_some());
      }
      summary.merge(wave3_hooks_part2::install_part2(
         base_live,
         sigs,
         outcome,
         only_active,
      ));
      summary.merge(wave3_hooks_part3::install_part3(
         base_live,
         sigs,
         outcome,
         only_active,
      ));
      super::wave4_hooks::sync_wave4_hooks(base_live, sigs, attach_all, outcome, &mut summary);
   }

   if !only_active {
      summary.skipped += wave3_hooks_part2::count_deferred_present(sigs);
   }
   if !only_active || summary.installed > 0 || summary.failed > 0 {
      log::info!(
         "plugin_bus: wave3 hooks installed={} skipped={} failed={}",
         summary.installed,
         summary.skipped,
         summary.failed
      );
   }
   summary
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn attach_if_needed(
   summary: &mut Wave3InstallSummary,
   enabled: bool,
   base_live: usize,
   rva: Option<u64>,
   detour: usize,
   slot: &AtomicUsize,
   sret: bool,
   outcome: &mut SyncOutcome,
) {
   if !enabled || slot.load(Ordering::Acquire) != 0 {
      return;
   }
   // SAFETY: Caller guarantees `rva` matches `detour` and `sret`.
   unsafe { record_attach(summary, base_live, rva, detour, slot, sret, outcome) };
}

unsafe fn record_attach(
   summary: &mut Wave3InstallSummary,
   base_live: usize,
   rva: Option<u64>,
   detour: usize,
   slot: &AtomicUsize,
   sret: bool,
   outcome: &mut SyncOutcome,
) {
   if rva.is_none() {
      summary.skipped += 1;
      return;
   }
   let was_attached = slot.load(Ordering::Acquire) != 0;
   // SAFETY: Caller guarantees `rva` matches `detour` and `sret`.
   let attached = unsafe { attach_once(base_live, rva, detour, slot, sret, outcome) };
   if attached && !was_attached {
      summary.installed += 1;
   } else if !attached {
      summary.failed += 1;
   }
}

unsafe extern "C" fn detour_media_pip_gate_2(session: *const c_void) -> u8 {
   if is_policy_enabled(POLICY_PICTURE_IN_PICTURE) {
      return 1;
   }
   let tramp = ORIG_MEDIA_PIP_GATE_2.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: Published by `attach_into` for `media_pip_gate_2` (`fn(*const _)
   // -> bool`).
   let orig: SessionBoolFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original argument unchanged.
   unsafe { orig(session) }
}

unsafe extern "C" fn detour_media_pip_gate_3(session: *const c_void) -> u8 {
   if is_policy_enabled(POLICY_PICTURE_IN_PICTURE) {
      return 1;
   }
   let tramp = ORIG_MEDIA_PIP_GATE_3.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: Published by `attach_into` for `media_pip_gate_3` (`fn(*const _)
   // -> bool`).
   let orig: SessionBoolFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original argument unchanged.
   unsafe { orig(session) }
}

unsafe extern "C" fn detour_voice_msg_recording_exp(session: *const c_void) -> u8 {
   if is_policy_enabled(POLICY_VOICE_MESSAGES) {
      return 1;
   }
   let tramp = ORIG_VOICE_MSG_EXP.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: Published by `attach_into` for `voice_msg_recording_exp`
   // (`fn(*const _) -> bool`).
   let orig: SessionBoolFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original argument unchanged.
   unsafe { orig(session) }
}

/// Primary voice-message recording gate (`0xb83cb3c` on `2.0.101686`).
/// Callers (`0x4165de4`) guard audio-backend readiness via `vtable[+0x3f8]`
/// before recording starts, and handle `None` cleanly (`0x4165dbc`).
unsafe extern "C" fn detour_voice_msg_recording_gate(session: *const c_void) -> u8 {
   if is_policy_enabled(POLICY_VOICE_MESSAGES) {
      return 1;
   }
   let tramp = ORIG_VOICE_MSG_GATE.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: Published by `attach_into` for `voice_msg_recording_gate`
   // (`fn(*const _) -> bool`).
   let orig: SessionBoolFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original argument unchanged.
   unsafe { orig(session) }
}

pub(super) unsafe extern "C" fn detour_spoiler_inline_revealed(
   ctx: *const c_void,
   msg_id: u64,
   spoiler_idx: u16,
) -> u8 {
   if super::spoiler_reveal::is_spoiler_revealed(msg_id) {
      return 1;
   }
   let tramp = ORIG_SPOILER_INLINE.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: Published by `attach_into` for `spoiler_inline_revealed`.
   let orig: SpoilerInlineFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(ctx, msg_id, spoiler_idx) }
}

pub(super) unsafe extern "C" fn detour_spoiler_app_revealed(
   app: *const c_void,
   msg_id: u64,
   item_id: u64,
   spoiler_kind: u8,
   reveal_pref: u8,
) -> u8 {
   if spoiler_kind == SPOILER_KIND_USER && super::spoiler_reveal::is_spoiler_revealed(msg_id) {
      return 1;
   }
   let tramp = ORIG_SPOILER_APP.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: Published by `attach_into` for `spoiler_app_revealed`.
   let orig: SpoilerItemFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(app, msg_id, item_id, spoiler_kind, reveal_pref) }
}

pub(super) unsafe extern "C" fn detour_spoiler_state_revealed(
   state: *const c_void,
   msg_id: u64,
   item_id: u64,
   spoiler_kind: u8,
   reveal_pref: u8,
) -> u8 {
   if spoiler_kind == SPOILER_KIND_USER && super::spoiler_reveal::is_spoiler_revealed(msg_id) {
      return 1;
   }
   let tramp = ORIG_SPOILER_STATE.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: Published by `attach_into` for `spoiler_state_revealed`.
   let orig: SpoilerItemFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(state, msg_id, item_id, spoiler_kind, reveal_pref) }
}

unsafe extern "C" fn detour_mod_view_perm_gate(store: *const c_void, guild_id: u64) -> u8 {
   if is_policy_enabled(POLICY_SHOW_HIDDEN_MOD_VIEW) {
      return 1;
   }
   let tramp = ORIG_MOD_VIEW_PERM.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: Published by `attach_into` for `mod_view_perm_gate` (`fn(*const _,
   // u64) -> bool`).
   let orig: ModViewPermFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(store, guild_id) }
}

/// Returns `true` iff the `alwaysTrust` `file` policy bit is enabled and
/// `url` uses an HTTP or HTTPS scheme. Never consults `url_confirm_policy`.
#[cfg(any(
   test,
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
pub(super) fn should_bypass_suspicious_download(url: &str) -> bool {
   use super::wave3_policy::{
      POLICY_ALWAYS_TRUST,
      is_http_or_https_url,
   };
   is_policy_enabled(POLICY_ALWAYS_TRUST) && is_http_or_https_url(url)
}

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64")
))]
unsafe extern "C" fn detour_suspicious_download(
   sret: *mut u64,
   url_ptr: *const u8,
   url_len: usize,
) -> *mut u64 {
   use std::panic::{
      self,
      AssertUnwindSafe,
   };

   use super::wave3_policy::POLICY_ALWAYS_TRUST;

   if is_policy_enabled(POLICY_ALWAYS_TRUST)
      && !sret.is_null()
      && !url_ptr.is_null()
      && url_len > 0
      && url_len <= MAX_URL_SLICE_BYTES
   {
      let skip = panic::catch_unwind(AssertUnwindSafe(|| {
         // SAFETY: `url_ptr`/`url_len` is a valid bounded `&str` borrowed from
         // Discord's `suspicious_download` caller.
         let bytes = unsafe { std::slice::from_raw_parts(url_ptr, url_len) };
         let Ok(url) = std::str::from_utf8(bytes) else {
            return false;
         };
         should_bypass_suspicious_download(url)
      }))
      .unwrap_or(false);
      if skip {
         // SAFETY: `suspicious_download` returns `Option<...>` whose `None`
         // niche is `u64::MAX` at `*sret` (verified at `0xd2f5b04`,
         // `0xd2f5bd8`, `0xd2f5cf0` on macOS `arm64` `2.0.101686`).
         unsafe { sret.write_unaligned(u64::MAX) };
         return sret;
      }
   }
   let tramp = ORIG_SUSPICIOUS_DOWNLOAD.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: Published by `attach_sret_into` for `suspicious_download`.
   let orig: SuspiciousDownloadFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding Discord's original arguments unchanged.
   unsafe { orig(sret, url_ptr, url_len) }
}
