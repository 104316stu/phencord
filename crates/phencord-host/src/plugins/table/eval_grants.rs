//! UI-tap fallback rules and generic WASM v2 grant checks used by
//! `plugins::table::eval`.

#![forbid(unsafe_code)]

use phencord_sdk::types_v2::GrantV2;

use super::{
   catalog::BuiltInPlugin,
   eval::{
      actions_supported,
      push_unique,
   },
};
use crate::plugins::availability::{
   ScanAvailability,
   TargetOs,
   TargetPlatform,
};

/// Evaluates UI-tap, graceful-degradation, and pass-through WASM plugin rules.
/// Returns `true` when this plugin's v2 grants were handled explicitly so
/// `eval_generic_v2_grants` does not double-reject optional grants.
pub(super) fn eval_ui_and_fallback_rules(
   plugin: &BuiltInPlugin,
   platform: TargetPlatform,
   scan: &ScanAvailability,
   missing: &mut Vec<String>,
   notes: &mut Vec<String>,
) -> bool {
   let act_ok = actions_supported(platform);
   let clipboard_ok = platform.has_desktop_os_hooks() || (act_ok && scan.actions_view_raw);
   let menus_ok = act_ok && scan.menus_pipeline1;
   let rest_ok = act_ok && scan.actions_rest;
   let store_ok = act_ok && scan.actions_store;
   let open_url_ok = platform.has_desktop_os_hooks()
      && (platform.os != TargetOs::Windows || scan.shell_execute_slots);

   match plugin.id.as_str() {
      "channelListCollapse" => {
         if !scan.ui_tap_div {
            push_unique(missing, "the UI layout tap hook");
         }
         if !scan.ui_tap_display {
            push_unique(missing, "the element display style offset");
         }
         if !platform.has_desktop_os_hooks() {
            push_unique(missing, "an OS keyboard hook");
         }
         true
      },
      "vencordToolbox" => {
         if !platform.has_desktop_os_hooks() {
            push_unique(missing, "desktop clipboard and toast support");
         }
         if !scan.ui_tap_div || !scan.ui_tap_listeners {
            push_unique(missing, "the UI layout and listener hooks");
         }
         true
      },
      "hideAttachments" | "noPendingCount" => {
         if !scan.ui_tap_div {
            push_unique(missing, "the UI layout tap hook");
         }
         if !scan.ui_tap_display {
            push_unique(missing, "the element display style offset");
         }
         true
      },
      "plainFolderIcon" => {
         if !scan.ui_tap_div {
            push_unique(missing, "the UI layout tap hook");
         }
         if !scan.ui_tap_icons {
            push_unique(missing, "the GPUI icon builder hooks");
         }
         true
      },
      "ircColors" => {
         if !scan.ui_tap_div {
            push_unique(missing, "the UI layout tap hook");
         }
         if !scan.ui_tap_text {
            push_unique(missing, "the UI text model hook");
         }
         if missing.is_empty() && !scan.gateway_dispatch {
            push_unique(
               notes,
               "The Gateway dispatch hook was not found, so DM-only color filtering is unavailable.",
            );
         }
         true
      },
      "betterRoleDot" => {
         if !scan.ui_tap_div {
            push_unique(missing, "the UI layout tap hook");
         }
         if !scan.ui_tap_text {
            push_unique(missing, "the UI text model hook");
         }
         if !scan.ui_tap_listeners {
            push_unique(missing, "the UI element listener hooks");
         }
         if missing.is_empty() && !clipboard_ok {
            push_unique(
               notes,
               "Clipboard copy is unavailable here, so clicking a role dot does not copy its color.",
            );
         }
         true
      },
      "imageLink" => {
         if !scan.outgoing_message && !scan.edit_message && !scan.incoming_message {
            push_unique(missing, "the message hooks");
         } else if !scan.incoming_message {
            push_unique(
               notes,
               "The incoming message hook was not found, so only outgoing and edited image links are kept visible.",
            );
         }
         true
      },
      "musicRichPresence" => {
         if !scan.gateway_dispatch {
            push_unique(
               notes,
               "The Gateway dispatch hook was not found, so other running activities cannot be detected.",
            );
         }
         true
      },
      "betterGifAltText" => {
         if !scan.ui_tap_text {
            push_unique(
               notes,
               "The UI text model hook was not found, so GIFs from links keep the generic label.",
            );
         }
         true
      },
      "dearrow" => {
         if !scan.ui_tap_div || !scan.ui_tap_text {
            push_unique(
               notes,
               "UI tap hooks were not found, so the restore-title button is unavailable.",
            );
         }
         true
      },
      "directFileDownload.desktop" => {
         let url_path = open_url_ok && scan.incoming_message;
         if !url_path && !menus_ok {
            if !open_url_ok {
               push_unique(missing, "an OS external URL hook");
            }
            if !scan.incoming_message {
               push_unique(missing, "the incoming message hook");
            }
            if !menus_ok {
               push_unique(missing, "the Discord context-menu Pipeline 1 hooks");
            }
         } else if !menus_ok {
            push_unique(
               notes,
               "Context-menu and toast hooks are unavailable here; downloads run only via attachment links.",
            );
         } else if !url_path {
            push_unique(
               notes,
               "External URL or incoming message hooks are unavailable here; downloads run only via the context menu.",
            );
         }
         true
      },
      "petpet" => {
         if !store_ok {
            push_unique(
               notes,
               "Discord store and toast hooks are unavailable here; saved GIFs show no toast.",
            );
         }
         true
      },
      "messageLinkEmbeds" => {
         if !scan.ui_tap_div || !store_ok || !rest_ok {
            push_unique(
               notes,
               "Discord UI tap, store, or REST hooks are unavailable, so only messages seen since startup can be embedded.",
            );
         }
         true
      },
      "noBlockedMessages" => {
         if !scan.ui_tap_div || !scan.rest_intercept {
            push_unique(
               notes,
               "UI tap or REST intercept hooks were not found, so blocked rows cannot be removed cleanly.",
            );
         }
         true
      },
      "validReply" => {
         if !scan.ui_tap_div || !rest_ok {
            push_unique(
               notes,
               "UI tap or REST hooks were not found, so only messages seen since startup can fill replies.",
            );
         }
         true
      },
      "noReplyMention" => {
         if !scan.ui_tap_div || !scan.ui_tap_text {
            push_unique(
               notes,
               "UI tap hooks were not found, so the @ OFF toggle above the message box is unavailable.",
            );
         }
         true
      },
      "gameActivityToggle" => {
         if !scan.ui_tap_div {
            push_unique(
               notes,
               "The UI layout tap hook was not found, so the button beside the microphone is unavailable (settings switches still work).",
            );
         }
         true
      },
      "fakeProfileThemes" => {
         if !clipboard_ok {
            push_unique(missing, "clipboard write support");
         } else if !scan.rest_intercept || !scan.ui_tap_div {
            push_unique(
               notes,
               "REST intercept or UI tap hooks were not found; only /fakeprofiletheme clipboard encoding works.",
            );
         }
         true
      },
      "editUsers" => {
         if !scan.ui_tap_div {
            push_unique(missing, "the UI layout tap hook");
         }
         if !scan.ui_tap_text {
            push_unique(missing, "the UI text model hook");
         }
         if missing.is_empty() && (!menus_ok || !scan.gateway_dispatch) {
            push_unique(
               notes,
               "Context-menu or Gateway hooks are unavailable here; edit users via /edituser.",
            );
         }
         true
      },
      "decor" | "reviewDB" => {
         if !scan.ui_tap_div {
            push_unique(missing, "the UI layout tap hook");
         } else if !scan.gateway_dispatch || !open_url_ok || !store_ok {
            push_unique(
               notes,
               "Gateway, store, or external URL hooks are unavailable here; only passive profile display works.",
            );
         }
         true
      },
      "showConnections" => {
         if !scan.rest_intercept {
            push_unique(missing, "the REST intercept hooks");
         }
         if !scan.ui_tap_div {
            push_unique(missing, "the UI layout tap hook");
         }
         if missing.is_empty() && (!rest_ok || !open_url_ok || !clipboard_ok) {
            push_unique(
               notes,
               "External URL, clipboard, or REST action hooks are unavailable here; connection icons are display-only.",
            );
         }
         true
      },
      "usrbg" => {
         if !scan.rest_intercept {
            push_unique(missing, "the REST intercept hooks");
         }
         if !scan.ui_tap_div {
            push_unique(missing, "the UI layout tap hook");
         }
         true
      },
      "permissionsViewer" => {
         if !menus_ok {
            push_unique(missing, "the Discord context-menu Pipeline 1 hooks");
         }
         if !store_ok {
            push_unique(missing, "the Discord store action hooks");
         }
         true
      },
      "spotifyShareCommands" => true,
      "callTimer" => {
         if !platform.has_desktop_os_hooks() {
            push_unique(missing, "an OS notification toast backend");
         }
         true
      },
      "viewRaw" => {
         if !scan.ui_tap_div {
            if menus_ok {
               push_unique(
                  notes,
                  "The UI layout tap hook was not found, so View Raw is only in the context menus.",
               );
            } else {
               push_unique(missing, "the UI layout tap hook");
               push_unique(missing, "the Discord context-menu Pipeline 1 hooks");
            }
         }
         true
      },
      "readAllNotificationsButton" => {
         if !scan.ui_tap_div {
            push_unique(missing, "the UI layout tap hook");
         }
         if !store_ok {
            push_unique(missing, "the Discord store action hooks");
         }
         true
      },
      // What else these need is in `availability::plugin_rules`.
      "silentMessageToggle"
      | "unsuppressEmbeds"
      | "whoReacted"
      | "copyFileContents"
      | "quickMention"
      | "characterCounter"
      | "keepCurrentChannel" => {
         if !scan.ui_tap_div {
            push_unique(missing, "the UI layout tap hook");
         }
         true
      },
      // Rules already handled cleanly in `availability::rules` + `menus` +
      // `plugin_rules` (avoid double-rejecting optional grants in
      // `eval_generic_v2_grants`).
      "betterSearch" | "serverInfo" | "betterRoleContext" | "fullSearchContext"
      | "betterSettings" | "newGuildSettings" | "betterSessions" | "gifPaste" | "stickerPaste"
      | "anonymiseFileNames" | "customIdle" => true,
      _ => false,
   }
}

