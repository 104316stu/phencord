//! Per-plugin WASM v2 and Wave 3/4 policy availability rules used by
//! `plugins::table::eval`.

#![forbid(unsafe_code)]

use super::{
   catalog::BuiltInPlugin,
   eval::{
      ExtraScan,
      actions_supported,
      push_unique,
      wave3_verified_arch,
   },
};
use crate::plugins::availability::{
   ScanAvailability,
   TargetArch,
   TargetOs,
   TargetPlatform,
};

/// Evaluates Wave 3/4 and dedicated-hook WASM plugin availability rules.
/// Returns `true` when this plugin's v2 grants were handled explicitly.
pub(super) fn eval_wave_and_hook_rules(
   plugin: &BuiltInPlugin,
   platform: TargetPlatform,
   scan: &ScanAvailability,
   extra: &ExtraScan,
   missing: &mut Vec<String>,
   notes: &mut Vec<String>,
) -> bool {
   let act_ok = actions_supported(platform);
   let w3_arch = wave3_verified_arch(platform);
   let menus_ok = act_ok && scan.menus_pipeline1;
   let rest_ok = act_ok && scan.actions_rest;

   match plugin.id.as_str() {
      "alwaysAnimate" => {
         if !extra.always_animate {
            push_unique(missing, "the animation setting hooks");
         }
         true
      },
      "alwaysTrust" => {
         if !w3_arch {
            push_unique(missing, "suspicious download ABI layout");
         } else if !extra.suspicious_download {
            push_unique(missing, "the suspicious download hook");
         }
         true
      },
      "betterFolders" => {
         if !extra.better_folders {
            push_unique(missing, "the folder toggle hooks");
         }
         true
      },
      "favEmojiFirst" => {
         if !extra.emoji_frecency {
            push_unique(missing, "the emoji frecency hooks");
         }
         true
      },
      "noServerEmojis" => {
         if !extra.emoji_sort {
            push_unique(missing, "the emoji sort hooks");
         }
         true
      },
      "imageZoom" => {
         if !extra.image_zoom {
            push_unique(missing, "the image zoom hooks");
         }
         true
      },
      "mutedServersActivityBadge" => {
         if !extra.muted_servers_badge {
            push_unique(missing, "the muted server activity badge hooks");
         }
         true
      },
      "noProfileThemes" => {
         if !w3_arch {
            push_unique(missing, "profile theme render ABI layout");
         } else if !extra.profile_theme {
            push_unique(missing, "the profile theme render hook");
         }
         true
      },
      "overrideForumDefaults" => {
         if !extra.forum_defaults {
            push_unique(missing, "the forum default hooks");
         }
         true
      },
      "revealAllSpoilers" => {
         if !platform.has_desktop_os_hooks() {
            push_unique(missing, "an OS keyboard modifier hook");
         }
         if !extra.spoiler_reveal {
            push_unique(missing, "the spoiler reveal hooks");
         }
         if !scan.ui_tap_div {
            push_unique(missing, "the UI layout tap hook");
         }
         if !scan.ui_tap_listeners {
            push_unique(missing, "the UI element listener hooks");
         }
         true
      },
      "shikiCodeblocks.desktop" => {
         if !extra.syntax_highlight {
            push_unique(missing, "the syntax highlight hook");
         }
         if !extra.ui_tap_alloc {
            push_unique(missing, "the Discord allocator hooks");
         }
         true
      },
      "showHiddenThings" => {
         if !extra.mod_view_perm {
            push_unique(missing, "the Mod View permission gate hook");
         } else {
            if !scan.ui_tap_div || !scan.ui_tap_text {
               push_unique(
                  notes,
                  "UI tap hooks are missing, so only the Mod View menu item is added.",
               );
            }
            if !scan.gateway_dispatch || !scan.incoming_message {
               push_unique(
                  notes,
                  "Gateway or incoming message hooks are missing, so only the Mod View menu item is added.",
               );
            }
         }
         true
      },
      "sortFriendRequests" => {
         if !w3_arch {
            push_unique(missing, "friend request sort ABI layout");
         } else {
            if !extra.sort_friend_reqs {
               push_unique(missing, "the friend request sort hook");
            }
            if !scan.ui_tap_div {
               push_unique(missing, "the UI layout tap hook");
            }
         }
         true
      },
      "unlockedAvatarZoom" => {
         if !w3_arch {
            push_unique(missing, "avatar zoom ABI layout");
         } else if !extra.avatar_zoom {
            push_unique(missing, "the avatar zoom hooks");
         }
         true
      },
      "voiceMessages" => {
         if !extra.voice_messages {
            push_unique(missing, "the voice message recording hooks");
         }
         true
      },
      "oneko" => {
         if !platform.has_desktop_os_hooks() {
            push_unique(missing, "native backdrop overlay support");
         }
         true
      },
      "xsOverlay" => {
         if platform.os != TargetOs::Windows {
            push_unique(missing, "XSOverlay (Windows only)");
         }
         true
      },
      "noTrack" => {
         if !extra.telemetry_any && !scan.outgoing_message {
            push_unique(missing, "the telemetry and outgoing message hooks");
         } else if !extra.telemetry_any {
            push_unique(
               notes,
               "Telemetry upload hooks were not found; only outgoing link stripping works.",
            );
         } else if !scan.outgoing_message {
            push_unique(
               notes,
               "The outgoing message hook was not found; only telemetry upload blocking works.",
            );
         }
         true
      },
      "accountPanelServerProfile" => {
         if !act_ok {
            push_unique(missing, "Discord actions layout");
         } else {
            if !extra.open_user_profile {
               push_unique(missing, "the open user profile hooks");
            }
            if !scan.ui_tap_div || !scan.ui_tap_listeners {
               push_unique(missing, "the UI layout and listener hooks");
            }
            if !menus_ok {
               push_unique(missing, "the Discord context-menu Pipeline 1 hooks");
            }
         }
         true
      },
      "betterUploadButton" => {
         let trigger_ok = match platform.os {
            TargetOs::Windows => true,
            TargetOs::MacOs if platform.arch == TargetArch::Arm64 => extra.upload_file_nav,
            _ => false,
         };
         if !trigger_ok {
            push_unique(missing, "the file upload trigger hook");
         }
         if !scan.ui_tap_div || !scan.ui_tap_listeners {
            push_unique(missing, "the UI layout and listener hooks");
         }
         true
      },
      "messageClickActions" => {
         if !platform.has_desktop_os_hooks() {
            push_unique(missing, "an OS keyboard hook");
         }
         if !rest_ok {
            push_unique(missing, "the Discord REST action hooks");
         }
         if !scan.ui_tap_div || !scan.ui_tap_listeners {
            push_unique(missing, "the UI layout and listener hooks");
         }
         if missing.is_empty()
            && !(platform.os == TargetOs::MacOs
               && platform.arch == TargetArch::Arm64
               && extra.chat_pane_edit_ops)
         {
            push_unique(
               notes,
               "Direct chat-pane edit/reply hooks are only on Apple Silicon; editing is unavailable and replies use a fallback notice.",
            );
         }
         true
      },
      _ => false,
   }
}
