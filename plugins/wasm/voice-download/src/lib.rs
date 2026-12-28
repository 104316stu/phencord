//! `VoiceDownload` (port of the Vencord plugin): a download button on voice
//! messages. Discord hands every message it reads to this plugin, which keeps
//! where the recordings are and puts the button at the end of the player.
#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]

mod messages;
#[cfg(test)] mod tests;

use messages::{
   Recording,
   Recordings,
   is_expired,
   message_of,
   recording,
};
use phencord_sdk::*;

/// The player's own row: play, waveform, time, speed and volume.
const PLAYER: &str = "voice-message";
const ACTION: &str = "voiceDownload.save";
const MENU: &str = "voiceDownload.menu";

#[phencord_sdk::plugin_v2(
    id = "voiceDownload",
    name = "VoiceDownload",
    description = "Adds a download to voice messages.",
    authors = ["puv"],
    tags = ["Voice", "Media"],
    default_enabled = false,
    requires_restart = false,
    needs = [IncomingMessage, Notifications, UiSurface, Time],
    needs_v2 = [UiTapLayout, DownloadsWrite, ContextMenus],
    hooks = [IncomingMessage, UiLayout, UiAction, MenuContributor, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct VoiceDownload {
   enabled:    bool,
   recordings: Recordings,
   /// The button was drawn at least once, so the menu entry is not needed.
   placed:     bool,
   /// A player without a known message was reported once.
   reported:   bool,
   /// Requests that run, with the message they are for.
   saving:     Vec<(u64, u64)>,
}

type Ctx<'a> = CxV2<'a, NoSettings>;

impl VoiceDownload {
   fn save(&mut self, cx: &mut Ctx<'_>, message: u64) {
      if self.saving.iter().any(|&(_, m)| m == message) {
         return;
      }
      let Some(Recording { url, file }) = self.recordings.get(message) else {
         return;
      };
      let now = cx.time().unix_ms().unwrap_or(0) / 1000;
      if is_expired(url, now) {
         toast(
            cx,
            "This voice message was loaded too long ago. Open the channel again.",
            ToastKind::Warning,
         );
         return;
      }
      match cx.actions().save_attachment_to_downloads(url, Some(file)) {
         Ok(request) => self.saving.push((request, message)),
         Err(_) => {
            toast(
               cx,
               "Failed to download the voice message",
               ToastKind::Failure,
            )
         },
      }
   }
}

fn toast(cx: &mut Ctx<'_>, text: &str, kind: ToastKind) {
   let _ = cx.system().show_typed_toast(text, kind);
}

/// Ids around a player, without any number, for the log.
fn masked(node: &UiNodeSnapshot) -> String {
   let names: Vec<String> = node
      .ancestors
      .iter()
      .map(|a| {
         a.automation_id
            .as_deref()
            .or(a.id_name.as_deref())
            .unwrap_or("-")
      })
      .map(|name| {
         name
            .chars()
            .map(|c| if c.is_ascii_digit() { '#' } else { c })
            .collect()
      })
      .collect();
   names.join(" < ")
}

impl Plugin for VoiceDownload {
   type Settings = NoSettings;
   fn manifest() -> PluginManifest {
      VoiceDownload::manifest()
   }
   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for VoiceDownload {
   fn manifest_v2() -> PluginManifestV2 {
      VoiceDownload::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      cx.ui_tap()
         .set_ui_targets(&[UiTarget::Leaf(UiLeafTarget::Id(PLAYER.to_owned()))])?;
      cx.ui_tap()
         .register_menu_contributor(&[MenuKind::Message])?;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      for (request, _) in std::mem::take(self).saving {
         let _ = cx.rest().cancel_request(request);
      }
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui_tap().unregister_menu_contributors();
      let _ = cx.ui().request_refresh();
   }

   fn on_incoming_message_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if self.enabled {
         if let Some((message, found)) = recording(payload_json) {
            if cx.rest().is_valid_attachment_url(&found.url) {
               self.recordings.add(message, found);
            }
         }
      }
      Verdict::Pass
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      // The recorder in the message box uses the same player.
      let message = message_of(node).filter(|&m| self.recordings.get(m).is_some());
      let Some(message) = message else {
         if !self.reported {
            self.reported = true;
            cx.log().info(&format!(
               "voiceDownload: a player without a known message, in {}",
               masked(node)
            ));
         }
         return Vec::new();
      };
      if !self.placed {
         self.placed = true;
         cx.log()
            .info("voiceDownload: drew the first download button");
      }
      vec![UiOp::PushElement(UiElement::Leaf(
         UiLeafElement::IconButton(UiIconButtonSpec {
            action_id:    ACTION.to_owned(),
            icon_name:    "Download".to_owned(),
            tooltip:      Some("Download voice message".to_owned()),
            target_id:    Some(message.to_string()),
            payload_json: None,
            color:        Some(UiColor::SemanticToken("icon-default".to_owned())),
            active:       false,
         }),
      ))]
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      if self.enabled && action.action_id == ACTION {
         if let Some(message) = action.target_id.as_deref().and_then(|m| m.parse().ok()) {
            self.save(cx, message);
         }
      }
   }

   fn build_menu_items(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      target: &MenuTarget,
   ) -> Vec<DynamicMenuItem> {
      let known = target
         .message_id
         .as_deref()
         .and_then(|m| m.parse().ok())
         .is_some_and(|m| self.recordings.get(m).is_some());
      if !self.enabled || self.placed || !known {
         return Vec::new();
      }
      vec![DynamicMenuItem {
         item_id:  MENU.to_owned(),
         label:    "Download Voice Message".to_owned(),
         sublabel: None,
         danger:   false,
         disabled: false,
      }]
   }

   fn on_menu_click(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      item_id: &str,
      target: &MenuTarget,
   ) {
      if self.enabled && item_id == MENU {
         if let Some(message) = target.message_id.as_deref().and_then(|m| m.parse().ok()) {
            self.save(cx, message);
         }
      }
   }

   fn on_rest_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) {
      let Some(at) = self
         .saving
         .iter()
         .position(|&(request, _)| request == req_id)
      else {
         return;
      };
      self.saving.swap_remove(at);
      if res.is_ok_and(|r| (200..300).contains(&r.status_code)) {
         toast(
            cx,
            "Saved the voice message to Downloads",
            ToastKind::Success,
         );
      } else {
         toast(
            cx,
            "Failed to download the voice message",
            ToastKind::Failure,
         );
      }
   }
}
