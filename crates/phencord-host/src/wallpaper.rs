//! The wallpaper behind Discord: the one the theme brings, changed by the
//! user's settings, and what the surfaces above it have to know.

use std::sync::{
   Mutex,
   PoisonError,
   atomic::{
      AtomicBool,
      AtomicU32,
      Ordering,
   },
};

use phencord_common::{
   BackdropConfig,
   PhencordConfig,
   PhencordPaths,
   config::BackdropTweak,
   health::{
      self,
      HookState,
   },
};
use phencord_themes::ThemeEngine;

use crate::{
   native_input,
   theme_hook,
};

static EFFECTIVE_BG_ENABLED: AtomicBool = AtomicBool::new(false);
static EFFECTIVE_BG_OPACITY_BITS: AtomicU32 = AtomicU32::new(0x3F80_0000);
static BACKDROP_SYNC_LOCK: Mutex<()> = Mutex::new(());
/// Changed only by whoever holds `APPLY_LOCK`.
static WISH: Mutex<Option<Wish>> = Mutex::new(None);
/// One wallpaper goes up after the other, so that a picture that took long to
/// read never covers a newer one.
static APPLY_LOCK: Mutex<()> = Mutex::new(());

/// What the user wants to see behind Discord. The theme adds a wallpaper of its
/// own, which depends on the mode.
#[derive(Clone)]
struct Wish {
   paths:     PhencordPaths,
   backdrop:  BackdropConfig,
   has_theme: bool,
   /// The user's changes to the wallpaper of the theme that is on.
   tweak:     BackdropTweak,
   /// What went up for it last, `None` before the first time.
   last:      Option<BackdropConfig>,
}

/// Serializes backdrop drawn/config state into `ThemeEngine`, `theme_hook`, and
/// health status so concurrent config reloads and async backdrop callbacks
/// never publish stale transparency.
fn sync_theme_state(refresh_ui: bool) {
   {
      let _guard = BACKDROP_SYNC_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let enabled = EFFECTIVE_BG_ENABLED.load(Ordering::Acquire);
      let opacity = f32::from_bits(EFFECTIVE_BG_OPACITY_BITS.load(Ordering::Acquire));
      let drawn = phencord_backdrop::is_drawn();
      let active_transparent = enabled && drawn;
      ThemeEngine::global().set_backdrop_drawn(active_transparent);
      theme_hook::notify_config_changed(active_transparent);
      crate::theme_paint::backdrop::set_opacity(opacity);
      let (state, detail) = if enabled {
         (HookState::Active, format!("enabled (drawn={drawn})"))
      } else {
         (HookState::Skipped, "disabled in config".to_owned())
      };
      health::set_subsystem("backdrop", state, detail);
      crate::window_backdrop::sync(active_transparent);
      crate::ui_tap::sync_backdrop(active_transparent);
   }
   if refresh_ui {
      native_input::schedule_ui_refresh();
   }
}

/// Re-notifies `theme_hook` using the last merged config + live backdrop drawn
/// state so lightweight plugin setting edits do not clobber `--phencord-bg-*`
/// transparency.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn tell_theme_hook() {
   let _guard = BACKDROP_SYNC_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let enabled = EFFECTIVE_BG_ENABLED.load(Ordering::Acquire);
   theme_hook::notify_config_changed(enabled && phencord_backdrop::is_drawn());
}

pub(crate) fn on_drawn_changed(_drawn: bool) {
   sync_theme_state(true);
}

/// Shows the wallpaper that `config` asks for, or none.
pub(crate) fn apply_config(paths: &PhencordPaths, config: &PhencordConfig) {
   apply_config_with_motion(
      paths,
      config,
      phencord_backdrop::prefers_less_motion(),
      phencord_backdrop::apply,
   );
}

#[cfg(test)]
fn apply_config_with(
   paths: &PhencordPaths,
   config: &PhencordConfig,
   apply_backend: impl FnOnce(&PhencordPaths, &BackdropConfig) -> anyhow::Result<()>,
) {
   apply_config_with_motion(paths, config, false, apply_backend);
}

