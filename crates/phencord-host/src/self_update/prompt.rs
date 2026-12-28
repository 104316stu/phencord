//! Semantic popup draft construction and presentation for Phencord updates and
//! Discord Phoenix compatibility events.
#![forbid(unsafe_code)]

use std::sync::Arc;

use phencord_backdrop::toast::{
   DismissKind,
   PromptHeaderMeta,
   PromptProgress,
   PromptTone,
   UpdatePromptSpec,
   show_update_prompt,
   update_prompt_status,
};
use phencord_common::{
   PhencordConfig,
   PhencordPaths,
   discord::{
      DISCORD_CHANNEL,
      channel_name,
   },
};
use phencord_updater::{
   CURRENT_VERSION,
   PhoenixCompatStatus,
   UpdateBannerState,
   UpdateChannel,
   UpdateKind,
   format_degraded_summary,
   set_banner,
};

use super::{
   check::{
      DismissTarget,
      handle_prompt_dismiss,
      run_full_update_check,
   },
   clear_update_status,
   format_version_pill,
   password_note,
   start_combined_update,
   start_discord_update,
   start_native_update,
};
use crate::native_input;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PromptAction {
   UpdatePhencord,
   UpdateDiscord,
   UpdateBoth,
   Recheck,
   DismissOnly,
}

pub(super) struct PromptDraft {
   pub(super) tone:               PromptTone,
   pub(super) title:              String,
   pub(super) busy_title:         Option<String>,
   pub(super) complete_title:     Option<String>,
   pub(super) header_meta:        PromptHeaderMeta,
   pub(super) body:               String,
   pub(super) primary_label:      String,
   pub(super) busy_primary_label: Option<String>,
   pub(super) secondary_label:    Option<String>,
   pub(super) primary_dismisses:  bool,
   pub(super) dismiss_target:     DismissTarget,
   pub(super) action:             PromptAction,
}

/// Whether the notice has something else to offer now than to check again.
pub(super) fn can_be_updated(banner: &UpdateBannerState) -> bool {
   banner.phoenix.status.has_installable_patch()
      || banner.phoenix.status.can_update_discord()
      || banner.kind == UpdateKind::NewRelease
}

fn spawn_prompt_recheck(paths: PhencordPaths) {
   let _ = std::thread::Builder::new()
      .name("phencord-prompt-recheck".to_owned())
      .spawn(move || {
         let cfg = PhencordConfig::load_or_default(&paths.config_file).unwrap_or_default();
         let channel = UpdateChannel::parse(&cfg.updates.channel);
         let banner = run_full_update_check(&paths, &cfg.updates);
         clear_update_status();
         let banner_clone = banner.clone();
         set_banner(banner);
         native_input::schedule_ui_refresh();

         let is_ready = can_be_updated(&banner_clone);
         super::on_manual_check_finished(channel, &banner_clone, is_ready);
         if is_ready {
            present_banner_prompt(paths, &banner_clone, channel, true);
         } else if let Some(err) = banner_clone.last_error.as_deref() {
            update_prompt_status(
               &format!("Check failed: {err}"),
               PromptProgress::Hidden,
               true,
               false,
            );
         } else {
            let msg = match banner_clone.phoenix.status {
               PhoenixCompatStatus::UpstreamWaitForPatch => {
                  let up = banner_clone
                     .phoenix
                     .latest_upstream_version
                     .as_deref()
                     .unwrap_or("the new build");
                  format!("Still waiting for a Phencord patch for Discord {up} (checked just now).")
               },
               PhoenixCompatStatus::DegradedWaitingForPatch => {
                  "Still waiting for a compatible Phencord patch (checked just now).".to_owned()
               },
               _ => {
                  banner_clone
                     .phoenix
                     .settings_summary(banner_clone.latest_version.as_deref())
               },
            };
            update_prompt_status(&msg, PromptProgress::Hidden, false, false);
         }
      });
}

fn short_rel_label(banner: &UpdateBannerState) -> String {
   banner
      .latest_version
      .as_deref()
      .map(|v| format!("v{}", v.trim_start_matches(['v', 'V'])))
      .unwrap_or_else(|| "the latest release".to_owned())
}

