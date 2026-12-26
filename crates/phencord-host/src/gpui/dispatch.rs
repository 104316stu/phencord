//! Synchronous action dispatch routing for Phencord Settings controls.

use std::{
   ffi::c_void,
   fs,
   sync::PoisonError,
};

use phencord_common::{
   PhencordPaths,
   config::{
      BackdropChange,
      BackdropFit,
      FakeNitroConfig,
   },
};
use phencord_updater::UpdateChannel;

use super::{
   actions::Action,
   cache::{
      cached_config,
      cached_local_themes,
      mutate_config_and_reload,
      mutate_config_save_only,
   },
   dispatch_async,
   os_dialogs::{
      native_open_image_dialog,
      open_path_or_url,
      relaunch_discord,
   },
   state::{
      OPEN_SELECT,
      OpenSelect,
      PluginModal,
      THEMES_SUBTAB,
      ThemesSubTab,
      clear_notice,
      clear_theme_param_errors,
      close_modal,
      open_modal,
      set_notice,
   },
};
use crate::native_input::{
   self,
   InputField,
};

pub(super) fn ensure_safe_plugins_dir(paths: &PhencordPaths) -> Result<std::path::PathBuf, String> {
   let dir = &paths.plugins_dir;
   match fs::symlink_metadata(dir) {
      Ok(meta) => {
         if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return Err("Plugins path is not a regular directory.".to_owned());
         }
      },
      Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
         paths
            .ensure_dirs()
            .map_err(|e| format!("Failed to create plugins folder: {e}"))?;
         let meta = fs::symlink_metadata(dir)
            .map_err(|e| format!("Failed to verify plugins folder: {e}"))?;
         if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return Err("Plugins path is not a regular directory.".to_owned());
         }
      },
      Err(err) => return Err(format!("Failed to inspect plugins folder: {err}")),
   }
   paths
      .resolve_contained("plugins")
      .ok_or_else(|| "Plugins folder escapes Phencord data directory.".to_owned())
}

