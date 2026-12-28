//! Per-plugin availability rules and Discord actions platform gating helpers.

#![forbid(unsafe_code)]

use super::{
   ScanAvailability,
   TargetOs,
   TargetPlatform,
   rules::push_unique,
};

pub(super) fn uses_discord_actions(id: &str) -> bool {
   matches!(
      id,
      "viewRaw"
         | "keepCurrentChannel"
         | "newGuildSettings"
         | "betterSessions"
         | "autoRing"
         | "characterCounter"
         | "gifPaste"
         | "quickMention"
         | "unsuppressEmbeds"
         | "whoReacted"
         | "copyFileContents"
         | "readAllNotificationsButton"
   )
}

pub(super) fn actions_platform_supported(platform: TargetPlatform) -> bool {
   platform.has_desktop_os_hooks()
      && platform.has_actions_layout()
      && (platform.os != TargetOs::MacOs || crate::actions::ACTIONS_ENABLED_ON_MACOS)
}

pub(super) fn actions_platform_unavailable_label(platform: TargetPlatform) -> &'static str {
   if !platform.has_desktop_os_hooks()
      || (platform.os == TargetOs::MacOs && !crate::actions::ACTIONS_ENABLED_ON_MACOS)
   {
      platform.os.label()
   } else {
      platform.arch_label()
   }
}