pub(super) fn build_prompt_draft(
   banner: &UpdateBannerState,
   channel: UpdateChannel,
   force_show: bool,
) -> Option<PromptDraft> {
   let phx = &banner.phoenix;
   let effective_status = if !force_show && phx.status.should_notify() {
      if phx.status.has_installable_patch() {
         if banner.dismissed {
            return None;
         }
         phx.status
      } else if phx.dismissed {
         PhoenixCompatStatus::UpToDate
      } else {
         phx.status
      }
   } else {
      phx.status
   };
   let cur_ver = format!("v{CURRENT_VERSION}");
   let target_ver = banner
      .latest_version
      .as_deref()
      .map(|v| format_version_pill(v, channel))
      .unwrap_or_else(|| channel.label().to_owned());
   let phx_subject = phx
      .relevant_phoenix_version()
      .map(|v| format!("Phoenix {v}"))
      .unwrap_or_else(|| "Discord Phoenix".to_owned());

   let draft = match effective_status {
      PhoenixCompatStatus::DegradedPatchReady => {
         let ver = short_rel_label(banner);
         let body = if phx.patch_targets_build {
            let build = phx
               .installed_version
               .as_deref()
               .unwrap_or("this Discord build");
            format!("Phencord {ver} adds support for Discord {build}. Update and restart?")
         } else {
            let summary = format_degraded_summary(&phx.degraded_subsystems);
            format!("Some hooks did not apply ({summary}). Update to {ver} and restart?")
         };
         PromptDraft {
            tone: PromptTone::Warning,
            title: "Discord Updated, Patch Ready".to_owned(),
            busy_title: Some("Updating Phencord".to_owned()),
            complete_title: Some("Update Ready".to_owned()),
            header_meta: PromptHeaderMeta::VersionTransition {
               current: cur_ver,
               target:  target_ver,
            },
            body,
            primary_label: "Update & Restart".to_owned(),
            busy_primary_label: Some("Updating...".to_owned()),
            secondary_label: Some("Later".to_owned()),
            primary_dismisses: false,
            dismiss_target: banner
               .latest_version
               .clone()
               .map(DismissTarget::PhencordVersion)
               .unwrap_or(DismissTarget::None),
            action: PromptAction::UpdatePhencord,
         }
      },
      PhoenixCompatStatus::UpstreamPatchReady => {
         let up = phx
            .latest_upstream_version
            .as_deref()
            .unwrap_or("new build");
         let ver = short_rel_label(banner);
         let dismiss_target = banner
            .latest_version
            .clone()
            .map(DismissTarget::PhencordVersion)
            .unwrap_or(DismissTarget::None);
         if phx.can_update_discord_and_phencord() {
            PromptDraft {
               tone: PromptTone::Update,
               title: format!("Discord {up} & Phencord {ver}"),
               busy_title: Some("Updating Discord & Phencord".to_owned()),
               complete_title: Some("Update Ready".to_owned()),
               header_meta: PromptHeaderMeta::VersionTransition {
                  current: cur_ver,
                  target:  target_ver,
               },
               body: format!(
                  "Discord {up} and Phencord {ver} are ready. Update both in place and restart?"
               ),
               primary_label: "Update All & Restart".to_owned(),
               busy_primary_label: Some("Updating...".to_owned()),
               secondary_label: Some("Later".to_owned()),
               primary_dismisses: false,
               dismiss_target,
               action: PromptAction::UpdateBoth,
            }
         } else {
            PromptDraft {
               tone: PromptTone::Update,
               title: format!("Patch Ready for Discord {up}"),
               busy_title: Some("Updating Phencord".to_owned()),
               complete_title: Some("Update Ready".to_owned()),
               header_meta: PromptHeaderMeta::VersionTransition {
                  current: cur_ver,
                  target:  target_ver,
               },
               body: format!(
                  "Discord {up} is out. Update Phencord to {ver} first so all hooks keep working."
               ),
               primary_label: "Update & Restart".to_owned(),
               busy_primary_label: Some("Updating...".to_owned()),
               secondary_label: Some("Later".to_owned()),
               primary_dismisses: false,
               dismiss_target,
               action: PromptAction::UpdatePhencord,
            }
         }
      },
      PhoenixCompatStatus::DegradedWaitingForPatch => {
         PromptDraft {
            tone:               PromptTone::Warning,
            title:              "Discord Phoenix Updated".to_owned(),
            busy_title:         Some("Checking for Patch".to_owned()),
            complete_title:     None,
            header_meta:        PromptHeaderMeta::StatusBadges {
               subject: phx_subject,
               status:  "No patch yet".to_owned(),
            },
            body:               format!(
               "Some hooks did not apply ({}). No Phencord patch is out yet.",
               format_degraded_summary(&phx.degraded_subsystems)
            ),
            primary_label:      "Check Again".to_owned(),
            busy_primary_label: Some("Checking...".to_owned()),
            secondary_label:    Some("Got it".to_owned()),
            primary_dismisses:  false,
            dismiss_target:     phx
               .installed_sha
               .clone()
               .map(DismissTarget::PhoenixSha)
               .unwrap_or(DismissTarget::None),
            action:             PromptAction::Recheck,
         }
      },
      PhoenixCompatStatus::UpstreamWaitForPatch => {
         let up = phx
            .latest_upstream_version
            .as_deref()
            .unwrap_or("new build");
         PromptDraft {
            tone:               PromptTone::Warning,
            title:              "New Discord Build Out".to_owned(),
            busy_title:         Some("Checking for Patch".to_owned()),
            complete_title:     None,
            header_meta:        PromptHeaderMeta::StatusBadges {
               subject: phx_subject,
               status:  "Wait for patch".to_owned(),
            },
            body:               format!(
               "Discord {up} is available, but no Phencord patch supports it yet. Hold off updating Discord."
            ),
            primary_label:      "Check Again".to_owned(),
            busy_primary_label: Some("Checking...".to_owned()),
            secondary_label:    Some("Got it".to_owned()),
            primary_dismisses:  false,
            dismiss_target:     phx
               .latest_upstream_version
               .clone()
               .map(DismissTarget::PhoenixUpstreamVersion)
               .unwrap_or(DismissTarget::None),
            action:             PromptAction::Recheck,
         }
      },
      PhoenixCompatStatus::UpstreamSupported => {
         let up = phx
            .latest_upstream_version
            .as_deref()
            .unwrap_or("new build");
         let header_meta = match phx.installed_version.as_deref().filter(|v| !v.is_empty()) {
            Some(inst) => {
               PromptHeaderMeta::VersionTransition {
                  current: format!("Phoenix {inst}"),
                  target:  format!("Phoenix {up}"),
               }
            },
            None => {
               PromptHeaderMeta::StatusBadges {
                  subject: phx_subject,
                  status:  "Supported".to_owned(),
               }
            },
         };
         let (title, body) = if phx.is_channel_switch() {
            let from = channel_name(phx.installed_channel.as_deref().unwrap_or_default());
            let to = channel_name(DISCORD_CHANNEL);
            (
               format!("Discord {to} Available"),
               format!(
                  "Phencord has moved to Discord {to}. {from} stops working soon. Your account and settings stay."
               ),
            )
         } else {
            (
               format!("Discord {up} Available"),
               format!(
                  "Phencord v{CURRENT_VERSION} supports Discord {up}. Update Discord in place and restart?"
               ),
            )
         };
         PromptDraft {
            tone: PromptTone::Update,
            title,
            busy_title: Some("Updating Discord".to_owned()),
            complete_title: Some("Discord Updated".to_owned()),
            header_meta,
            body,
            primary_label: "Update Discord".to_owned(),
            busy_primary_label: Some("Updating...".to_owned()),
            secondary_label: Some("Later".to_owned()),
            primary_dismisses: false,
            dismiss_target: phx
               .latest_upstream_version
               .as_deref()
               .map(str::trim)
               .filter(|v| !v.is_empty())
               .map(|v| DismissTarget::PhoenixUpstreamVersion(format!("supported:{v}")))
               .unwrap_or(DismissTarget::None),
            action: PromptAction::UpdateDiscord,
         }
      },
      PhoenixCompatStatus::UpdatedAllGood => {
         let body = if phx.active_hooks > 0 {
            format!(
               "All {} Phencord hooks loaded cleanly on this Discord build.",
               phx.active_hooks
            )
         } else {
            "All Phencord hooks loaded cleanly on this Discord build.".to_owned()
         };
         PromptDraft {
            tone: PromptTone::Success,
            title: "Discord Updated, All Good".to_owned(),
            busy_title: None,
            complete_title: None,
            header_meta: PromptHeaderMeta::StatusBadges {
               subject: phx_subject,
               status:  "All hooks active".to_owned(),
            },
            body,
            primary_label: "Got it".to_owned(),
            busy_primary_label: None,
            secondary_label: None,
            primary_dismisses: true,
            dismiss_target: phx
               .installed_sha
               .clone()
               .map(DismissTarget::PhoenixSha)
               .unwrap_or(DismissTarget::None),
            action: PromptAction::DismissOnly,
         }
      },
      PhoenixCompatStatus::UpToDate
         if banner.kind == UpdateKind::NewRelease && (force_show || !banner.dismissed) =>
      {
         PromptDraft {
            tone:               PromptTone::Update,
            title:              "Phencord Update Available".to_owned(),
            busy_title:         Some("Updating Phencord".to_owned()),
            complete_title:     Some("Update Ready".to_owned()),
            header_meta:        PromptHeaderMeta::VersionTransition {
               current: cur_ver,
               target:  target_ver,
            },
            body:
               "Download the verified update in place and restart Discord automatically.".to_owned(),
            primary_label:      "Update & Restart".to_owned(),
            busy_primary_label: Some("Updating...".to_owned()),
            secondary_label:    Some("Later".to_owned()),
            primary_dismisses:  false,
            dismiss_target:     banner
               .latest_version
               .clone()
               .map(DismissTarget::PhencordVersion)
               .unwrap_or(DismissTarget::None),
            action:             PromptAction::UpdatePhencord,
         }
      },
      PhoenixCompatStatus::UpToDate => return None,
   };
   Some(draft)
}

