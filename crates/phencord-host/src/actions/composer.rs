//! Visible chat-pane channel query and composer read / insert / replace /
//! mention.

use super::{
   abi::{
      self,
      OutBuf,
   },
   app::{
      self,
      DiscordString,
      ResolvedActions,
   },
   jobs,
   workspace::{
      read_usize_le,
      resolve_workspace,
      with_visible_pane,
   },
};

const MAX_COMPOSER_READ_BYTES: usize = 1024 * 1024;

fn has_pane_addrs(a: &ResolvedActions) -> bool {
   a.has_update_wrapper()
      && a.platform_state.is_some()
      && a.window_workspace.is_some()
      && a.entity_map_read.is_some()
      && a.dealloc.is_some()
      && a.windows_slot_layout().is_some()
      && a.platform_state_layout().is_some()
      && a.pane_layout().is_some()
}

pub(super) fn has_visible_channel_addrs() -> bool {
   app::addrs_if_ready().is_some_and(|a| has_pane_addrs(&a))
}

fn visible_channel_inner(unowned: bool, cb: impl FnOnce(Option<u64>) + Send + 'static) -> bool {
   let Some(addrs) = app::addrs_if_ready() else {
      return false;
   };
   if !has_pane_addrs(&addrs) {
      app::warn_once(
         app::WARN_VISIBLE_CHANNEL,
         "actions: visible_channel skipped (missing scanner addresses or layout)",
      );
      return false;
   }
   let job = Box::new(move || {
      let sampled = app::with_app_update(|app_ptr, a| {
         let ch = read_visible_pane_channel(app_ptr, a);
         let guild_update =
            ch.and_then(|id| super::store::lookup_channel_guild_in_update(app_ptr, a, id));
         (ch, guild_update)
      });
      // Only overwrite the cached location when `with_app_update` actually ran;
      // a skipped update must preserve valid IDs seen by
      // `detour_select_channel`.
      let result = match sampled {
         Some((ch, guild_update)) => {
            super::active_channel::record_active_location(ch, guild_update);
            ch
         },
         None => None,
      };
      // Run callback on UI thread strictly AFTER `with_app_update` has dropped
      // `[App - 8]`. Refresh the cached active guild ID asynchronously when
      // store addresses are available.
      match result {
         Some(ch) if super::store::store_addrs().is_some() => {
            let _ = super::store::read(
               move |s| s.channel(ch).and_then(|c| c.guild_id),
               |gid| super::profile::set_active_guild_id(gid.flatten()),
            );
         },
         None => super::profile::set_active_guild_id(None),
         Some(_) => {},
      }
      cb(result);
   });
   if unowned {
      jobs::enqueue_unowned(job)
   } else {
      jobs::enqueue(job)
   }
}

fn read_visible_pane_channel(app_ptr: usize, a: &ResolvedActions) -> Option<u64> {
   #[cfg(test)]
   if let Some(ch) = super::tests::fake_visible_channel() {
      return ch;
   }
   let layout = a.pane_layout()?;
   // SAFETY: UI thread inside App update wrapper; derived `channel_slot`
   // returns `(tag, id)`.
   unsafe {
      with_visible_pane(app_ptr, a, layout, |pane| {
         let f = *((pane.pane_vt + layout.channel_slot) as *const usize);
         if f == 0 {
            return None;
         }
         let (tag, ch) = abi::call_ret2_2(f, pane.pane_obj, app_ptr);
         (tag != 0 && ch != 0).then_some(ch as u64)
      })
      .flatten()
   }
}

/// Reads the channel ID of the visible chat pane, refreshes the cached active
/// channel/guild atomics, and invokes `cb` on the UI thread outside any update.
pub(crate) fn visible_channel(cb: impl FnOnce(Option<u64>) + Send + 'static) -> bool {
   visible_channel_inner(false, cb)
}

pub(super) fn refresh_active_channel(guard: super::active_channel::RefreshGuard) -> bool {
   visible_channel_inner(true, move |_| drop(guard))
}

/// Inserts `text` at the cursor / over the selection in the visible chat pane
/// composer.
pub(crate) fn composer_insert(text: &str, focus: bool) -> bool {
   let Some(addrs) = app::addrs_if_ready() else {
      return false;
   };
   if !has_pane_addrs(&addrs) {
      app::warn_once(
         app::WARN_COMPOSER_INSERT,
         "actions: composer_insert skipped (missing scanner addresses or layout)",
      );
      return false;
   }
   let owned = text.to_owned();
   jobs::enqueue(Box::new(move || {
      app::with_app_update(|app_ptr, a| {
         #[cfg(test)]
         if super::tests::record_action_call("composer_insert", &format!("{focus}:{owned}")) {
            return;
         }
         let Some(layout) = a.pane_layout() else {
            return;
         };
         // SAFETY: UI thread inside App update wrapper; derived `insert_slot`
         // borrows `&str`.
         unsafe {
            let _ = with_visible_pane(app_ptr, a, layout, |pane| {
               let f = *((pane.pane_vt + layout.insert_slot) as *const usize);
               if f != 0 {
                  let insert: unsafe extern "C" fn(usize, *const u8, usize, u8, usize, usize) =
                     std::mem::transmute(f);
                  insert(
                     pane.pane_obj,
                     owned.as_ptr(),
                     owned.len(),
                     u8::from(focus),
                     pane.window_ptr,
                     app_ptr,
                  );
               }
            });
         }
      });
   }))
}

