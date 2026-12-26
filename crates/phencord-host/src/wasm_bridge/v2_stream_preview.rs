//! Opens the preview picture of a stream for `biggerStreamPreview`, without
//! adding WIT surface area: the plugin names the stream in a panel of its own
//! while it handles a click in a menu, and the picture is asked from Discord
//! strictly outside the `BRIDGE` lock.

#![forbid(unsafe_code)]

use std::{
   cell::Cell,
   sync::{
      Mutex,
      PoisonError,
   },
};

use phencord_sdk::{
   filter_url_query_params,
   types::HostError,
};
use phencord_wasm_host::{
   security_v2::{
      MAX_URL_BYTES,
      is_public_hostname,
      parse_safe_url,
   },
   security_v2_ops::is_valid_snowflake,
};
use serde::Deserialize;

use super::registry::plugin_has_discord_rest_read_grant;
use crate::plugins::api::actions::{
   Method,
   RestError,
   RestResponse,
   ToastKind,
};

const OWNER_PLUGIN_ID: &str = "biggerStreamPreview";
/// Never stored in `panel_snapshots`.
const OPEN_PANEL_ID: &str = "biggerStreamPreview:open";
const MAX_PAYLOAD_BYTES: usize = 256;
const NO_PREVIEW: &str = "This stream has no preview yet";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Stream {
   user_id:    String,
   channel_id: String,
   guild_id:   Option<String>,
}

/// The path of the stream the plugin asked for last.
static PENDING: Mutex<Option<String>> = Mutex::new(None);

