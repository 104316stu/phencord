//! The board at the top of the Phencord page: the bird of the installer, the
//! name of the program and one line about how things are.

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
   discord::{
      DISCORD_CHANNEL,
      channel_name,
   },
};
use phencord_updater::{
   BUILD_CHANNEL,
   CURRENT_VERSION,
   PhoenixCompatStatus,
   UpdateBannerState,
   UpdateKind,
   current_banner,
};

use super::{
   builder::Builder,
   page_plugins::count_plugins,
   raw_div::RawDiv,
   style::{
      JUSTIFY_CENTER,
      JUSTIFY_END,
      OVERFLOW_HIDDEN,
      POSITION_ABSOLUTE,
      POSITION_RELATIVE,
      gpui_frac,
      gpui_px,
   },
};
use crate::{
   gallery::{
      self,
      board::pictures,
   },
   native_input,
   theme_hook::Hsla,
};

const HEIGHT: f32 = 200.0;
const RADIUS: f32 = 8.0;
/// Size of the bird's picture, and how far from the right end it hangs.
const BIRD: [f32; 2] = [267.0, 192.0];
const BIRD_RIGHT: f32 = 20.0;
/// The words begin here and never reach the bird.
const WORDS_LEFT: f32 = 28.0;
const WORDS_RIGHT: f32 = BIRD[0] + BIRD_RIGHT + 12.0;

/// The board is the same thing in every theme, like the pictures on the Themes
/// page, so the words on it have colors of their own. This is its paint, under
/// the picture and instead of it.
const PAINT: Hsla = [0.527, 0.673, 0.216, 1.0];
/// At least 6 to 1 on the board.
const CREAM: Hsla = [0.120, 0.583, 0.916, 1.0];
/// At least 5 to 1.
const PALE: Hsla = [0.474, 0.209, 0.822, 1.0];

pub(super) fn render_board(b: &Builder, paths: &PhencordPaths, cfg: &PhencordConfig) -> RawDiv {
   let mut board = b.style_div(b.raw_div(), |s| {
      s.position(POSITION_RELATIVE);
      s.size(gpui_frac(1.0), gpui_px(HEIGHT));
      s.corner_radii(RADIUS, RADIUS, RADIUS, RADIUS);
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
      s.bg(PAINT);
   });
   if let Some(files) = pictures(paths, native_input::schedule_ui_refresh) {
      let path = files.board.to_string_lossy();
      if let Some(paint) = b.wide_file_img("phencord-board", &path, HEIGHT) {
         board = b.push_div(board, over_the_board(b, paint));
      }
      let path = files.bird.to_string_lossy();
      if let Some(bird) = b.file_img("phencord-board-bird", &path, BIRD) {
         let place = b.style_div(over_the_board(b, b.flex(b.raw_div())), |s| {
            s.justify_content(JUSTIFY_END);
            s.padding((HEIGHT - BIRD[1]) / 2.0, BIRD_RIGHT, 0.0, 0.0);
         });
         board = b.push_div(board, b.push_div(place, bird));
      }
   }
   let mut words = b.style_div(over_the_board(b, b.flex_col(b.flex(b.raw_div()))), |s| {
      s.justify_content(JUSTIFY_CENTER);
      s.padding(0.0, WORDS_RIGHT, 0.0, WORDS_LEFT);
   });
   words = b.push_div(words, b.text_line("Phencord", 32.0, Some(700.0), CREAM));
   words = b.push_div(words, b.text_line(&version_line(), 14.0, None, PALE));
   let theme = cfg.active_theme.as_deref().map(gallery::name_of_theme);
   let state = state_line(count_plugins(cfg).0, theme.as_deref(), &current_banner());
   let state = b.style_div(b.text_line(&state, 14.0, Some(500.0), CREAM), |s| {
      s.margin(16.0, 0.0, 0.0, 0.0);
   });
   words = b.push_div(words, state);
   b.push_div(board, words)
}

fn over_the_board(b: &Builder, div: RawDiv) -> RawDiv {
   b.style_div(div, |s| {
      s.position(POSITION_ABSOLUTE);
      s.inset(0.0, 0.0, 0.0, 0.0);
      s.size(gpui_frac(1.0), gpui_px(HEIGHT));
   })
}

fn version_line() -> String {
   let channel = match BUILD_CHANNEL {
      "beta" => "Beta",
      "nightly" => "Nightly",
      _ => "own build",
   };
   format!("Version {CURRENT_VERSION} · {channel}")
}

