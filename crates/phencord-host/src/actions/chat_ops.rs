//! Verified wrapper around Discord Phoenix's `ChatPaneOps` global singleton
//! (`TypeId` at `chat_pane_ops_typeid_rva`, getter `chat_pane_ops_get_rva`,
//! Reply slot `+0x00`, Edit slot `+0x10`).
//!
//! On `macos/aarch64`, dispatches Reply and Edit asynchronously on Discord's
//! UI thread through `actions::jobs::enqueue` -> `app::with_app_update` ->
//! `workspace::any_visible_pane` -> [`arm64::dispatch_pane_op`], failing
//! closed unless `LivePane`, `channel_id`, `EntityMap::read`,
//! `EntityMap::update`, and `ChatPaneOps` all agree.
//!
//! Deliberately does NOT dispatch `chat::ChatStartEdit` blind and keeps
//! unverified targets (`windows`, `linux`, `macos/x86_64`) fail-closed.

use std::sync::{
   PoisonError,
   RwLock,
   atomic::{
      AtomicBool,
      Ordering,
   },
};

use phencord_sigscan::Wave3HookSigs;

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
#[cfg(test)]
use super::app;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use super::{
   app,
   composer,
   jobs,
   workspace,
};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[path = "chat_ops_arm64.rs"]
mod arm64;

#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub(super) struct ChatPaneOpsAddrs {
   pub(super) typeid_va:   usize,
   pub(super) view_typeid: [u8; 16],
   pub(super) get_fn:      usize,
   pub(super) reply_va:    usize,
   pub(super) edit_va:     usize,
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PaneOp {
   Reply {
      message_id: u64,
      author_id:  Option<u64>,
      mention:    bool,
   },
   Edit {
      message_id: u64,
   },
}

static CHAT_OPS_ADDRS: RwLock<Option<ChatPaneOpsAddrs>> = RwLock::new(None);
static WARNED_UNAVAILABLE: AtomicBool = AtomicBool::new(false);

fn warn_unavailable_once(msg: &str) {
   if !WARNED_UNAVAILABLE.swap(true, Ordering::AcqRel) {
      log::debug!("{msg}");
   }
}

#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
fn chat_ops_addrs() -> Option<ChatPaneOpsAddrs> {
   *CHAT_OPS_ADDRS
      .read()
      .unwrap_or_else(PoisonError::into_inner)
}

/// Initializes live `ChatPaneOps` addresses from `Wave3HookSigs`. Attaches zero
/// inline hooks.
///
/// # Safety
/// `sigs` must come from a verified `ScanReport` of the current process image
/// mapped at `base_live`.
pub(super) unsafe fn init(base_live: usize, sigs: &Wave3HookSigs) {
   let (Some(view_typeid_rva), Some(typeid_rva), Some(get_rva), Some(reply_rva), Some(edit_rva)) = (
      sigs.chat_pane_view_typeid_rva,
      sigs.chat_pane_ops_typeid_rva,
      sigs.chat_pane_ops_get_rva,
      sigs.chat_pane_reply_rva,
      sigs.chat_pane_edit_rva,
   ) else {
      *CHAT_OPS_ADDRS
         .write()
         .unwrap_or_else(PoisonError::into_inner) = None;
      return;
   };
   let view_typeid_va = base_live.wrapping_add(view_typeid_rva as usize);
   let typeid_va = base_live.wrapping_add(typeid_rva as usize);
   let get_fn = base_live.wrapping_add(get_rva as usize);
   let reply_va = base_live.wrapping_add(reply_rva as usize);
   let edit_va = base_live.wrapping_add(edit_rva as usize);
   if view_typeid_va < 0x10000
      || typeid_va < 0x10000
      || get_fn < 0x10000
      || reply_va < 0x10000
      || edit_va < 0x10000
      || reply_va == edit_va
   {
      *CHAT_OPS_ADDRS
         .write()
         .unwrap_or_else(PoisonError::into_inner) = None;
      return;
   }
   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   {
      let mut view_typeid = [0u8; 16];
      // SAFETY: Caller guarantees `sigs` comes from the verified image mapped
      // at `base_live`, so `chat_pane_view_typeid_rva` points to a readable
      // 16-byte `TypeId` constant in rodata.
      unsafe {
         std::ptr::copy_nonoverlapping(view_typeid_va as *const u8, view_typeid.as_mut_ptr(), 16);
      }
      if view_typeid == [0u8; 16] {
         *CHAT_OPS_ADDRS
            .write()
            .unwrap_or_else(PoisonError::into_inner) = None;
         return;
      }
      *CHAT_OPS_ADDRS
         .write()
         .unwrap_or_else(PoisonError::into_inner) = Some(ChatPaneOpsAddrs {
         typeid_va,
         view_typeid,
         get_fn,
         reply_va,
         edit_va,
      });
      log::info!(
         "actions::chat_ops: sigs loaded (view_tid={view_typeid_rva:#x}, get={get_rva:#x}, reply={reply_rva:#x}, edit={edit_rva:#x})"
      );
   }
   #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
   {
      let _ = (view_typeid_va, typeid_va, get_fn, reply_va, edit_va);
      *CHAT_OPS_ADDRS
         .write()
         .unwrap_or_else(PoisonError::into_inner) = None;
      log::info!("actions::chat_ops: ChatPaneOps ABI not yet enabled on this target");
   }
}

