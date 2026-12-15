//! Updater tab renderer: auto-update toggles, release channel selector, build info, and update actions.

use std::sync::PoisonError;

use phencord_common::PhencordConfig;
use phencord_updater::{
    current_banner, UpdateChannel, UpdateKind, BUILD_CHANNEL, BUILD_COMMIT, CURRENT_VERSION,
};

use super::actions::Action;
use super::builder::Builder;
use super::raw_div::RawDiv;
use super::state::{OpenSelect, OPEN_SELECT};
use super::style::{BtnSize, BtnVariant};

pub(super) fn render_updater_page(b: &Builder, mut root: RawDiv, cfg: &PhencordConfig) -> RawDiv {
    root = b.push_div(
        root,
        b.switch_row(
            "pc-upd-auto",
            "Automatically update",
            "Automatically check for Phencord updates on startup",
            cfg.updates.auto_check,
            Action::ToggleAutoUpdate,
        ),
    );
    root = b.push_div(
        root,
        b.switch_row(
            "pc-upd-notify",
            "Get notified when an update is available",
            "Show a notification toast when a Phencord update is available",
            cfg.updates.notify_on_update,
            Action::ToggleNotifyOnUpdate,
        ),
    );

    let channel = UpdateChannel::parse(&cfg.updates.channel);
    let open_sel = *OPEN_SELECT
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let mut ch_sec = b.v_stack(6.0);
    ch_sec = b.push_div(ch_sec, b.section_heading("Release Channel"));
    ch_sec = b.push_div(
        ch_sec,
        b.body_text("Choose Stable for official releases, Beta for versioned prereleases (vX.Y.Z-beta.N), or Nightly for rolling builds from main."),
    );
    let ch_opts = vec![
        ("stable".to_owned(), "Stable".to_owned()),
        ("beta".to_owned(), "Beta".to_owned()),
        ("nightly".to_owned(), "Nightly".to_owned()),
    ];
    let ch_sel = b
        .native_select(
            "pc-upd-channel",
            "Release Channel",
            channel.as_str(),
            &ch_opts,
            Action::SelectUpdateChannel,
        )
        .unwrap_or_else(|| {
            b.select_dropdown(
                "pc-upd-channel",
                7,
                open_sel == OpenSelect::UpdateChannel,
                channel.label(),
                vec![
                    (
                        "Stable".to_owned(),
                        channel == UpdateChannel::Stable,
                        Action::SetUpdateChannel(0),
                    ),
                    (
                        "Beta".to_owned(),
                        channel == UpdateChannel::Beta,
                        Action::SetUpdateChannel(1),
                    ),
                    (
                        "Nightly".to_owned(),
                        channel == UpdateChannel::Nightly,
                        Action::SetUpdateChannel(2),
                    ),
                ],
            )
        });
    ch_sec = b.push_div(ch_sec, ch_sel);
    root = b.push_div(root, ch_sec);

    let build_tag = if BUILD_COMMIT.is_empty() {
        format!("v{CURRENT_VERSION} · {BUILD_CHANNEL}")
    } else {
        format!("v{CURRENT_VERSION} · {BUILD_CHANNEL} · {BUILD_COMMIT}")
    };
    let mut repo_sec = b.v_stack(6.0);
    repo_sec = b.push_div(repo_sec, b.section_heading("Repo"));
    let mut repo_line = b.h_row_auto(0.0, false);
    repo_line = b.push_div(repo_line, b.link_text(&cfg.updates.github_repo));
    repo_line = b.push_div(repo_line, b.body_text(" ("));
    repo_line = b.push_div(repo_line, b.link_text(&build_tag));
    repo_line = b.push_div(repo_line, b.body_text(")"));
    repo_sec = b.push_div(repo_sec, repo_line);
    root = b.push_div(root, repo_sec);

    root = b.push_div(root, b.divider());

    let banner = current_banner();
    let in_flight = crate::self_update::is_update_in_flight();
    let live_status = crate::self_update::current_update_status();
    let channel_mismatch = !BUILD_CHANNEL.eq_ignore_ascii_case("local")
        && !BUILD_CHANNEL.eq_ignore_ascii_case(channel.as_str());
    let can_install_update = in_flight || banner.kind != UpdateKind::UpToDate || channel_mismatch;
    let status_line = if let Some(progress_msg) = live_status {
        progress_msg
    } else {
        match banner.kind {
            UpdateKind::UpToDate if channel_mismatch => format!(
                "Running {BUILD_CHANNEL} build; click Switch & Restart ({}) to install the latest {} release.",
                channel.label(),
                channel.label()
            ),
            UpdateKind::UpToDate => "Up to Date!".to_owned(),
            UpdateKind::NewRelease => banner
                .message
                .unwrap_or_else(|| "A newer Phencord release is available.".to_owned()),
            UpdateKind::PhoenixUpdated => banner
                .message
                .unwrap_or_else(|| "Discord Phoenix updated — some hooks need a Phencord update.".to_owned()),
        }
    };

    let mut upd_sec = b.v_stack(10.0);
    upd_sec = b.push_div(upd_sec, b.section_heading("Updates"));
    upd_sec = b.push_div(upd_sec, b.body_text(&status_line));
    let mut btn_row = b.h_row(10.0, false, true);
    if can_install_update {
        let install_label = if in_flight {
            "Updating...".to_owned()
        } else if channel_mismatch {
            format!("Switch & Restart ({})", channel.label())
        } else {
            "Update & Restart".to_owned()
        };
        let install_variant = if in_flight {
            BtnVariant::Secondary
        } else {
            BtnVariant::Primary
        };
        btn_row = b.push_button(
            btn_row,
            b.button(
                "pc-upd-install",
                &install_label,
                install_variant,
                BtnSize::Md,
                Action::InstallUpdate,
            ),
        );
    }
    btn_row = b.push_button(
        btn_row,
        b.button(
            "pc-upd-check",
            "Check for Updates",
            if can_install_update {
                BtnVariant::Secondary
            } else {
                BtnVariant::Primary
            },
            BtnSize::Md,
            Action::CheckUpdates,
        ),
    );
    upd_sec = b.push_div(upd_sec, btn_row);
    root = b.push_div(root, upd_sec);

    root
}