thread_local! {
   static IN_MENU_CLICK: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f`, in which a plugin hears of a click on its entry in a menu. Only
/// then it may ask for a picture.
pub(super) fn during_menu_click(f: impl FnOnce()) {
   struct Leave;
   impl Drop for Leave {
      fn drop(&mut self) {
         IN_MENU_CLICK.set(false);
      }
   }
   let _leave = Leave;
   IN_MENU_CLICK.set(true);
   f();
}

fn preview_path(stream: &Stream) -> Option<String> {
   let Stream {
      user_id,
      channel_id,
      guild_id,
   } = stream;
   let ids = [Some(user_id), Some(channel_id), guild_id.as_ref()];
   if !ids.into_iter().flatten().all(|id| is_valid_snowflake(id)) {
      return None;
   }
   Some(match guild_id {
      Some(guild_id) => format!("/streams/guild:{guild_id}:{channel_id}:{user_id}/preview"),
      None => format!("/streams/call:{channel_id}:{user_id}/preview"),
   })
}

/// Keeps the request when `panel_id` is the one of this module. `None` for any
/// other panel.
pub(super) fn maybe_handle_publish(
   plugin_id: &str,
   panel_id: &str,
   snapshot_json: &str,
) -> Option<Result<(), HostError>> {
   (panel_id == OPEN_PANEL_ID).then(|| {
      if plugin_id != OWNER_PLUGIN_ID
         || !plugin_has_discord_rest_read_grant(plugin_id)
         || !IN_MENU_CLICK.get()
      {
         return Err(HostError::PermissionDenied);
      }
      if snapshot_json.len() > MAX_PAYLOAD_BYTES {
         return Err(HostError::LimitExceeded);
      }
      let path = serde_json::from_str(snapshot_json)
         .ok()
         .as_ref()
         .and_then(preview_path)
         .ok_or(HostError::InvalidArgument)?;
      *PENDING.lock().unwrap_or_else(PoisonError::into_inner) = Some(path);
      Ok(())
   })
}

/// Drops what the plugin asked for and did not get yet.
pub(super) fn revoke_plugin(plugin_id: &str) {
   if plugin_id == OWNER_PLUGIN_ID {
      *PENDING.lock().unwrap_or_else(PoisonError::into_inner) = None;
      crate::actions::drop_plugin_jobs(OWNER_PLUGIN_ID);
   }
}

/// Asks Discord for the picture, outside the `BRIDGE` lock.
pub(super) fn flush_pending() {
   let path = PENDING
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .take();
   if let Some(path) = path {
      crate::actions::with_plugin_scope(OWNER_PLUGIN_ID, || {
         if !crate::actions::rest(Method::Get, &path, None, open_answer) {
            notify("Discord is not ready yet");
         }
      });
   }
}

/// The address of the whole picture. Discord may ask for a smaller one in it.
fn picture_url(body: &[u8]) -> Option<String> {
   #[derive(Deserialize)]
   struct Preview {
      url: String,
   }
   let Preview { url } = serde_json::from_slice(body).ok()?;
   let parsed = parse_safe_url(&url, MAX_URL_BYTES).ok()?;
   if parsed.scheme != "https" || !parsed.host.is_some_and(is_public_hostname) {
      return None;
   }
   Some(
      filter_url_query_params(&url, |key| matches!(key, "width" | "height" | "size"))
         .unwrap_or(url),
   )
}

fn open_answer(answer: Result<RestResponse, RestError>) {
   let url = answer
      .ok()
      .filter(|res| res.status == 200)
      .and_then(|res| picture_url(&res.body));
   if !url.is_some_and(|url| crate::actions::open_url(&url)) {
      notify(NO_PREVIEW);
   }
}

fn notify(text: &str) {
   let _ = crate::actions::toast(text, ToastKind::Error);
}

#[cfg(test)]
mod tests {
   use super::{
      super::registry::publish_discord_rest_read_ids,
      *,
   };
   use crate::{
      actions::tests_store::StoreActionsTestGuard,
      wasm_bridge::{
         flush_deferred_policy_side_effects,
         revoke_plugin_v2_resources,
      },
   };

   const STREAM: &str = r#"{"userId":"110000000000000005","channelId":"130000000000000009","guildId":"120000000000000001"}"#;
   const CALL: &str =
      r#"{"userId":"110000000000000005","channelId":"170000000000000001","guildId":null}"#;

   fn publish(plugin_id: &str, json: &str) -> Result<(), HostError> {
      maybe_handle_publish(plugin_id, OPEN_PANEL_ID, json).expect("its own panel")
   }

   /// What the plugin gets when it asks while it handles a click in a menu.
   fn click(plugin_id: &str, json: &str) -> Result<(), HostError> {
      let mut answer = Ok(());
      during_menu_click(|| answer = publish(plugin_id, json));
      answer
   }

   /// Discord with the plugin on, which may ask it.
   struct Running {
      discord: StoreActionsTestGuard,
      _lock:   std::sync::MutexGuard<'static, ()>,
   }

   impl Running {
      fn new() -> Self {
         let lock = crate::plugins::api::THEME_TEST_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
         let discord = StoreActionsTestGuard::new();
         discord.set_full_addrs();
         discord.enable_rest_intercept();
         discord.set_plugin_active(OWNER_PLUGIN_ID, true);
         publish_discord_rest_read_ids([OWNER_PLUGIN_ID.to_owned()].into());
         Self {
            discord,
            _lock: lock,
         }
      }
   }

   impl Drop for Running {
      fn drop(&mut self) {
         revoke_plugin(OWNER_PLUGIN_ID);
         publish_discord_rest_read_ids([].into());
      }
   }

   #[test]
   fn only_a_click_in_a_menu_of_its_plugin_may_ask() {
      let _running = Running::new();
      assert_eq!(click(OWNER_PLUGIN_ID, STREAM), Ok(()));
      let denied = Err(HostError::PermissionDenied);
      assert_eq!(publish(OWNER_PLUGIN_ID, STREAM), denied, "no click");
      assert_eq!(click("other", STREAM), denied);
      publish_discord_rest_read_ids([].into());
      assert_eq!(click(OWNER_PLUGIN_ID, STREAM), denied, "not in its list");
   }

   #[test]
   fn it_may_ask_only_for_real_ids() {
      let _running = Running::new();
      assert_eq!(maybe_handle_publish(OWNER_PLUGIN_ID, "other", STREAM), None);
      for bad in [
         "{}",
         r#"{"userId":"1/../../users/@me","channelId":"130000000000000009","guildId":null}"#,
         r#"{"userId":"110000000000000005","channelId":"1:2","guildId":null}"#,
      ] {
         assert_eq!(
            click(OWNER_PLUGIN_ID, bad),
            Err(HostError::InvalidArgument),
            "{bad}"
         );
      }
      let long = format!("{{\"userId\":\"{}\"}}", "1".repeat(MAX_PAYLOAD_BYTES));
      assert_eq!(click(OWNER_PLUGIN_ID, &long), Err(HostError::LimitExceeded));
   }

   #[test]
   fn asks_discord_for_the_stream_and_opens_the_whole_picture() {
      let running = Running::new();
      let discord = &running.discord;
      for (json, path) in [
         (
            STREAM,
            "/streams/guild:120000000000000001:130000000000000009:110000000000000005/preview",
         ),
         (
            CALL,
            "/streams/call:170000000000000001:110000000000000005/preview",
         ),
      ] {
         click(OWNER_PLUGIN_ID, json).unwrap();
         // What runs after every click in a plugin.
         flush_deferred_policy_side_effects();
         flush_deferred_policy_side_effects();
         discord.drain();
         let calls = discord.take_rest_calls();
         assert_eq!(calls.len(), 1, "one request for one click");
         assert_eq!(
            (calls[0].method, calls[0].path.as_str()),
            (Method::Get, path)
         );

         discord.take_action_calls();
         let body = br#"{"url":"https://media.discordapp.net/s/a.jpg?ex=1&width=320&height=180"}"#;
         discord.deliver_rest(
            calls[0].slot_id,
            Ok(RestResponse {
               status: 200,
               body:   body.to_vec(),
            }),
         );
         discord.drain();
         assert!(discord.take_action_calls().contains(&(
            "open_url".to_owned(),
            "https://media.discordapp.net/s/a.jpg?ex=1".to_owned()
         )));
      }
   }

   #[test]
   fn switching_it_off_drops_the_request() {
      let running = Running::new();
      let discord = &running.discord;
      let calls = || {
         discord.drain();
         discord.take_rest_calls()
      };
      click(OWNER_PLUGIN_ID, STREAM).unwrap();
      revoke_plugin_v2_resources(OWNER_PLUGIN_ID);
      flush_pending();
      assert!(calls().is_empty());

      // It waits for its turn, or for the answer of Discord.
      click(OWNER_PLUGIN_ID, STREAM).unwrap();
      flush_pending();
      revoke_plugin_v2_resources(OWNER_PLUGIN_ID);
      assert!(calls().is_empty());
      click(OWNER_PLUGIN_ID, STREAM).unwrap();
      flush_pending();
      let asked = calls();
      assert_eq!(asked.len(), 1);
      revoke_plugin_v2_resources(OWNER_PLUGIN_ID);
      discord.take_action_calls();
      discord.deliver_rest(asked[0].slot_id, Err(RestError::Transport));
      discord.drain();
      assert_eq!(discord.take_action_calls(), []);
   }

   #[test]
   fn opens_nothing_but_public_https_links() {
      for bad in [
         r#"{"url":"http://media.discordapp.net/a.jpg"}"#,
         r#"{"url":"https://127.0.0.1/a.jpg"}"#,
         r#"{"url":"file:///etc/passwd"}"#,
         r#"{"url":null}"#,
         "",
      ] {
         assert_eq!(picture_url(bad.as_bytes()), None, "{bad}");
      }
   }
}