fn apply_config_with_motion(
   paths: &PhencordPaths,
   config: &PhencordConfig,
   less_motion: bool,
   apply_backend: impl FnOnce(&PhencordPaths, &BackdropConfig) -> anyhow::Result<()>,
) {
   let _one = APPLY_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   remember(paths, config);
   apply_for_active_mode_with(false, true, less_motion, apply_backend);
}

/// All of it at once, and before anybody looks at the mode. Whoever changes the
/// mode meanwhile finds the new wish and comes next.
fn remember(paths: &PhencordPaths, config: &PhencordConfig) {
   let theme = config.active_theme.as_ref();
   let tweak = theme
      .and_then(|theme| config.theme_backdrops.get(theme))
      .copied()
      .unwrap_or_default();
   let mut wish = WISH.lock().unwrap_or_else(PoisonError::into_inner);
   let last = wish.take().and_then(|before| before.last);
   *wish = Some(Wish {
      paths: paths.clone(),
      backdrop: config.backdrop.clone(),
      has_theme: theme.is_some(),
      tweak,
      last,
   });
}

/// Effective `lying_snow` toggle for the active theme (defaults to `true`) or
/// plain Discord without a theme.
pub(crate) fn effective_lying_snow(config: &PhencordConfig) -> bool {
   match config.active_theme.as_deref() {
      Some(theme) => {
         config
            .theme_backdrops
            .get(theme)
            .and_then(|tweak| tweak.lying_snow)
            .unwrap_or(true)
      },
      None => config.backdrop.lying_snow,
   }
}

/// The colors that Discord wears now, for our own window over it.
pub(crate) fn card_look() -> phencord_backdrop::toast::Look {
   let palette = theme_hook::live_palette();
   let plain = |[h, s, l, _]: theme_hook::Hsla| {
      let color = theme_hook::hsla_to_rgb_u32([h, s, l, 1.0]).unwrap_or_default();
      let [_, red, green, blue] = color.to_be_bytes();
      [red, green, blue]
   };
   phencord_backdrop::toast::Look {
      card:      plain(palette.modal_bg),
      strong:    plain(palette.text_strong),
      text:      plain(palette.text_primary),
      muted:     plain(palette.text_muted),
      accent:    plain(palette.accent),
      on_accent: plain(palette.on_accent),
   }
}

/// The wallpaper with its settings, also while it is hidden. `None` when there
/// is no picture.
pub(crate) fn shown() -> Option<BackdropConfig> {
   wish()?.last.filter(BackdropConfig::has_picture)
}

/// Re-evaluates `--phencord-bg-*` overrides for the active Dark/Light mode
/// after Discord switches appearance mode, applying changes only when the
/// merged backdrop config differs from the last applied one. Runs on Discord's
/// UI thread, which must not wait for another picture.
pub(crate) fn reapply_for_active_mode() {
   let Some(wish) = wish() else {
      return;
   };
   if crate::theme_fonts::sync(&wish.paths) {
      crate::ui_tap::request_theme_repaint();
   }
   if !wish.is_open(phencord_backdrop::prefers_less_motion()) {
      return;
   }
   let reapply = || {
      reapply_with(
         phencord_backdrop::prefers_less_motion(),
         phencord_backdrop::apply,
      );
   };
   if let Err(e) = std::thread::Builder::new()
      .name("phencord-wallpaper".to_owned())
      .spawn(reapply)
   {
      log::warn!("backdrop: {e}");
      reapply();
   }
}