pub(super) fn dispatch_action(action: Action, window: *mut c_void, app: *mut c_void) {
   if let Action::Chat(control) = action {
      super::chat_modal::run(control);
      return;
   }
   let Ok(paths) = PhencordPaths::resolve() else {
      return;
   };
   if !matches!(
      action,
      Action::FocusInput(_)
         | Action::FocusPluginSettingText(_, _)
         | Action::FocusThemeParamText(_, _)
   ) {
      native_input::blur();
   }
   let in_history = matches!(
      action,
      Action::HistoryMore
         | Action::HistoryEveryone
         | Action::HistoryTab(_)
         | Action::HistoryProfile(_)
         | Action::HistoryPicture(_)
         | Action::HistoryClosePicture
         | Action::HistoryZoomPicture
         | Action::HistoryPictureMenu
         | Action::HistoryCopyImage(_)
         | Action::HistorySaveImage(_)
         | Action::HistoryClearSearch
         | Action::HistoryBioMore(_)
         | Action::HistoryBioFormat(_)
         | Action::FocusInput(InputField::HistorySearch)
         | Action::HistoryLink(_)
         | Action::HistoryCopy(_)
         | Action::HistoryOpen
   );
   match action {
      Action::SetThemesSubTab(idx) => {
         let next = if idx == 1 {
            ThemesSubTab::Online
         } else {
            ThemesSubTab::Local
         };
         *THEMES_SUBTAB.lock().unwrap_or_else(PoisonError::into_inner) = next;
         *OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner) = OpenSelect::None;
      },
      Action::OpenFakeNitroSettings => {
         open_modal(PluginModal::FakeNitro);
      },
      Action::OpenPluginInfo(plugin_id) => {
         open_modal(PluginModal::PluginInfo(plugin_id));
      },
      Action::OpenThemeInfo(fname) => {
         open_modal(PluginModal::ThemeInfo(fname));
      },
      Action::HistoryMore => super::page_history::show_more(),
      Action::HistoryEveryone => super::page_history::show_everyone(),
      Action::HistoryTab(index) => super::page_history::show_tab(index),
      Action::HistoryProfile(id) => {
         let _ = crate::actions::open_profile_card(id);
      },
      Action::HistoryPicture(url) => {
         super::page_history::show_picture(url);
         native_input::sync_typing();
      },
      Action::HistoryClosePicture => {
         super::page_history::close_picture();
         native_input::sync_typing();
      },
      Action::HistoryZoomPicture => super::page_history::zoom_picture(),
      Action::HistoryCopyImage(url) => {
         super::page_history::close_menu();
         super::page_history::copy_image(url);
      },
      Action::HistorySaveImage(url) => {
         super::page_history::close_menu();
         super::page_history::save_image(url);
      },
      Action::HistoryClearSearch => super::page_history::search(""),
      Action::HistoryBioMore(key) => super::page_history::toggle_bio(key),
      Action::HistoryBioFormat(key) => super::page_history::toggle_bio_format(key),
      // The end of a selection that began on the link.
      Action::HistoryLink(_) if super::select_text::is_any() => {},
      Action::HistoryLink(url) => {
         super::page_history::close_menu();
         super::page_history::open_link(&url);
      },
      Action::HistoryCopy(text) => {
         super::page_history::close_menu();
         let text = super::page_history::public_link(text);
         if crate::actions::copy_text(&text) {
            let _ =
               crate::actions::toast("Copied", crate::plugins::api::actions::ToastKind::Success);
         }
      },
      Action::HistoryOpen => {
         super::page_history::show_everyone();
         let _ = crate::own_page::open();
      },
      Action::ClosePluginModal => {
         close_modal();
      },
      Action::ToggleFavoritePlugin(plugin_id) => {
         let cid = crate::plugins::canonical_plugin_id(&plugin_id).to_owned();
         mutate_config_and_reload(|cfg| {
            let before = cfg.favorite_plugins.len();
            cfg.favorite_plugins
               .retain(|id| crate::plugins::canonical_plugin_id(id) != cid);
            if cfg.favorite_plugins.len() == before {
               cfg.favorite_plugins.push(plugin_id.clone());
            }
         });
      },
      Action::PluginWebsite => {
         open_path_or_url("https://github.com/aerosstube/phencord");
      },
      Action::PluginSource => {
         open_path_or_url("https://github.com/aerosstube/phencord/tree/main/plugins");
      },
      Action::OpenExternalUrl(url) => {
         open_path_or_url(url);
      },
      Action::DismissNotice => {
         clear_notice();
      },
      Action::ToggleSelect(which) => {
         let target = match which {
            1 => OpenSelect::EmojiSize,
            2 => OpenSelect::StickerSize,
            3 => OpenSelect::WallpaperBlur,
            4 => OpenSelect::WallpaperDim,
            5 => OpenSelect::WallpaperOpacity,
            6 => OpenSelect::WallpaperFit,
            7 => OpenSelect::UpdateChannel,
            8 => OpenSelect::CheckEvery,
            _ => OpenSelect::None,
         };
         let mut cur = OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner);
         *cur = if *cur == target {
            OpenSelect::None
         } else {
            target
         };
      },
      Action::FocusInput(field) => {
         *OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner) = OpenSelect::None;
         let cfg = cached_config(&paths);
         let joined_themes;
         let searched;
         let initial = match field {
            InputField::PluginSearch => "",
            InputField::FakeNitroHyperlinkText => cfg.fake_nitro.hyperlink_text.as_str(),
            InputField::OnlineThemeUrl => {
               joined_themes = cfg.online_themes.join("\n");
               joined_themes.as_str()
            },
            InputField::PluginSettingText | InputField::ThemeParamText => "",
            InputField::HistorySearch => {
               searched = super::page_history::searched();
               searched.as_str()
            },
         };
         native_input::focus(field, initial);
      },
      Action::FocusPluginSettingText(plugin_id, key) => {
         *OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner) = OpenSelect::None;
         let cfg = cached_config(&paths);
         let initial = match crate::wasm_bridge::find_setting_meta(&plugin_id, &key) {
            Some(crate::wasm_bridge::SettingValueMeta::Number { default, .. }) => {
               let v = cfg.plugin_setting_f64(&plugin_id, &key, default);
               if v.fract().abs() < 1.0e-6 {
                  format!("{}", v.round() as i64)
               } else {
                  format!("{v}")
               }
            },
            Some(crate::wasm_bridge::SettingValueMeta::String(default)) => {
               cfg.plugin_setting_str(&plugin_id, &key, &default)
                  .to_owned()
            },
            _ => cfg.plugin_setting_str(&plugin_id, &key, "").to_owned(),
         };
         native_input::focus_plugin_setting(&plugin_id, &key, &initial);
      },
      Action::FocusThemeParamText(theme_file, param_name) => {
         *OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner) = OpenSelect::None;
         let cfg = cached_config(&paths);
         let themes = cached_local_themes(&paths);
         let initial = themes
            .iter()
            .find(|t| t.fname == theme_file)
            .and_then(|t| t.params.iter().find(|p| p.name == param_name))
            .map(|p| p.resolve_css_value(cfg.theme_param(&theme_file, &param_name)))
            .or_else(|| cfg.theme_param(&theme_file, &param_name).map(str::to_owned))
            .unwrap_or_default();
         native_input::focus_theme_param(&theme_file, &param_name, &initial);
      },
      Action::ResetPluginSettings(plugin_id) => {
         if crate::wasm_bridge::find_wasm_plugin(&plugin_id).is_some() {
            if let Some((cfg_gen, cfg)) =
               mutate_config_save_only(false, |cfg| cfg.reset_plugin_settings(&plugin_id))
            {
               crate::wasm_bridge::enqueue_sync_config(cfg_gen, cfg);
            }
         } else {
            mutate_config_and_reload(|cfg| cfg.reset_plugin_settings(&plugin_id));
         }
         native_input::blur();
      },
      Action::ResetWasmPlugin(plugin_id) => {
         crate::wasm_bridge::request_reset(plugin_id);
         set_notice("Resetting WASM plugin...");
      },
      Action::ResetThemeParams(theme_file) => {
         mutate_config_and_reload(|cfg| cfg.reset_theme_params(&theme_file));
         clear_theme_param_errors(Some(&theme_file));
         native_input::blur();
      },
      Action::SetFakeNitroEmojiSize(sz) => {
         mutate_config_and_reload(|cfg| cfg.fake_nitro.emoji_size = sz);
         *OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner) = OpenSelect::None;
      },
      Action::SetFakeNitroStickerSize(sz) => {
         mutate_config_and_reload(|cfg| cfg.fake_nitro.sticker_size = sz);
         *OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner) = OpenSelect::None;
      },
      Action::ResetFakeNitroDefaults => {
         let def = FakeNitroConfig::default();
         let def_link = def.hyperlink_text.clone();
         mutate_config_and_reload(|cfg| cfg.fake_nitro = def);
         native_input::clear_field_if_focused(InputField::FakeNitroHyperlinkText, &def_link);
         *OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner) = OpenSelect::None;
      },
      Action::WearTheme(file) => {
         let is_on = cached_config(&paths).active_theme.as_deref() == Some(file.as_str());
         let p = paths.clone();
         std::thread::spawn(move || wear(&p, prepare_wear_theme(&p, &file, is_on)));
      },
      Action::WearPicture(file) => {
         let p = paths.clone();
         std::thread::spawn(move || wear(&p, prepare_wear_picture(&p, &file)));
      },
      Action::AddPicture => {
         let p = paths.clone();
         std::thread::spawn(move || {
            if let Some(from) = native_open_image_dialog() {
               wear(&p, prepare_add_picture(&p, &from));
            }
         });
      },
      Action::ChooseWallpaperImage => {
         let p = paths.clone();
         std::thread::spawn(move || {
            let Some(src) = native_open_image_dialog() else {
               return;
            };
            if let Err(e) = phencord_backdrop::picture::load_picture(&src) {
               set_notice(format!("Unsupported or unreadable image: {e}"));
               native_input::schedule_ui_refresh();
               return;
            }
            let _ = fs::create_dir_all(&p.backgrounds_dir);
            let fname = src
               .file_name()
               .map(|n| n.to_string_lossy().into_owned())
               .unwrap_or_else(|| "wallpaper.png".to_owned());
            let dst = p.backgrounds_dir.join(&fname);
            let stored = if src == dst || fs::copy(&src, &dst).is_ok() {
               format!("backgrounds/{fname}")
            } else {
               src.to_string_lossy().into_owned()
            };
            crate::holiday::withdraw();
            mutate_config_and_reload(|cfg| apply_chosen_wallpaper(cfg, stored));
            set_notice(format!("Background wallpaper set to {fname}."));
            native_input::schedule_ui_refresh();
         });
      },
      Action::SetWallpaperBlur(px) => {
         let blur = BackdropChange::Blur(f32::from(px));
         mutate_config_and_reload(|cfg| cfg.change_backdrop(blur));
         *OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner) = OpenSelect::None;
      },
      Action::SetWallpaperDim(pct) => {
         let dim = BackdropChange::Dim(f32::from(pct) / 100.0);
         mutate_config_and_reload(|cfg| cfg.change_backdrop(dim));
         *OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner) = OpenSelect::None;
      },
      Action::SetWallpaperOpacity(pct) => {
         let opacity = BackdropChange::SurfaceOpacity(f32::from(pct) / 100.0);
         mutate_config_and_reload(|cfg| cfg.change_backdrop(opacity));
         *OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner) = OpenSelect::None;
      },
      Action::SetWallpaperFit(idx) => {
         let fit = match idx {
            1 => BackdropFit::Contain,
            2 => BackdropFit::Stretch,
            _ => BackdropFit::Cover,
         };
         mutate_config_and_reload(|cfg| cfg.change_backdrop(BackdropChange::Fit(fit)));
         *OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner) = OpenSelect::None;
      },
      Action::SetUpdateChannel(idx) => {
         let ch = match idx {
            1 => UpdateChannel::Nightly,
            _ => UpdateChannel::Beta,
         };
         crate::self_update::note_ui_channel_switch(ch);
         mutate_config_and_reload(|cfg| {
            cfg.updates.channel = ch.as_str().to_owned();
            cfg.updates.dismissed_version = None;
         });
         *OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner) = OpenSelect::None;
         dispatch_async::spawn_update_check(&paths);
      },
      Action::SetCheckEvery(hours) => {
         let hours = phencord_common::config::UpdateConfig::clamp_check_every_hours(hours);
         mutate_config_and_reload(|cfg| cfg.updates.check_every_hours = hours);
         *OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner) = OpenSelect::None;
      },
      Action::EditQuickCss => {
         let quickcss = paths.root.join("quickcss.css");
         if !quickcss.exists() {
            let _ = fs::write(
               &quickcss,
               "/* Phencord QuickCSS — changes hot-reload automatically */\n:root {\n  /* --brand-500: #7c5cff; */\n}\n",
            );
         }
         open_path_or_url(&quickcss.to_string_lossy());
         set_notice("Opened quickcss.css in your default editor.");
      },
      Action::OpenSettingsDir => {
         open_path_or_url(&paths.root.to_string_lossy());
      },
      Action::OpenThemesDir => {
         open_path_or_url(&paths.themes_dir.to_string_lossy());
      },
      Action::OpenPluginsDir => {
         match ensure_safe_plugins_dir(&paths) {
            Ok(safe_dir) => open_path_or_url(&safe_dir.to_string_lossy()),
            Err(msg) => set_notice(msg),
         }
      },
      Action::OpenBackgroundsDir => {
         open_path_or_url(&paths.backgrounds_dir.to_string_lossy());
      },
      Action::OpenLogFile => {
         open_path_or_url(&paths.log_file.to_string_lossy());
      },
      Action::RelaunchDiscord => {
         relaunch_discord();
      },
      Action::ReloadAll => {
         crate::apply_all_user_config(&paths);
         set_notice("Reloaded config, themes, wallpaper, and plugins.");
      },
      Action::SpotifyPrev => {
         crate::spotify::send_command(crate::spotify::SpotifyCommand::Previous);
      },
      Action::SpotifyPlayPause => {
         crate::spotify::send_command(crate::spotify::SpotifyCommand::PlayPause);
      },
      Action::SpotifyNext => {
         crate::spotify::send_command(crate::spotify::SpotifyCommand::Next);
      },
      Action::ToggleGameActivity => {
         let st = crate::plugins::permissions_rpc_dev::toggle_game_activity();
         set_notice(if st.show_current_game {
            "Game activity sharing enabled."
         } else {
            "Game activity hidden from outbound presence."
         });
      },
      Action::ToggleSpotifyActivity => {
         let st = crate::plugins::permissions_rpc_dev::toggle_spotify_activity();
         set_notice(if st.show_spotify_activity {
            "Spotify activity sharing enabled."
         } else {
            "Spotify activity hidden from outbound presence."
         });
      },
      Action::SelectServerInfo(guild_id) => {
         crate::plugins::permissions_rpc_dev::select_server_info_guild(&guild_id);
      },
      Action::RefreshServerInfo => {
         crate::plugins::permissions_rpc_dev::refresh_server_info_from_store();
      },
      Action::OpenServerInfoUrl(url) => {
         if !crate::actions::open_url(&url) && crate::actions::validate_open_url(&url) {
            open_path_or_url(&url);
         }
      },
      Action::TestNotification => {
         super::popups::show(super::popups::Popup {
            title: "Phencord Notification Test".to_owned(),
            body: "This is how Phencord tells you about something.".to_owned(),
            ..super::popups::Popup::default()
         });
         set_notice("Displayed a test notification in the bottom right corner.");
      },
      Action::CopyDebugInfo => {
         let report = crate::diagnostics::support_debug_report(&cached_config(&paths));
         set_notice(if native_input::copy_text(&report) {
            "Copied Phencord debug info to the clipboard."
         } else {
            "Copying is not available on this platform."
         });
      },
      Action::CheckUpdates => dispatch_async::spawn_update_check(&paths),
      Action::InstallUpdate => dispatch_async::spawn_install_update(&paths),
      Action::UpdateDiscord => dispatch_async::spawn_update_discord(&paths),
      Action::UpdateDiscordAndPhencord => dispatch_async::spawn_update_combined(&paths),
      Action::SyncOnlineThemes => dispatch_async::spawn_sync_online_themes(&paths),
      Action::ExportSettings => dispatch_async::spawn_export_settings(&paths),
      Action::ImportSettings => dispatch_async::spawn_import_settings(&paths),
      _ => {},
   }
   if in_history {
      // The page is in the main window, not in the settings.
      crate::ui_tap::request_refresh();
      return;
   }
   crate::settings::notify_app(app);
   crate::settings::refresh_window(window);
}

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
fn wear(paths: &PhencordPaths, theme: Option<anyhow::Result<String>>) {
   let theme = match theme.transpose() {
      Ok(theme) => theme,
      Err(e) => {
         log::warn!("themes: {e:#}");
         set_notice(format!("This theme could not be put on: {e}"));
         native_input::schedule_ui_refresh();
         return;
      },
   };
   crate::holiday::withdraw();
   mutate_config_and_reload(|cfg| apply_wear_to_config(paths, cfg, theme));
   native_input::schedule_ui_refresh();
}
