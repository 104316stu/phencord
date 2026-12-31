//! What the Themes page changes in the settings: the theme that is on and the
//! picture behind it.

use phencord_common::{
   PhencordPaths,
   config::BackdropChange,
};

use super::{
   cache::mutate_config_and_reload,
   state::set_notice,
};
use crate::native_input;

pub(super) fn prepare_wear_theme(
   paths: &PhencordPaths,
   file: &str,
   is_on: bool,
) -> Option<anyhow::Result<String>> {
   (!is_on).then(|| crate::gallery::unpack(paths, file).map(|()| file.to_owned()))
}

pub(super) fn prepare_wear_picture(
   paths: &PhencordPaths,
   file: &str,
) -> Option<anyhow::Result<String>> {
   Some(crate::gallery::wear_picture(paths, file))
}

pub(super) fn prepare_add_picture(
   paths: &PhencordPaths,
   from: &std::path::Path,
) -> Option<anyhow::Result<String>> {
   Some(crate::gallery::add_picture(paths, from))
}

/// Applies the result of `WearTheme`, `WearPicture`, or `AddPicture` onto
/// `cfg`, preserving per-theme `theme_backdrops` tweaks while clearing a
/// global wallpaper when putting on a theme that brings its own.
pub(super) fn apply_wear_to_config(
   paths: &PhencordPaths,
   cfg: &mut phencord_common::PhencordConfig,
   theme: Option<String>,
) {
   let has_wallpaper = theme
      .as_deref()
      .is_some_and(|file| crate::gallery::has_wallpaper(paths, file));
   cfg.keep_look();
   cfg.active_theme = theme;
   if has_wallpaper {
      // A picture chosen for all themes would lie over the theme's own one, and
      // what was set for that picture is not meant for this one.
      cfg.backdrop = Default::default();
   }
}

/// Discord's own look. A picture that was chosen for all themes only hides,
/// **Show the wallpaper** brings it back.
pub(super) fn apply_default_look(cfg: &mut phencord_common::PhencordConfig) {
   cfg.keep_look();
   cfg.active_theme = None;
   cfg.change_backdrop(BackdropChange::Shown(false));
}

/// Applies the result of `ChooseWallpaperImage` onto `cfg` and ends any open
/// holiday question so the next start keeps the user's chosen picture.
pub(super) fn apply_chosen_wallpaper(cfg: &mut phencord_common::PhencordConfig, stored: String) {
   cfg.keep_holiday_on();
   cfg.backdrop.image = Some(stored);
   cfg.backdrop.enabled = true;
   // Whoever chooses a picture wants to see it with the theme that is on.
   cfg.change_backdrop(BackdropChange::Shown(true));
}

/// Puts a theme of the gallery on, `None` takes the one that is on off.
pub(super) fn wear(paths: &PhencordPaths, theme: Option<anyhow::Result<String>>) {
   let theme = match theme.transpose() {
      Ok(theme) => theme,
      Err(e) => {
         log::warn!("themes: {e:#}");
         set_notice(format!("This theme could not be put on: {e}"));
         native_input::schedule_ui_refresh();
         return;
      },
   };
   change_look(|cfg| apply_wear_to_config(paths, cfg, theme));
}

pub(super) fn change_look(change: impl FnOnce(&mut phencord_common::PhencordConfig)) {
   crate::holiday::withdraw();
   mutate_config_and_reload(change);
   native_input::schedule_ui_refresh();
}