/// Replaces the entire text in the visible chat pane composer using Discord's
/// allocator.
pub(crate) fn composer_replace(text: &str) -> bool {
   let Some(addrs) = app::addrs_if_ready() else {
      return false;
   };
   if !has_pane_addrs(&addrs) || addrs.alloc.is_none() {
      app::warn_once(
         app::WARN_COMPOSER_REPLACE,
         "actions: composer_replace skipped (missing scanner addresses or layout)",
      );
      return false;
   }
   let owned = text.to_owned();
   jobs::enqueue(Box::new(move || {
      app::with_app_update(|app_ptr, a| {
         #[cfg(test)]
         if super::tests::record_action_call("composer_replace", &owned) {
            return;
         }
         let Some(layout) = a.pane_layout() else {
            return;
         };
         // SAFETY: UI thread inside App update wrapper; derived `replace_slot`
         // takes ownership of a Discord-allocated `String`.
         unsafe {
            let _ = with_visible_pane(app_ptr, a, layout, |pane| {
               let f = *((pane.pane_vt + layout.replace_slot) as *const usize);
               if f == 0 {
                  return;
               }
               let Some(mut dstr) = app::discord_string_from_str(a, &owned) else {
                  return;
               };
               let replace: unsafe extern "C" fn(usize, *mut DiscordString, usize) =
                  std::mem::transmute(f);
               replace(pane.pane_obj, &raw mut dstr, app_ptr);
            });
         }
      });
   }))
}

/// Reads the current composer text of the visible chat pane and invokes `cb` on
/// the UI thread.
pub(crate) fn composer_text(cb: impl FnOnce(Option<String>) + Send + 'static) -> bool {
   let Some(addrs) = app::addrs_if_ready() else {
      return false;
   };
   if !has_pane_addrs(&addrs) {
      app::warn_once(
         app::WARN_COMPOSER_TEXT,
         "actions: composer_text skipped (missing scanner addresses or layout)",
      );
      return false;
   }
   jobs::enqueue(Box::new(move || {
      let result = app::with_app_update(|app_ptr, a| {
         #[cfg(test)]
         if let Some(txt) = super::tests::fake_composer_text() {
            return txt;
         }
         let layout = a.pane_layout()?;
         // SAFETY: UI thread inside App update wrapper; derived `get_text_slot`
         // writes a Discord-allocated `String` into our canary-guarded
         // `OutBuf<0x30>`.
         unsafe {
            with_visible_pane(app_ptr, a, layout, |pane| {
               let f = *((pane.pane_vt + layout.get_text_slot) as *const usize);
               if f == 0 {
                  return None;
               }
               let mut out = OutBuf::<0x30>::new();
               abi::call_sret_2(f, out.as_mut_ptr(), pane.pane_obj, app_ptr);
               if !out.check_canary("composer_get_text") {
                  return None;
               }
               let cap = read_usize_le(&out.data, 0);
               let ptr = read_usize_le(&out.data, 8) as *mut u8;
               let len = read_usize_le(&out.data, 16);
               let text = if len == 0 {
                  Some(String::new())
               } else if !ptr.is_null() && len <= MAX_COMPOSER_READ_BYTES {
                  let bytes = std::slice::from_raw_parts(ptr, len);
                  Some(String::from_utf8_lossy(bytes).into_owned())
               } else {
                  None
               };
               if cap != 0 {
                  app::discord_dealloc(a, ptr, cap, 1);
               }
               text
            })
            .flatten()
         }
      })
      .flatten();
      cb(result);
   }))
}

/// Inserts a mention of `user` into the visible composer for `channel` via
/// Discord's mention helper.
pub(crate) fn composer_mention(channel: u64, user: u64) -> bool {
   if channel == 0 || user == 0 {
      return false;
   }
   let Some(addrs) = app::addrs_if_ready() else {
      return false;
   };
   if !addrs.has_update_wrapper()
      || addrs.platform_state.is_none()
      || addrs.window_workspace.is_none()
      || addrs.entity_map_read.is_none()
      || addrs.entity_map_off.is_none()
      || addrs.windows_slot_layout().is_none()
      || addrs.platform_state_layout().is_none()
      || addrs.composer_mention.is_none()
   {
      app::warn_once(
         app::WARN_COMPOSER_MENTION,
         "actions: composer_mention skipped (missing scanner addresses or layout)",
      );
      return false;
   }
   let text = format!("<@{user}>");
   jobs::enqueue(Box::new(move || {
      app::with_app_update(|app_ptr, a| {
         #[cfg(test)]
         if super::tests::record_action_call("composer_mention", &format!("{channel}:{text}")) {
            return;
         }
         let (Some(mention_fn), Some(entity_map_off)) = (a.composer_mention, a.entity_map_off)
         else {
            return;
         };
         // SAFETY: UI thread inside App update wrapper. Disassembly of
         // `0x70baec8` (Win) / `0x3f7a728` (Mac) confirms `cx` is dereferenced
         // only at `+0` for `&mut App`.
         unsafe {
            let Some(ws) = resolve_workspace(app_ptr, a, entity_map_off) else {
               return;
            };
            let mut cx_app = app_ptr;
            let mention: unsafe extern "C" fn(usize, u8, u64, *const u8, usize, usize, *mut usize) =
               std::mem::transmute(mention_fn);
            mention(
               ws.ws_ptr,
               1,
               channel,
               text.as_ptr(),
               text.len(),
               ws.window_ptr,
               &raw mut cx_app,
            );
         }
      });
   }))
}