/// Everything that is worth knowing at a glance. It says nothing about updates
/// before somebody has looked for them.
pub(super) fn state_line(
   plugins: usize,
   theme: Option<&str>,
   banner: &UpdateBannerState,
) -> String {
   let plugins = match plugins {
      0 => "No plugins on".to_owned(),
      1 => "1 plugin on".to_owned(),
      many => format!("{many} plugins on"),
   };
   let theme = match theme {
      Some(name) if name.to_lowercase().ends_with("theme") => name.to_owned(),
      Some(name) => format!("{name} theme"),
      None => "No theme".to_owned(),
   };
   // The patch for a new Discord is a new Phencord as well.
   let is_out =
      banner.kind == UpdateKind::NewRelease || banner.phoenix.status.has_installable_patch();
   let update = match (banner.kind, banner.latest_version.as_deref()) {
      (_, Some(version)) if is_out => {
         Some(format!(
            "Phencord {} is out",
            version.trim_start_matches('v')
         ))
      },
      (_, None) if is_out => Some("A new Phencord is out".to_owned()),
      _ if banner.phoenix.status == PhoenixCompatStatus::UpstreamSupported => {
         Some(if banner.phoenix.is_channel_switch() {
            format!("Discord {} is ready", channel_name(DISCORD_CHANNEL))
         } else {
            "A new Discord is ready".to_owned()
         })
      },
      (UpdateKind::NewRelease | UpdateKind::PhoenixUpdated, _) => {
         Some("Waiting for a patch".to_owned())
      },
      (UpdateKind::UpToDate, _) => {
         let is_known = banner.last_checked_unix.is_some() && banner.last_error.is_none();
         is_known.then(|| "Up to date".to_owned())
      },
   };
   [Some(plugins), Some(theme), update]
      .into_iter()
      .flatten()
      .collect::<Vec<_>>()
      .join("  ·  ")
}

#[cfg(test)]
mod tests {
   use super::*;

   fn banner(kind: UpdateKind, latest: Option<&str>, checked: bool) -> UpdateBannerState {
      UpdateBannerState {
         kind,
         latest_version: latest.map(str::to_owned),
         last_checked_unix: checked.then_some(1),
         ..Default::default()
      }
   }

   #[test]
   fn the_line_says_how_things_are() {
      let fine = banner(UpdateKind::UpToDate, None, true);
      assert_eq!(
         state_line(24, Some("New Year"), &fine),
         "24 plugins on  ·  New Year theme  ·  Up to date"
      );
      assert_eq!(
         state_line(1, Some("My Theme"), &fine),
         "1 plugin on  ·  My Theme  ·  Up to date"
      );
      let new = banner(UpdateKind::NewRelease, Some("v0.4.0"), true);
      assert_eq!(
         state_line(0, None, &new),
         "No plugins on  ·  No theme  ·  Phencord 0.4.0 is out"
      );
   }

   #[test]
   fn a_discord_that_is_ready_is_named() {
      for kind in [UpdateKind::UpToDate, UpdateKind::PhoenixUpdated] {
         let mut ready = banner(kind, Some("0.4.0"), true);
         ready.phoenix.status = PhoenixCompatStatus::UpstreamSupported;
         assert!(state_line(0, None, &ready).ends_with("A new Discord is ready"));
         ready.phoenix.installed_channel = Some("development".to_owned());
         assert!(state_line(0, None, &ready).ends_with("Discord Stable is ready"));
      }
   }

   #[test]
   fn a_patch_that_is_out_is_named() {
      let mut broken = banner(UpdateKind::PhoenixUpdated, Some("0.4.1"), true);
      broken.phoenix.status = PhoenixCompatStatus::DegradedWaitingForPatch;
      assert!(state_line(0, None, &broken).ends_with("Waiting for a patch"));
      broken.phoenix.status = PhoenixCompatStatus::DegradedPatchReady;
      assert!(state_line(0, None, &broken).ends_with("Phencord 0.4.1 is out"));
   }

   #[test]
   fn it_does_not_promise_what_nobody_has_checked() {
      let unchecked = banner(UpdateKind::UpToDate, None, false);
      let mut failed = banner(UpdateKind::UpToDate, None, true);
      failed.last_error = Some("no network".to_owned());
      for state in [unchecked, failed] {
         assert_eq!(state_line(2, None, &state), "2 plugins on  ·  No theme");
      }
   }
}
