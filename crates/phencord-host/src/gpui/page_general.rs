//! The Phencord page: the board, quick actions, settings of Phencord itself,
//! and what some plugins show here.

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};

use super::{
   actions::Action,
   builder::Builder,
   builder_page::ROW_GAP,
   page_board::render_board,
   raw_div::RawDiv,
   style::{
      BtnSize,
      BtnVariant,
   },
};

pub(super) fn render_general_page(
   b: &Builder,
   mut root: RawDiv,
   paths: &PhencordPaths,
   cfg: &PhencordConfig,
) -> RawDiv {
   root = b.push_div(root, render_board(b, paths, cfg));
   root = b.push_div(root, quick_actions(b));
   root = b.push_div(root, settings(b, cfg));
   root = b.push_div(
      root,
      b.page_section(
         "Notifications",
         "The ones Phencord sends. Discord's own, like new messages, are not among them.",
         b.buttons([
            (
               "pc-notif-test",
               "Test Notification",
               None,
               Action::TestNotification,
            ),
            (
               "pc-notif-log",
               "View Notification Log",
               None,
               Action::OpenLogFile,
            ),
         ]),
      ),
   );
   root = b.push_div(
      root,
      b.page_section(
         "Support",
         "Copies your platform, Safe Mode state, theme, number of plugins and state of the hooks, to paste into a support request. Your user folder is left out.",
         b.buttons([(
            "pc-support-copy",
            "Copy Debug Info",
            None,
            Action::CopyDebugInfo,
         )]),
      ),
   );
   if cfg.show_startup_timings {
      root = b.push_div(root, startup_timings(b));
   }
   if crate::plugins::is_active("memberCount") {
      if let Some(servers) = member_counts(b, cfg) {
         root = b.push_div(root, servers);
      }
   }
   if crate::plugins::is_active("spotifyControls") {
      crate::spotify::refresh_async_if_stale();
      root = b.push_div(root, spotify(b));
   }
   if crate::plugins::is_active("gameActivityToggle") {
      root = b.push_div(root, activity(b));
   }
   if crate::plugins::is_active("serverInfo") {
      root = super::card_server_info::render_server_info_section(b, root);
   }
   root
}

fn quick_actions(b: &Builder) -> RawDiv {
   let icons = b.sym.icons.as_ref();
   let folder = icons.map(|i| i.folder);
   let again = icons.map(|i| i.retry);
   let buttons = [
      (
         "pc-qa-log",
         "Notification Log",
         icons.map(|i| i.log_doc),
         Action::OpenLogFile,
      ),
      (
         "pc-qa-qcss",
         "Edit QuickCSS",
         icons.map(|i| i.pencil_sparkle),
         Action::EditQuickCss,
      ),
      (
         "pc-qa-relaunch",
         "Relaunch Discord",
         again,
         Action::RelaunchDiscord,
      ),
      (
         "pc-qa-folder",
         "Open Settings Folder",
         folder,
         Action::OpenSettingsDir,
      ),
      (
         "pc-qa-themes",
         "Open Themes Folder",
         folder,
         Action::OpenThemesDir,
      ),
      ("pc-qa-reload", "Reload Assets", again, Action::ReloadAll),
   ];
   b.page_section("Quick actions", "", b.button_grid(buttons))
}

fn settings(b: &Builder, cfg: &PhencordConfig) -> RawDiv {
   let rows = [
      (
         "pc-sw-customcss",
         "Enable Custom CSS",
         "Use the styles from your QuickCSS file",
         cfg.custom_css_enabled,
         Action::ToggleCustomCss,
      ),
      (
         "pc-sw-startup-timings",
         "Show Startup Timings",
         "Show how long Phencord's own loading steps took on this settings page",
         cfg.show_startup_timings,
         Action::ToggleStartupTimings,
      ),
      (
         "pc-sw-safemode",
         "Safe Mode (Next Launch)",
         "Start once without themes and plugins, then turn off again",
         cfg.safe_mode,
         Action::ToggleSafeMode,
      ),
   ];
   let mut body = b.v_stack(ROW_GAP);
   for (id, title, note, is_on, action) in rows {
      body = b.push_div(body, b.switch_row(id, title, note, is_on, action));
   }
   b.page_section("Settings", "", body)
}

fn startup_timings(b: &Builder) -> RawDiv {
   let marks = crate::startup_timings::startup_timings_snapshot();
   let ms = |us: u64| us as f64 / 1000.0;
   let steps = marks.iter().take(16).map(|mark| {
      let [since, own] = [ms(mark.since_boot_us), ms(mark.delta_us)];
      (mark.label.as_str(), format!("{since:.2} ms (+{own:.2} ms)"))
   });
   let card = b.push_div(b.dark_card(0.0), b.facts(steps));
   b.page_section(
      "Startup timings",
      "Time since Discord loaded Phencord. Discord's own start-up is not included.",
      card,
   )
}

/// `None` while no server is known.
fn member_counts(b: &Builder, cfg: &PhencordConfig) -> Option<RawDiv> {
   let show_voice = cfg
      .plugin_settings
      .get("memberCount")
      .and_then(|m| m.get("voiceActivity"))
      .and_then(|v| v.as_bool())
      .unwrap_or(true);
   let servers = crate::plugins::ui_rendering_a::live_member_counts_snapshot(show_voice);
   if servers.is_empty() {
      return None;
   }
   let rows = servers
      .iter()
      .take(8)
      .map(|(name, summary)| (name.as_str(), summary));
   let card = b.push_div(b.dark_card(0.0), b.facts(rows));
   Some(b.page_section("Live server telemetry", "", card))
}

fn spotify(b: &Builder) -> RawDiv {
   let status = match crate::plugins::permissions_rpc_dev::get_spotify_track_state() {
      Some(track) if !track.title.is_empty() => {
         let state = if track.is_playing {
            "Playing"
         } else {
            "Paused"
         };
         format!("{state}: {} by {}", track.title, track.artist)
      },
      _ => "Spotify not running or no active track.".to_owned(),
   };
   let buttons = b.buttons([
      ("pc-sp-prev", "Previous", None, Action::SpotifyPrev),
      ("pc-sp-pp", "Play / Pause", None, Action::SpotifyPlayPause),
      ("pc-sp-next", "Next", None, Action::SpotifyNext),
   ]);
   b.page_section("Spotify controls", &status, buttons)
}

fn activity(b: &Builder) -> RawDiv {
   let shown = crate::plugins::permissions_rpc_dev::game_activity_state();
   let mut row = b.h_row(10.0, false, true);
   for (id, on, hidden, is_on, action) in [
      (
         "pc-gat-game",
         "Game Activity: ON",
         "Game Activity: HIDDEN",
         shown.show_current_game,
         Action::ToggleGameActivity,
      ),
      (
         "pc-gat-spotify",
         "Spotify Activity: ON",
         "Spotify Activity: HIDDEN",
         shown.show_spotify_activity,
         Action::ToggleSpotifyActivity,
      ),
   ] {
      let (label, variant) = if is_on {
         (on, BtnVariant::Primary)
      } else {
         (hidden, BtnVariant::Secondary)
      };
      row = b.push_button(row, b.button(id, label, variant, BtnSize::Md, action));
   }
   b.page_section("Phencord Toolbox", "", row)
}