/// Makes room for what macOS is going to ask, the card holds two lines.
pub(super) fn add_password_note(draft: &mut PromptDraft, banner: &UpdateBannerState, note: &str) {
   let phx = &banner.phoenix;
   let short = match draft.action {
      PromptAction::UpdateBoth => "Update both in place and restart?".to_owned(),
      PromptAction::UpdateDiscord if phx.is_channel_switch() => {
         let from = channel_name(phx.installed_channel.as_deref().unwrap_or_default());
         format!("{from} stops working soon. Your account stays.")
      },
      PromptAction::UpdateDiscord => "Update Discord in place and restart?".to_owned(),
      _ => return,
   };
   draft.body = format!("{short} {note}");
}

pub(super) fn build_prompt_spec(
   paths: PhencordPaths,
   banner: &UpdateBannerState,
   channel: UpdateChannel,
   force_show: bool,
) -> Option<UpdatePromptSpec> {
   let mut draft = build_prompt_draft(banner, channel, force_show)?;
   if let Some(note) = password_note() {
      add_password_note(&mut draft, banner, note);
   }
   let p_action = paths.clone();
   let p_dismiss = paths;
   let primary_dismiss_target = draft.dismiss_target.clone();
   let dismiss_target = draft.dismiss_target;
   let action = draft.action;

   Some(UpdatePromptSpec {
      tone:               draft.tone,
      title:              draft.title,
      busy_title:         draft.busy_title,
      complete_title:     draft.complete_title,
      header_meta:        draft.header_meta,
      body:               draft.body,
      primary_label:      draft.primary_label,
      busy_primary_label: draft.busy_primary_label,
      secondary_label:    draft.secondary_label,
      primary_dismisses:  draft.primary_dismisses,
      on_update:          Arc::new(move || {
         match action {
            PromptAction::Recheck => spawn_prompt_recheck(p_action.clone()),
            PromptAction::UpdateDiscord => {
               let _ = start_discord_update(p_action.clone());
            },
            PromptAction::UpdateBoth => {
               let _ = start_combined_update(p_action.clone());
            },
            PromptAction::UpdatePhencord => {
               let _ = start_native_update(p_action.clone());
            },
            PromptAction::DismissOnly => {
               handle_prompt_dismiss(&p_action, &primary_dismiss_target, DismissKind::Later);
            },
         }
      }),
      on_dismiss:         Arc::new(move |kind| {
         handle_prompt_dismiss(&p_dismiss, &dismiss_target, kind);
      }),
   })
}

/// Shows the appropriate Discord-styled popup for either a Phencord release or
/// a Phoenix compatibility event.
pub(crate) fn present_banner_prompt(
   paths: PhencordPaths,
   banner: &UpdateBannerState,
   channel: UpdateChannel,
   force_show: bool,
) {
   let Some(spec) = build_prompt_spec(paths, banner, channel, force_show) else {
      return;
   };
   crate::holiday::after_the_question(move || show_update_prompt(spec));
}