pub(super) fn eval_generic_v2_grants(
   plugin: &BuiltInPlugin,
   platform: TargetPlatform,
   scan: &ScanAvailability,
   missing: &mut Vec<String>,
) {
   let act_ok = actions_supported(platform);
   for &grant in &plugin.needs_v2 {
      match grant {
         GrantV2::UiTapLayout if !scan.ui_tap_div => {
            push_unique(missing, "the UI layout tap hook");
         },
         GrantV2::UiTapText if !scan.ui_tap_text => {
            push_unique(missing, "the UI text model hook");
         },
         GrantV2::UiTapMouse if !scan.ui_tap_listeners => {
            push_unique(missing, "the UI element listener hooks");
         },
         GrantV2::ContextMenus => {
            if !act_ok {
               push_unique(missing, "Discord context-menu layout");
            } else if !scan.menus_pipeline1 {
               push_unique(missing, "the Discord context-menu Pipeline 1 hooks");
            }
         },
         GrantV2::ComposerRead => {
            if !act_ok {
               push_unique(missing, "Discord actions layout");
            } else if !scan.actions_composer_text {
               push_unique(missing, "the Discord composer text action hooks");
            }
         },
         // `quickMention` writes with `composer_mention`, that is in its rule.
         GrantV2::ComposerWrite if plugin.id != "quickMention" => {
            if !act_ok {
               push_unique(missing, "Discord actions layout");
            } else if !scan.actions_composer_insert {
               push_unique(missing, "the Discord composer insert action hooks");
            }
         },
         GrantV2::DiscordRestRead | GrantV2::DiscordRestWrite | GrantV2::MessageActions => {
            if !act_ok {
               push_unique(missing, "Discord actions layout");
            } else if !scan.actions_rest {
               push_unique(missing, "the Discord REST action hooks");
            }
         },
         GrantV2::DiscordRestIntercept if !scan.rest_intercept => {
            push_unique(missing, "the REST intercept hooks");
         },
         GrantV2::DiscordStoreRead => {
            if !act_ok {
               push_unique(missing, "Discord actions layout");
            } else if !scan.actions_store {
               push_unique(missing, "the Discord store action hooks");
            }
         },
         GrantV2::Navigation => {
            if !act_ok {
               push_unique(missing, "Discord actions layout");
            } else if !scan.actions_keep_current_channel {
               push_unique(missing, "the Discord navigation action hooks");
            }
         },
         GrantV2::ClipboardWrite
            if !platform.has_desktop_os_hooks() && !(act_ok && scan.actions_view_raw) =>
         {
            push_unique(missing, "clipboard write support");
         },
         GrantV2::Keybind | GrantV2::InputPolicy if !platform.has_desktop_os_hooks() => {
            push_unique(missing, "an OS keyboard hook");
         },
         GrantV2::ReadStateActions => {
            if !act_ok {
               push_unique(missing, "Discord actions layout");
            } else if !scan.actions_mark_guilds {
               push_unique(missing, "the Discord mark-guilds-read action hooks");
            }
         },
         // `spotifyShareCommands` takes what is typed and reads no song.
         GrantV2::MediaControl
            if !platform.has_desktop_os_hooks() && plugin.id != "spotifyShareCommands" =>
         {
            push_unique(missing, "an OS Spotify media bridge");
         },
         GrantV2::LocalNotifier if platform.os != TargetOs::Windows => {
            push_unique(missing, "XSOverlay (Windows only)");
         },
         _ => {},
      }
   }
}