/// Evaluates dedicated per-plugin scan availability rules and
/// partial-availability notes.
pub(super) fn apply_plugin_scan_rules(
   id: &str,
   platform: TargetPlatform,
   s: &ScanAvailability,
   scan_missing: &mut Vec<&'static str>,
   partial_notes: &mut Vec<String>,
) {
   match id {
        "clientTheme" if !s.mana_theme => push_unique(scan_missing, "the ManaTheme hook"),
        "customIdle" if !s.idle_task_poll => push_unique(scan_missing, "the idle timer hook"),
        "messageLogger" | "messageLatency" if !s.gateway_dispatch => {
            push_unique(scan_missing, "the Gateway dispatch hook");
        }
        "noUnblockToJump" if !s.jump_gate => {
            push_unique(scan_missing, "the blocked-message jump gate hook");
        }
        "viewRaw" if !s.actions_view_raw => {
            push_unique(scan_missing, "the Discord clipboard and toast action hooks");
        }
        "keepCurrentChannel" if !s.actions_keep_current_channel => {
            push_unique(
                scan_missing,
                "the Discord navigation and visible-channel action hooks",
            );
        }
        "newGuildSettings" | "autoRing" if !s.actions_rest => {
            push_unique(scan_missing, "the Discord REST action hooks");
        }
        "betterSessions" => {
            if !s.actions_rest {
                push_unique(scan_missing, "the Discord REST action hooks");
            }
            if !s.actions_toast {
                push_unique(scan_missing, "the Discord toast action hooks");
            }
        }
        "unsuppressEmbeds" => {
            if !s.actions_rest {
                push_unique(scan_missing, "the Discord REST action hooks");
            }
            if !s.actions_toast {
                push_unique(scan_missing, "the Discord toast action hooks");
            }
            if !s.gateway_dispatch {
                partial_notes.push(
                    "The Gateway dispatch hook was not found, so live embed flag updates from other devices require a refresh."
                        .to_owned(),
                );
            }
        }
        "whoReacted" => {
            if !s.actions_rest {
                push_unique(scan_missing, "the Discord REST action hooks");
            }
            if !s.gateway_dispatch {
                partial_notes.push(
                    "The Gateway dispatch hook was not found, so live reaction updates may wait until cache expiry."
                        .to_owned(),
                );
            }
        }
        "copyFileContents" => {
            if !s.actions_fetch_attachment {
                push_unique(scan_missing, "the Discord attachment fetch action hooks");
            }
            if !s.actions_view_raw {
                push_unique(scan_missing, "the Discord clipboard and toast action hooks");
            }
        }
        "anonymiseFileNames" => match (s.outgoing_message, s.upload_slot_rename) {
            (false, false) => {
                push_unique(scan_missing, "the outgoing message and upload-slot hooks");
            }
            (true, false) => {
                partial_notes.push(
                    "The upload-slot rename hook was not found, so filenames are anonymized only on message send."
                        .to_owned(),
                );
                if !s.forum_post_to_value {
                    partial_notes.push(
                        "The forum post serializer hook was not found, so new forum post attachments are not anonymized on send."
                            .to_owned(),
                    );
                }
            }
            (false, true) => {
                partial_notes.push(
                    "The outgoing message hook was not found, so filenames are anonymized only at upload-slot creation."
                        .to_owned(),
                );
            }
            (true, true) => {
                if !s.forum_post_to_value {
                    partial_notes.push(
                        "The forum post serializer hook was not found, so new forum post attachments are not anonymized on send."
                            .to_owned(),
                    );
                }
            }
        },
        "autoDndWhilePlaying.discordDesktop"
            if !actions_platform_supported(platform) || !s.actions_set_status =>
        {
            partial_notes.push(
                "The Discord status action hooks are missing here, so others see the new status, but this Discord keeps showing the old one."
                    .to_owned(),
            );
        }
        "serverInfo" => {
            let store_plat_ok = actions_platform_supported(platform);
            let store_ready = store_plat_ok && s.actions_store;
            match (store_ready, s.gateway_dispatch) {
                (false, false) => {
                    push_unique(scan_missing, "the Gateway dispatch hook");
                    if store_plat_ok {
                        push_unique(scan_missing, "the Discord store action hooks");
                    }
                }
                (false, true) if store_plat_ok => {
                    partial_notes.push(
                        "The Discord store action hooks were not found on this Discord build, so ServerInfo uses Gateway events only."
                            .to_owned(),
                    );
                }
                (true, false) => {
                    partial_notes.push(
                        "The Gateway dispatch hook was not found, so ServerInfo reads Discord's live store only (guild features require Gateway events)."
                            .to_owned(),
                    );
                }
                _ => {}
            }
        }
        "characterCounter" if !s.actions_composer_text => {
            push_unique(scan_missing, "the Discord composer text action hooks");
        }
        "dontRoundMyTimestamps" if !s.relative_time => {
            push_unique(scan_missing, "the relative time hooks");
        }
        "noMosaic" if !s.mosaic_layout => {
            push_unique(scan_missing, "the mosaic layout hooks");
        }
        "noMosaic" if !s.mosaic_targets => partial_notes.push(
            "Pictures of one message are shown one below the other, but may still be cropped at the edges."
                .to_owned(),
        ),
        "fixImagesQuality" => match (s.incoming_message, s.lossy_preview) {
            (true, true) => {}
            (true, false) => partial_notes.push(
                "Pictures over 2000 x 1200 pixels still load compressed.".to_owned(),
            ),
            (false, true) => partial_notes.push(
                "Original files are not loaded here, only previews without compression.".to_owned(),
            ),
            (false, false) => {
                push_unique(scan_missing, "the incoming message and picture preview hooks");
            }
        },
        "pictureInPicture" if !s.media_pip => {
            push_unique(scan_missing, "the floating media player hooks");
        }
        "streamClips" if !s.stream_clips => {
            push_unique(scan_missing, "the hooks for the pictures of streams");
        }
        "colorSighted" if !s.avatar_dot => {
            push_unique(scan_missing, "the avatar status dot hook");
        }
        "betterGifPicker" if !s.gif_picker_new => {
            push_unique(scan_missing, "the GIF picker hook");
        }
        "gifPaste" => {
            if !s.gif_picker_send {
                push_unique(scan_missing, "the GIF picker send hook");
            }
            if !s.actions_composer_insert {
                push_unique(scan_missing, "the Discord composer insert action hooks");
            }
        }
        "stickerPaste"
            if !s.sticker_picked
                && !(actions_platform_supported(platform)
                    && s.sticker_picker_send
                    && s.actions_composer_insert) =>
        {
            push_unique(scan_missing, "the sticker picker hook");
        }
        "quickMention" if !s.actions_composer_mention => {
            push_unique(scan_missing, "the Discord composer mention action hooks");
        }
        "readAllNotificationsButton" if !s.actions_mark_guilds => {
            push_unique(scan_missing, "the Discord mark-guilds-read action hooks");
        }
        "showHiddenChannels" if !s.channel_list => {
            push_unique(scan_missing, "the server channel list hooks");
        }
        "showHiddenChannels" => {
            let store = actions_platform_supported(platform) && s.actions_store;
            for (note, applies) in [
                (
                    "Discord's list of people in voice channels cannot be read here, so \"Voice and stage channels with people in them\" also shows the empty ones.",
                    !store,
                ),
                (
                    "A change here may take up to a minute to show in the channel list.",
                    !(store && s.channel_list_refresh),
                ),
                (
                    "The page of a hidden text channel closes by itself after a moment.",
                    !s.channel_page,
                ),
            ] {
                partial_notes.extend(applies.then(|| note.to_owned()));
            }
        }
        "noMaskedUrlPaste" if !s.masked_url_paste => {
            push_unique(scan_missing, "the masked URL paste hook");
        }
        "moreQuickReactions" if !s.quick_reactions_take => {
            push_unique(scan_missing, "the quick reactions hook");
        }
        "showAllMessageButtons" if !s.hover_bar_shift => {
            push_unique(scan_missing, "the hover bar visibility hook");
        }
        "superReactionTweaks" => match (s.burst_playing_count, s.super_react_default) {
            (false, false) => push_unique(scan_missing, "the super reaction hooks"),
            (true, false) => partial_notes.push(
                "The emoji picker burst toggle hooks were not found, so Super React By Default is unavailable."
                    .to_owned(),
            ),
            (false, true) => partial_notes.push(
                "The burst playing counter hook was not found, so Super Reaction playing limits are unavailable."
                    .to_owned(),
            ),
            (true, true) => {}
        },
        _ => {}
    }
}
