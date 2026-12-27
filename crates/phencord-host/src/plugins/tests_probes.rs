//! Synthetic `PluginSpec` probes for testing `availability` rules over
//! WASM-migrated plugin IDs that are no longer registered in `REGISTRY`.

use super::{
   api::{
      HookCaps,
      PluginSpec,
   },
   registry::{
      FAKENITRO_SPEC,
      find_spec,
   },
};

/// Returns the live registered spec if still in `REGISTRY`, otherwise a static
/// probe carrying the exact pre-cutover `HookCaps` for `id`.
pub(super) fn availability_probe(id: &'static str) -> PluginSpec {
   if let Some(spec) = find_spec(id) {
      return PluginSpec {
         id:               spec.id,
         name:             spec.name,
         description:      spec.description,
         authors:          spec.authors,
         tags:             spec.tags,
         required:         spec.required,
         hidden:           spec.hidden,
         requires_restart: spec.requires_restart,
         default_enabled:  spec.default_enabled,
         dependencies:     spec.dependencies,
         capabilities:     spec.capabilities,
         settings:         spec.settings,
      };
   }
   let capabilities = match id {
      "alwaysExpandRoles" => HookCaps::DYNAMIC_THEME.union(HookCaps::EXPAND_ROLES),
      "anonymiseFileNames" => HookCaps::OUTGOING_MESSAGE,
      "autoDndWhilePlaying.discordDesktop" => {
         HookCaps::PRESENCE
            .union(HookCaps::GATEWAY)
            .union(HookCaps::LOCAL_STORE)
      },
      "betterGifAltText" => HookCaps::INCOMING_MESSAGE,
      "betterGifPicker" => HookCaps::NONE,
      "betterRoleContext" => HookCaps::NONE,
      "betterRoleDot" => HookCaps(HookCaps::UI.0 | HookCaps::DYNAMIC_THEME.0),
      "betterSearch" => HookCaps::UI.union(HookCaps::DYNAMIC_THEME),
      "autoRing" => HookCaps(HookCaps::GATEWAY.0 | HookCaps::NOTIFICATIONS.0),
      "betterSessions" => {
         HookCaps(
            HookCaps::GATEWAY.0
               | HookCaps::DYNAMIC_THEME.0
               | HookCaps::LOCAL_STORE.0
               | HookCaps::NOTIFICATIONS.0,
         )
      },
      "betterSettings" => HookCaps::NONE,
      "characterCounter" => HookCaps::UI,
      "clearURLs" => HookCaps(HookCaps::OUTGOING_MESSAGE.0 | HookCaps::EDIT_MESSAGE.0),
      "clientTheme" => HookCaps::DYNAMIC_THEME,
      "colorSighted" => HookCaps::DYNAMIC_THEME,
      "copyFileContents" => HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::UI.0),
      "customCommands" => {
         HookCaps(
            HookCaps::OUTGOING_MESSAGE.0
               | HookCaps::EDIT_MESSAGE.0
               | HookCaps::DYNAMIC_THEME.0
               | HookCaps::LOCAL_STORE.0,
         )
      },
      "customIdle" => HookCaps::PRESENCE.union(HookCaps::LOCAL_STORE),
      "disableCallIdle" => HookCaps::CALL_IDLE,
      "dontRoundMyTimestamps" => HookCaps::NONE,
      "experiments" => {
         HookCaps::EXPERIMENTS
            .union(HookCaps::DYNAMIC_THEME)
            .union(HookCaps::LOCAL_STORE)
      },
      "fullSearchContext" => HookCaps::DYNAMIC_THEME,
      "gameActivityToggle" => HookCaps::PRESENCE.union(HookCaps::LOCAL_STORE),
      "gifPaste" => HookCaps::PICKER_SEND,
      "hideAttachments" => HookCaps(HookCaps::UI.0 | HookCaps::LOCAL_STORE.0),
      "ircColors" => HookCaps(HookCaps::UI.0 | HookCaps::GATEWAY.0),
      "keepCurrentChannel" => {
         HookCaps(HookCaps::LOCAL_STORE.0 | HookCaps::GATEWAY.0 | HookCaps::UI.0)
      },
      "loadingQuotes" => HookCaps(HookCaps::DYNAMIC_THEME.0 | HookCaps::LOADING_QUOTES.0),
      "memberCount" => HookCaps::GATEWAY.union(HookCaps::DYNAMIC_THEME),
      "messageLatency" => HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0),
      "messageLogger" => HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0),
      "moreQuickReactions" => HookCaps::CLIENT_GATES,
      "musicRichPresence" => {
         HookCaps::RPC_IPC
            .union(HookCaps::PRESENCE)
            .union(HookCaps::LOCAL_STORE)
      },
      "newGuildSettings" => HookCaps(HookCaps::GATEWAY.0 | HookCaps::NOTIFICATIONS.0),
      "noF1" => HookCaps::DYNAMIC_THEME,
      "noMaskedUrlPaste" => HookCaps::CLIENT_GATES,
      "noMosaic" => HookCaps(HookCaps::DYNAMIC_THEME.0 | HookCaps::NO_MOSAIC.0),
      "noReplyMention" => HookCaps(HookCaps::OUTGOING_MESSAGE.0 | HookCaps::INCOMING_MESSAGE.0),
      "noSystemBadge.discordDesktop" => HookCaps::SYSTEM_BADGE,
      "noTypingAnimation" => HookCaps(HookCaps::DYNAMIC_THEME.0 | HookCaps::TYPING_ANIMATION.0),
      "noUnblockToJump" => HookCaps::CLIENT_GATES,
      "notificationVolume" => HookCaps(HookCaps::NOTIFICATIONS.0 | HookCaps::SOUND.0),
      "onePingPerDM" => {
         HookCaps(
            HookCaps::INCOMING_MESSAGE.0
               | HookCaps::NOTIFICATIONS.0
               | HookCaps::SOUND.0
               | HookCaps::GATEWAY.0
               | HookCaps::MESSAGE_ALERT.0,
         )
      },
      "openInApp" => HookCaps::OPEN_URL,
      "pictureInPicture" => HookCaps::NONE,
      "plainFolderIcon" => {
         HookCaps(HookCaps::UI.0 | HookCaps::GATEWAY.0 | HookCaps::DYNAMIC_THEME.0)
      },
      "permissionsViewer" => HookCaps::NONE,
      "readAllNotificationsButton" => HookCaps::NONE,
      "quickMention" => HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::UI.0),
      "relationshipNotifier" => {
         HookCaps(HookCaps::LOCAL_STORE.0 | HookCaps::NOTIFICATIONS.0 | HookCaps::GATEWAY.0)
      },
      "replaceGoogleSearch" => HookCaps::OPEN_URL,
      "secretRingTone" => HookCaps(HookCaps::NOTIFICATIONS.0 | HookCaps::SOUND.0),
      "sendTimestamps" => {
         HookCaps(
            HookCaps::OUTGOING_MESSAGE.0 | HookCaps::EDIT_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0,
         )
      },
      "serverInfo" => HookCaps::GATEWAY.union(HookCaps::DYNAMIC_THEME),
      "showAllMessageButtons" => HookCaps::CLIENT_GATES,
      "silentTyping" => HookCaps::DYNAMIC_THEME.union(HookCaps::TYPING),
      "spotifyControls" => HookCaps::NONE,
      "stickerPaste" => HookCaps(HookCaps::PICKER_SEND.0 | HookCaps::OUTGOING_MESSAGE.0),
      "streamClips" => HookCaps::NONE,
      "streamerModeOnStream" => {
         HookCaps(HookCaps::GATEWAY.0 | HookCaps::NOTIFICATIONS.0 | HookCaps::STREAMER_MODE.0)
      },
      "superReactionTweaks" => HookCaps::CLIENT_GATES,
      "textReplace" => HookCaps(HookCaps::OUTGOING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0),
      "typingIndicator" => {
         HookCaps(HookCaps::UI.0 | HookCaps::DYNAMIC_THEME.0 | HookCaps::GATEWAY.0)
      },
      "typingTweaks" => HookCaps(HookCaps::UI.0 | HookCaps::GATEWAY.0 | HookCaps::DYNAMIC_THEME.0),
      "unindent" => HookCaps(HookCaps::OUTGOING_MESSAGE.0 | HookCaps::EDIT_MESSAGE.0),
      "unsuppressEmbeds" => {
         HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::GATEWAY.0 | HookCaps::UI.0)
      },
      "vcDoubleClick" => HookCaps::VOICE_JOIN,
      "vcNarrator" => HookCaps(HookCaps::NOTIFICATIONS.0 | HookCaps::GATEWAY.0),
      "viewRaw" => {
         HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::UI.0 | HookCaps::DYNAMIC_THEME.0)
      },
      "volumeBooster" => HookCaps(HookCaps::DYNAMIC_THEME.0 | HookCaps::VOICE_VOLUME.0),
      "whoReacted" => HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::GATEWAY.0 | HookCaps::UI.0),
      other => panic!("missing availability probe for plugin id '{other}'"),
   };
   PluginSpec {
      id,
      name: id,
      description: id,
      authors: &[],
      tags: &[],
      required: false,
      hidden: false,
      requires_restart: false,
      default_enabled: false,
      dependencies: &[],
      capabilities,
      settings: &[],
   }
}

#[allow(dead_code)]
pub(super) fn fakenitro_probe() -> &'static PluginSpec {
   &FAKENITRO_SPEC
}