fn wish() -> Option<Wish> {
   WISH.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn reapply_with(
   less_motion: bool,
   apply_backend: impl FnOnce(&PhencordPaths, &BackdropConfig) -> anyhow::Result<()>,
) {
   let _one = APPLY_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   apply_for_active_mode_with(true, false, less_motion, apply_backend);
}

fn apply_for_active_mode_with(
   refresh_ui: bool,
   force_apply: bool,
   less_motion: bool,
   apply_backend: impl FnOnce(&PhencordPaths, &BackdropConfig) -> anyhow::Result<()>,
) {
   let Some(wish) = wish() else {
      return;
   };
   let effective_bg = wish.merged(less_motion);
   // Without a wallpaper no snow falls, and what lies is there at once.
   let falling = effective_bg.snow
      && effective_bg.enabled
      && effective_bg.has_picture()
      && phencord_backdrop::supports_wallpaper();
   crate::lying_snow::sync_settings(effective_bg.lying_snow, falling);

   if !force_apply && wish.last.as_ref() == Some(&effective_bg) {
      return;
   }
   if let Some(wish) = &mut *WISH.lock().unwrap_or_else(PoisonError::into_inner) {
      wish.last = Some(effective_bg.clone());
   }

   {
      let _guard = BACKDROP_SYNC_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      EFFECTIVE_BG_ENABLED.store(effective_bg.enabled, Ordering::Release);
      EFFECTIVE_BG_OPACITY_BITS.store(effective_bg.surface_opacity.to_bits(), Ordering::Release);
   }
   match apply_backend(&wish.paths, &effective_bg) {
      Ok(()) => sync_theme_state(refresh_ui),
      Err(e) => {
         log::warn!("backdrop: apply failed: {e}");
         let _guard = BACKDROP_SYNC_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
         EFFECTIVE_BG_ENABLED.store(false, Ordering::Release);
         ThemeEngine::global().set_backdrop_drawn(false);
         theme_hook::notify_config_changed(false);
         health::set_subsystem("backdrop", HookState::Failed, e.to_string());
         crate::lying_snow::sync_settings(effective_bg.lying_snow, false);
      },
   }
}

impl Wish {
   /// Whether something else has to go up in the mode that is on now.
   fn is_open(&self, less_motion: bool) -> bool {
      self.last.as_ref() != Some(&self.merged(less_motion))
   }

   /// Merges active-mode `--phencord-bg-*` overrides with explicit
   /// `config.json` backdrop settings.
   fn merged(&self, less_motion: bool) -> BackdropConfig {
      let mut effective_bg = self.backdrop.clone();
      if self.has_theme {
         effective_bg.lying_snow = true;
      }
      if let Some(bg) = ThemeEngine::global().active_backdrop() {
         if effective_bg.image.is_none() {
            if let Some(ref img) = bg.image {
               let trimmed = img.trim();
               if !trimmed.is_empty() && self.paths.resolve_contained(trimmed).is_some() {
                  effective_bg.image = Some(trimmed.to_owned());
                  effective_bg.enabled = true;
               } else if !trimmed.is_empty() {
                  log::warn!(
                     "backdrop: ignored theme --phencord-bg-image outside Phencord root: {trimmed}"
                  );
               }
            }
         }
         if let Some(blur) = bg.blur {
            if effective_bg.blur == 0.0 {
               effective_bg.blur = blur;
            }
         }
         if let Some(dim) = bg.dim {
            effective_bg.dim = dim;
         }
         if let Some(op) = bg.opacity {
            effective_bg.surface_opacity = op;
         }
         if let Some(fit) = bg.fit {
            effective_bg.fit = fit;
         }
         if let Some(snow) = bg.snow {
            effective_bg.snow = snow && !less_motion;
         }
      }
      self.tweak.apply(&mut effective_bg);
      effective_bg
   }
}

#[cfg(test)]
mod tests {
   use std::fs;

   use phencord_common::config::{
      BackdropChange,
      BackdropFit,
   };
   use phencord_themes::ThemeMode;

   use super::*;

   struct WallpaperTestGuard {
      paths:  PhencordPaths,
      _theme: std::sync::MutexGuard<'static, ()>,
   }

   impl WallpaperTestGuard {
      fn acquire(label: &str) -> Self {
         let theme = crate::plugins::api::THEME_TEST_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
         let dir =
            std::env::temp_dir().join(format!("phencord-wallpaper-{label}-{}", std::process::id()));
         let _ = fs::remove_dir_all(&dir);
         let paths = PhencordPaths::from_root(dir);
         paths.ensure_dirs().unwrap();
         let eng = ThemeEngine::global();
         eng.set_active_mode(ThemeMode::Dark);
         let _ = eng.reload_from_config(&paths, &PhencordConfig::default());
         *WISH.lock().unwrap_or_else(PoisonError::into_inner) = None;
         EFFECTIVE_BG_ENABLED.store(false, Ordering::Release);
         Self {
            paths,
            _theme: theme,
         }
      }
   }

   impl Drop for WallpaperTestGuard {
      fn drop(&mut self) {
         let eng = ThemeEngine::global();
         eng.set_active_mode(ThemeMode::Dark);
         let _ = eng.reload_from_config(&self.paths, &PhencordConfig::default());
         *WISH.lock().unwrap_or_else(PoisonError::into_inner) = None;
         EFFECTIVE_BG_ENABLED.store(false, Ordering::Release);
         let _ = fs::remove_dir_all(&self.paths.root);
      }
   }

   #[test]
   fn wallpaper_applies_user_tweaks_over_theme_keeps_hidden_in_shown_and_hides_missing() {
      let env = WallpaperTestGuard::acquire("merge");

      // Theme with its own wallpaper settings.
      fs::write(
         env.paths.themes_dir.join("sea.theme.css"),
         ":root {\n  --phencord-bg-image: \"backgrounds/sea.png\";\n  --phencord-bg-dim: 0.2;\n  \
          --phencord-bg-opacity: 0.72;\n  --phencord-bg-blur: 4;\n  --phencord-bg-fit: \"cover\";\n}\n",
      )
      .unwrap();
      fs::write(
         env.paths.themes_dir.join("plain.theme.css"),
         ":root { --accent: #55aaff; }\n",
      )
      .unwrap();
      fs::write(
         env.paths.themes_dir.join("escape.theme.css"),
         ":root { --phencord-bg-image: \"../outside.png\"; }\n",
      )
      .unwrap();

      let mut cfg = PhencordConfig {
         active_theme: Some("sea.theme.css".to_owned()),
         ..PhencordConfig::default()
      };
      ThemeEngine::global()
         .reload_from_config(&env.paths, &cfg)
         .unwrap();

      // 1. Without tweaks, theme values win and `shown()` returns them.
      let mut applied = None;
      apply_config_with(&env.paths, &cfg, |_, bg| {
         applied = Some(bg.clone());
         Ok(())
      });
      let bg = applied.take().unwrap();
      assert!(bg.enabled);
      assert_eq!(bg.image.as_deref(), Some("backgrounds/sea.png"));
      assert_eq!(bg.dim, 0.2);
      assert_eq!(bg.surface_opacity, 0.72);
      assert_eq!(bg.blur, 4.0);
      assert_eq!(bg.fit, BackdropFit::Cover);
      assert_eq!(shown(), Some(bg));

      // 2. User tweaks override theme values on top of the theme wallpaper.
      cfg.change_backdrop(BackdropChange::Dim(0.55));
      cfg.change_backdrop(BackdropChange::SurfaceOpacity(0.86));
      cfg.change_backdrop(BackdropChange::Blur(12.0));
      cfg.change_backdrop(BackdropChange::Fit(BackdropFit::Contain));
      apply_config_with(&env.paths, &cfg, |_, bg| {
         applied = Some(bg.clone());
         Ok(())
      });
      let tweaked = applied.take().unwrap();
      assert!(tweaked.enabled);
      assert_eq!(tweaked.image.as_deref(), Some("backgrounds/sea.png"));
      assert_eq!(tweaked.dim, 0.55);
      assert_eq!(tweaked.surface_opacity, 0.86);
      assert_eq!(tweaked.blur, 12.0);
      assert_eq!(tweaked.fit, BackdropFit::Contain);
      assert_eq!(shown(), Some(tweaked));

      // 3. Hiding the wallpaper disables `enabled` while `shown()` STILL
      //    returns the wallpaper (with `enabled == false`) so controls remain.
      cfg.change_backdrop(BackdropChange::Shown(false));
      apply_config_with(&env.paths, &cfg, |_, bg| {
         applied = Some(bg.clone());
         Ok(())
      });
      let hidden = applied.take().unwrap();
      assert!(!hidden.enabled);
      assert!(!EFFECTIVE_BG_ENABLED.load(Ordering::Acquire));
      assert_eq!(hidden.image.as_deref(), Some("backgrounds/sea.png"));
      assert_eq!(shown(), Some(hidden));

      // 4. Theme without a picture makes `shown()` return `None`.
      cfg.active_theme = Some("plain.theme.css".to_owned());
      ThemeEngine::global()
         .reload_from_config(&env.paths, &cfg)
         .unwrap();
      apply_config_with(&env.paths, &cfg, |_, bg| {
         applied = Some(bg.clone());
         Ok(())
      });
      assert_eq!(applied.take().unwrap().image, None);
      assert_eq!(shown(), None);

      // 5. Theme with an image path escaping Phencord root is ignored.
      cfg.active_theme = Some("escape.theme.css".to_owned());
      ThemeEngine::global()
         .reload_from_config(&env.paths, &cfg)
         .unwrap();
      apply_config_with(&env.paths, &cfg, |_, bg| {
         applied = Some(bg.clone());
         Ok(())
      });
      assert_eq!(applied.take().unwrap().image, None);
      assert_eq!(shown(), None);
   }

   #[test]
   fn reduce_motion_disables_theme_snow_unless_user_enables_it_explicitly() {
      let env = WallpaperTestGuard::acquire("less-motion");
      fs::write(
         env.paths.themes_dir.join("snowy.theme.css"),
         ":root {\n  --phencord-bg-image: \"backgrounds/snowy.png\";\n  --phencord-bg-snow: 1;\n}\n",
      )
      .unwrap();

      let mut cfg = PhencordConfig {
         active_theme: Some("snowy.theme.css".to_owned()),
         ..PhencordConfig::default()
      };
      ThemeEngine::global()
         .reload_from_config(&env.paths, &cfg)
         .unwrap();

      let apply = |cfg: &PhencordConfig, less_motion: bool| {
         let mut got = None;
         apply_config_with_motion(&env.paths, cfg, less_motion, |_, bg| {
            got = Some(bg.clone());
            Ok(())
         });
         got.unwrap()
      };

      assert!(apply(&cfg, false).snow, "snow enabled normally");
      assert!(!apply(&cfg, true).snow, "reduce motion disables theme snow");

      // Explicit user switch overrides both ways.
      cfg.change_backdrop(BackdropChange::Snow(true));
      assert!(
         apply(&cfg, true).snow,
         "explicit Snow(true) overrides reduce motion"
      );
      cfg.change_backdrop(BackdropChange::Snow(false));
      assert!(
         !apply(&cfg, false).snow,
         "explicit Snow(false) turns off theme snow"
      );
   }

   #[test]
   fn a_wallpaper_of_the_user_can_be_switched_with_a_color_theme_on() {
      let env = WallpaperTestGuard::acquire("switch");
      fs::write(
         env.paths.themes_dir.join("plain.theme.css"),
         ":root { --accent: #55aaff; }\n",
      )
      .unwrap();
      let mut cfg = PhencordConfig {
         active_theme: Some("plain.theme.css".to_owned()),
         ..PhencordConfig::default()
      };
      cfg.backdrop.image = Some("backgrounds/mine.png".to_owned());
      cfg.backdrop.enabled = false;
      ThemeEngine::global()
         .reload_from_config(&env.paths, &cfg)
         .unwrap();
      let is_on = |cfg: &PhencordConfig| {
         let mut got = None;
         apply_config_with(&env.paths, cfg, |_, bg| {
            got = Some(bg.enabled);
            Ok(())
         });
         got.unwrap()
      };
      assert!(!is_on(&cfg));
      for shown in [true, false, true] {
         cfg.change_backdrop(BackdropChange::Shown(shown));
         assert_eq!(is_on(&cfg), shown);
      }
      cfg.backdrop.image = None;
      assert!(!is_on(&cfg), "there is nothing to show");
   }

   #[test]
   fn lying_snow_knows_whether_there_is_a_wallpaper_for_snow_to_fall_on() {
      let env = WallpaperTestGuard::acquire("falling");
      fs::write(
         env.paths.themes_dir.join("snowy.theme.css"),
         ":root {\n  --phencord-bg-image: \"backgrounds/snowy.png\";\n  --phencord-bg-snow: 1;\n}\n",
      )
      .unwrap();
      let mut cfg = PhencordConfig {
         active_theme: Some("snowy.theme.css".to_owned()),
         ..PhencordConfig::default()
      };
      ThemeEngine::global()
         .reload_from_config(&env.paths, &cfg)
         .unwrap();
      apply_config_with(&env.paths, &cfg, |_, _| Ok(()));
      assert_eq!(
         crate::lying_snow::is_falling(),
         phencord_backdrop::supports_wallpaper()
      );
      apply_config_with(&env.paths, &cfg, |_, _| anyhow::bail!("no such picture"));
      assert!(!crate::lying_snow::is_falling());
      cfg.change_backdrop(BackdropChange::Shown(false));
      apply_config_with(&env.paths, &cfg, |_, _| Ok(()));
      assert!(!crate::lying_snow::is_falling());
   }

   /// Puts a theme on that has one picture for each mode.
   fn wear_two_pictures(env: &WallpaperTestGuard) -> PhencordConfig {
      fs::write(
         env.paths.themes_dir.join("two.theme.css"),
         ".theme-dark { --phencord-bg-image: \"backgrounds/dark.png\"; }\n.theme-light { \
          --phencord-bg-image: \"backgrounds/light.png\"; }\n",
      )
      .unwrap();
      let cfg = PhencordConfig {
         active_theme: Some("two.theme.css".to_owned()),
         ..PhencordConfig::default()
      };
      ThemeEngine::global()
         .reload_from_config(&env.paths, &cfg)
         .unwrap();
      cfg
   }

   #[test]
   fn a_change_of_the_mode_before_the_first_wallpaper_is_up_is_not_lost() {
      let env = WallpaperTestGuard::acquire("first");
      let cfg = wear_two_pictures(&env);
      let is_open = || wish().is_some_and(|wish| wish.is_open(false));
      assert!(!is_open(), "nobody has asked for anything yet");
      // The wish is known from the first moment on, whatever the mode is then.
      remember(&env.paths, &cfg);
      assert!(is_open());
      ThemeEngine::global().set_active_mode(ThemeMode::Light);
      assert!(is_open());
      let mut up = None;
      reapply_with(false, |_, bg| {
         up.clone_from(&bg.image);
         Ok(())
      });
      assert_eq!(up.as_deref(), Some("backgrounds/light.png"));
      assert!(!is_open());

      // New settings do not forget what is up, and are open until they are.
      let mut other = cfg.clone();
      other.change_backdrop(BackdropChange::Dim(0.1));
      remember(&env.paths, &other);
      assert_eq!(
         shown().and_then(|bg| bg.image).as_deref(),
         Some("backgrounds/light.png")
      );
      assert!(is_open());
   }

   #[test]
   fn a_picture_that_takes_long_does_not_cover_the_one_for_the_new_mode() {
      let env = WallpaperTestGuard::acquire("order");
      let cfg = wear_two_pictures(&env);
      let hung = Mutex::new(Vec::new());
      let hang = |bg: &BackdropConfig| hung.lock().unwrap().push(bg.image.clone().unwrap());
      std::thread::scope(|threads| {
         apply_config_with(&env.paths, &cfg, |_, bg| {
            // Discord turns light while the dark picture is still being read.
            ThemeEngine::global().set_active_mode(ThemeMode::Light);
            threads.spawn(|| {
               reapply_with(false, |_, bg| {
                  hang(bg);
                  Ok(())
               });
            });
            std::thread::sleep(std::time::Duration::from_millis(60));
            hang(bg);
            Ok(())
         });
      });
      assert_eq!(hung.into_inner().unwrap(), [
         "backgrounds/dark.png",
         "backgrounds/light.png"
      ]);
   }

   #[test]
   fn card_look_reads_live_palette_and_falls_back_to_defaults() {
      let _env = WallpaperTestGuard::acquire("card-look");
      let look = card_look();
      let pal = theme_hook::live_palette();
      let expected = |hsla: theme_hook::Hsla| {
         let rgb = theme_hook::hsla_to_rgb_u32([hsla[0], hsla[1], hsla[2], 1.0]).unwrap();
         let [_, r, g, b] = rgb.to_be_bytes();
         [r, g, b]
      };
      assert_eq!(look.card, expected(pal.modal_bg));
      assert_eq!(look.strong, expected(pal.text_strong));
      assert_eq!(look.text, expected(pal.text_primary));
      assert_eq!(look.muted, expected(pal.text_muted));
      assert_eq!(look.accent, expected(pal.accent));
      assert_eq!(look.on_accent, expected(pal.on_accent));
   }
}