/// Returns `true` when `ChatPaneOps` direct Reply/Edit dispatch is ready on
/// this target.
pub(crate) fn is_available() -> bool {
   #[cfg(test)]
   let set_by_a_test = test_hook::is_set();
   #[cfg(not(test))]
   let set_by_a_test = false;
   set_by_a_test || found_in_discord()
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn found_in_discord() -> bool {
   app::addrs_if_ready().is_some_and(|a| composer::has_pane_addrs(&a)) && chat_ops_addrs().is_some()
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
fn found_in_discord() -> bool {
   false
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn enqueue_op(channel_id: u64, op: PaneOp, label: &'static str) -> bool {
   if channel_id == 0 {
      return false;
   }
   let (Some(addrs), Some(ops)) = (app::addrs_if_ready(), chat_ops_addrs()) else {
      warn_unavailable_once(&format!(
         "actions::chat_ops::{label} unavailable (missing sigs or app)"
      ));
      return false;
   };
   if !composer::has_pane_addrs(&addrs) || addrs.entity_map_off.is_none() {
      warn_unavailable_once(&format!(
         "actions::chat_ops::{label} unavailable (missing pane layout)"
      ));
      return false;
   }
   jobs::enqueue(Box::new(move || {
      let ok = app::with_app_update(|app_ptr, a| {
         let layout = a.pane_layout()?;
         // SAFETY: UI thread inside App update wrapper; every pointer is
         // verified before calling `EntityMap::update` and `ChatPaneOps`.
         Some(unsafe {
            workspace::any_visible_pane(app_ptr, a, layout, |pane| {
               let Some(update_fn) = arm64::resolve_entity_map_update(pane.pane_vt, layout) else {
                  return false;
               };
               arm64::dispatch_pane_op(app_ptr, a, ops, pane, update_fn, channel_id, op)
            })
         })
      })
      .flatten()
      .unwrap_or(false);
      // Run `composer_mention` strictly after `with_app_update` returns so
      // runtime reply failures still fall back without re-entering App borrow.
      if !ok {
         if let PaneOp::Reply {
            author_id: Some(aid),
            ..
         } = op
         {
            let _ = crate::actions::composer_mention(channel_id, aid);
         }
      }
   }))
}

/// Requests native `ChatPaneOps` Reply (`+0x00`) for `message_id` in
/// `channel_id`.
///
/// Fails closed (`false`) synchronously when target ABI, sigscan, or pane
/// layout are unavailable so callers can execute safe fallbacks (such as
/// `actions::composer_mention`). When queued on macOS `arm64`, falls back to
/// `actions::composer_mention(channel_id, author_id)` if runtime pane dispatch
/// returns `false`.
pub(crate) fn start_reply(
   channel_id: u64,
   message_id: u64,
   author_id: Option<u64>,
   mention: bool,
) -> bool {
   #[cfg(test)]
   if let Some(res) = test_hook::try_reply(channel_id, message_id, mention) {
      return res;
   }
   if channel_id == 0 || message_id == 0 {
      return false;
   }
   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   {
      enqueue_op(
         channel_id,
         PaneOp::Reply {
            message_id,
            author_id,
            mention,
         },
         "start_reply",
      )
   }
   #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
   {
      let _ = (author_id, mention);
      warn_unavailable_once("actions::chat_ops::start_reply unavailable on this target");
      false
   }
}

/// Requests native `ChatPaneOps` Edit (`+0x10`) for `message_id` in
/// `channel_id`.
///
/// Fails closed (`false`) synchronously when target ABI, sigscan, or pane
/// layout are unavailable. Never dispatches unverified `chat::ChatStartEdit`
/// blind.
pub(crate) fn start_edit(channel_id: u64, message_id: u64) -> bool {
   #[cfg(test)]
   if let Some(res) = test_hook::try_edit(channel_id, message_id) {
      return res;
   }
   if channel_id == 0 || message_id == 0 {
      return false;
   }
   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   {
      enqueue_op(channel_id, PaneOp::Edit { message_id }, "start_edit")
   }
   #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
   {
      warn_unavailable_once("actions::chat_ops::start_edit unavailable on this target");
      false
   }
}

#[cfg(test)]
pub(crate) mod test_hook {
   use std::sync::{
      Mutex,
      PoisonError,
   };

   #[derive(Default)]
   struct State {
      reply_result: Option<bool>,
      edit_result:  Option<bool>,
      replies:      Vec<(u64, u64, bool)>,
      edits:        Vec<(u64, u64)>,
   }

   static STATE: Mutex<State> = Mutex::new(State {
      reply_result: None,
      edit_result:  None,
      replies:      Vec::new(),
      edits:        Vec::new(),
   });

   pub(crate) fn set_overrides(reply: Option<bool>, edit: Option<bool>) {
      let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
      st.reply_result = reply;
      st.edit_result = edit;
      st.replies.clear();
      st.edits.clear();
   }

   pub(super) fn is_set() -> bool {
      let st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
      st.reply_result.is_some() || st.edit_result.is_some()
   }

   pub(crate) fn take_replies() -> Vec<(u64, u64, bool)> {
      std::mem::take(&mut STATE.lock().unwrap_or_else(PoisonError::into_inner).replies)
   }

   pub(crate) fn take_edits() -> Vec<(u64, u64)> {
      std::mem::take(&mut STATE.lock().unwrap_or_else(PoisonError::into_inner).edits)
   }

   pub(super) fn try_reply(ch: u64, mid: u64, mention: bool) -> Option<bool> {
      let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
      let res = st.reply_result?;
      st.replies.push((ch, mid, mention));
      Some(res)
   }

   pub(super) fn try_edit(ch: u64, mid: u64) -> Option<bool> {
      let mut st = STATE.lock().unwrap_or_else(PoisonError::into_inner);
      let res = st.edit_result?;
      st.edits.push((ch, mid));
      Some(res)
   }
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
   *CHAT_OPS_ADDRS
      .write()
      .unwrap_or_else(PoisonError::into_inner) = None;
   WARNED_UNAVAILABLE.store(false, Ordering::Release);
   test_hook::set_overrides(None, None);
}

#[cfg(test)]
#[path = "chat_ops_tests.rs"]
mod tests;
