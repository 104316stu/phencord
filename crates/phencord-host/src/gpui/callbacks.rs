//! FFI vtables and C-ABI widget callbacks (`switch`, `button`, `select`,
//! `mouse_down`).

use std::{
   ffi::c_void,
   panic::AssertUnwindSafe,
   sync::PoisonError,
};

use phencord_common::{
   PhencordPaths,
   config::{
      BackdropChange,
      BackdropFit,
   },
};
use phencord_updater::UpdateChannel;

use super::{
   actions::{
      Action,
      lookup_action,
   },
   cache::{
      coerce_plugin_setting_value,
      commit_theme_param,
      mutate_config_and_reload,
      mutate_config_save_only,
   },
   chat_modal::{
      self,
      Control,
   },
   dispatch::dispatch_action,
   dispatch_async::spawn_update_check,
   raw_div::{
      RcFnVtbl,
      SharedString,
      shared_string_to_str,
   },
   state::{
      PLUGIN_FILTER,
      PLUGIN_TAG_FILTER,
      PluginFilter,
      close_modal,
      set_notice,
   },
   symbols::SYMBOLS,
};
use crate::native_input;

pub(super) static SWITCH_FN_VTBL: RcFnVtbl = RcFnVtbl::for_u64(switch_callback as *const c_void);
pub(super) static BUTTON_FN_VTBL: RcFnVtbl = RcFnVtbl::for_u64(button_callback as *const c_void);
pub(super) static SELECT_FN_VTBL: RcFnVtbl = RcFnVtbl::for_u64(select_callback as *const c_void);
pub(super) static BACKDROP_MD_VTBL: RcFnVtbl =
   RcFnVtbl::sized(backdrop_mouse_down as *const c_void, 0, 1);
// `size = 0` is mandatory for `Vec<Box<dyn Fn(...)>>` listeners: Discord's
// `Box::drop` skips `__rust_dealloc` when `vtable.size == 0`, preventing a
// cross-allocator/double-free SIGABRT on our pinned `box_ptr_for_action`
// pointers at end-of-frame.
pub(super) static ACTION_MD_VTBL: RcFnVtbl =
   RcFnVtbl::sized(action_mouse_down as *const c_void, 0, 1);

pub(super) static RIGHT_MD_VTBL: RcFnVtbl =
   RcFnVtbl::sized(right_mouse_down as *const c_void, 0, 1);
pub(super) static LEFT_MD_VTBL: RcFnVtbl = RcFnVtbl::sized(left_mouse_down as *const c_void, 0, 1);

/// Gives `run` the control behind `self_ptr` when it is in a window over the
/// chat. Those are no part of the settings window, which is not drawn again.
///
/// # Safety
/// `self_ptr` must be null or point to the id of an action.
unsafe fn in_chat(self_ptr: *const u64, run: impl FnOnce(Control)) -> bool {
   if self_ptr.is_null() {
      return false;
   }
   // SAFETY: forwarded contract.
   let id = unsafe { *self_ptr };
   std::panic::catch_unwind(AssertUnwindSafe(|| {
      let Some(Action::Chat(control)) = lookup_action(id) else {
         return false;
      };
      run(control);
      true
   }))
   .unwrap_or(true)
}

unsafe extern "C" fn switch_callback(
   self_ptr: *const u64,
   checked: u8,
   window: *mut c_void,
   app: *mut c_void,
) {
   // SAFETY: `self_ptr` is the pinned action id of the switch.
   if unsafe {
      in_chat(self_ptr, |switch| {
         chat_modal::switched(switch, checked != 0)
      })
   } {
      return;
   }
   if self_ptr.is_null() {
      return;
   }
   let _ = std::panic::catch_unwind(|| {
      let id = unsafe { *self_ptr };
      let on = checked != 0;
      let Some(action) = lookup_action(id) else {
         return;
      };
      native_input::blur();
      match action {
         Action::ToggleCustomCss => {
            mutate_config_and_reload(|cfg| cfg.custom_css_enabled = on);
         },
         Action::ToggleBackdrop => {
            mutate_config_and_reload(|cfg| cfg.change_backdrop(BackdropChange::Shown(on)));
         },
         Action::ToggleSnow => {
            mutate_config_and_reload(|cfg| cfg.change_backdrop(BackdropChange::Snow(on)));
         },
         Action::ToggleLyingSnow => {
            mutate_config_and_reload(|cfg| cfg.change_backdrop(BackdropChange::LyingSnow(on)));
         },
         Action::ToggleStartupTimings => {
            mutate_config_and_reload(|cfg| cfg.show_startup_timings = on);
         },
         Action::ToggleSafeMode => {
            mutate_config_and_reload(|cfg| cfg.safe_mode = on);
         },
         Action::ToggleAutoUpdate => {
            mutate_config_and_reload(|cfg| cfg.updates.auto_check = on);
         },
         Action::ToggleNotifyOnUpdate => {
            mutate_config_and_reload(|cfg| cfg.updates.notify_on_update = on);
         },
         Action::ToggleFakeNitro => {
            mutate_config_and_reload(|cfg| cfg.fake_nitro.enabled = on);
         },
         Action::ToggleFakeNitroEmoji => {
            mutate_config_and_reload(|cfg| cfg.fake_nitro.enable_emoji_bypass = on);
         },
         Action::ToggleFakeNitroTransformEmojis => {
            mutate_config_and_reload(|cfg| cfg.fake_nitro.transform_emojis = on);
         },
         Action::ToggleFakeNitroSticker => {
            mutate_config_and_reload(|cfg| cfg.fake_nitro.enable_sticker_bypass = on);
         },
         Action::ToggleFakeNitroTransformStickers => {
            mutate_config_and_reload(|cfg| cfg.fake_nitro.transform_stickers = on);
         },
         Action::ToggleFakeNitroCompound => {
            mutate_config_and_reload(|cfg| cfg.fake_nitro.transform_compound_sentence = on);
         },
         Action::ToggleFakeNitroStream => {
            mutate_config_and_reload(|cfg| cfg.fake_nitro.enable_stream_quality_bypass = on);
         },
         Action::ToggleFakeNitroThemes => {
            mutate_config_and_reload(|cfg| cfg.fake_nitro.enable_client_themes = on);
         },
         Action::ToggleFakeNitroHyperlinks => {
            mutate_config_and_reload(|cfg| cfg.fake_nitro.use_hyperlinks = on);
         },
         Action::ToggleFakeNitroDisableEmbedCheck => {
            mutate_config_and_reload(|cfg| cfg.fake_nitro.disable_embed_permission_check = on);
         },
         Action::TogglePlugin(plugin_id) => {
            if crate::wasm_bridge::find_wasm_plugin(&plugin_id).is_some() {
               if let Some((cfg_gen, cfg)) = mutate_config_save_only(false, |cfg| {
                  cfg.plugins.insert(plugin_id.clone(), on);
               }) {
                  crate::wasm_bridge::enqueue_sync_config(cfg_gen, cfg);
               }
            } else {
               mutate_config_and_reload(|cfg| {
                  cfg.plugins.insert(plugin_id.clone(), on);
               });
            }
         },
         Action::TogglePluginSettingBool(plugin_id, key) => {
            if crate::wasm_bridge::find_wasm_plugin(&plugin_id).is_some() {
               if let Some((cfg_gen, cfg)) = mutate_config_save_only(false, |cfg| {
                  cfg.set_plugin_setting(&plugin_id, &key, serde_json::Value::Bool(on));
               }) {
                  crate::wasm_bridge::enqueue_sync_config(cfg_gen, cfg);
               }
            } else {
               mutate_config_and_reload(|cfg| {
                  cfg.set_plugin_setting(&plugin_id, &key, serde_json::Value::Bool(on));
               });
            }
         },
         Action::ToggleThemeParamBool(theme_file, param_name) => {
            mutate_config_and_reload(|cfg| {
               cfg.set_theme_param(
                  &theme_file,
                  &param_name,
                  if on { "1" } else { "0" }.to_owned(),
               );
            });
         },
         _ => {},
      }
   });
   crate::settings::notify_app(app);
   crate::settings::refresh_window(window);
}

unsafe extern "C" fn backdrop_mouse_down(
   _self_ptr: *const c_void,
   _event: *const c_void,
   phase: u8,
   hitbox: *const c_void,
   window: *mut c_void,
   app: *mut c_void,
) {
   if phase == 0 || hitbox.is_null() || window.is_null() {
      return;
   }
   let _ = std::panic::catch_unwind(|| {
      let Some(sym) = SYMBOLS.get() else {
         return;
      };
      let Some(is_hovered) = sym.hitbox_is_hovered else {
         return;
      };
      if unsafe { is_hovered(hitbox, window) } == 0 {
         return;
      }
      close_modal();
      crate::settings::notify_app(app);
      crate::settings::refresh_window(window);
   });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MouseDownDecision {
   Ignore,
   Dispatch,
   BlurOutside,
}

pub(super) fn is_action_input_focused(action: &Action) -> bool {
   match action {
      Action::FocusInput(field) => native_input::is_focused(*field),
      Action::FocusPluginSettingText(pid, key) => native_input::is_plugin_setting_focused(pid, key),
      Action::FocusThemeParamText(file, param) => native_input::is_theme_param_focused(file, param),
      _ => false,
   }
}

pub(super) fn decide_mouse_down(
   phase: u8,
   hovered: bool,
   this_input_focused: bool,
) -> MouseDownDecision {
   if phase == 0 {
      if !hovered && this_input_focused {
         MouseDownDecision::BlurOutside
      } else {
         MouseDownDecision::Ignore
      }
   } else if hovered {
      MouseDownDecision::Dispatch
   } else {
      MouseDownDecision::Ignore
   }
}

unsafe extern "C" fn action_mouse_down(
   self_ptr: *const u64,
   _event: *const c_void,
   phase: u8,
   hitbox: *const c_void,
   window: *mut c_void,
   app: *mut c_void,
) {
   // SAFETY: forwards the arguments of this call.
   unsafe { run_mouse_down(self_ptr, phase, hitbox, window, app) };
}

/// Runs the action whose id is at `self_ptr` while the mouse is over `hitbox`.
///
/// # Safety
/// The pointers must be null or the ones Discord passed to a mouse listener.
pub(super) unsafe fn run_action(
   self_ptr: *const u64,
   hitbox: *const c_void,
   window: *mut c_void,
   app: *mut c_void,
) {
   // SAFETY: forwards the arguments of this call. As in the capture phase of a
   // press, which counts.
   unsafe { run_mouse_down(self_ptr, 1, hitbox, window, app) };
}

/// [`run_action`], or takes the focus from the text field of the action if the
/// press is elsewhere.
///
/// # Safety
/// As for [`run_action`].
unsafe fn run_mouse_down(
   self_ptr: *const u64,
   phase: u8,
   hitbox: *const c_void,
   window: *mut c_void,
   app: *mut c_void,
) {
   if self_ptr.is_null() || hitbox.is_null() || window.is_null() {
      return;
   }
   let _ = std::panic::catch_unwind(|| {
      let Some(sym) = SYMBOLS.get() else {
         return;
      };
      let Some(is_hovered) = sym.hitbox_is_hovered else {
         return;
      };
      let hovered = unsafe { is_hovered(hitbox, window) } != 0;
      if phase == 0 && (hovered || !native_input::has_any_focus()) {
         return;
      }
      let id = unsafe { *self_ptr };
      let Some(action) = lookup_action(id) else {
         return;
      };
      match decide_mouse_down(phase, hovered, is_action_input_focused(&action)) {
         MouseDownDecision::Ignore => {},
         MouseDownDecision::BlurOutside => {
            native_input::blur();
            crate::settings::notify_app(app);
            crate::settings::refresh_window(window);
         },
         MouseDownDecision::Dispatch => {
            if action == Action::HistoryPictureMenu {
               // SAFETY: `hitbox` is a live `gpui::Hitbox`, which is larger.
               let numbers = unsafe { hitbox.cast::<[f32; 10]>().read_unaligned() };
               super::page_history::open_menu(&numbers);
            }
            dispatch_action(action, window, app);
         },
      }
   });
}

/// [`action_mouse_down`] for the right button only.
unsafe extern "C" fn right_mouse_down(
   self_ptr: *const u64,
   event: *const c_void,
   phase: u8,
   hitbox: *const c_void,
   window: *mut c_void,
   app: *mut c_void,
) {
   // SAFETY: Discord passes the live `MouseDownEvent`, or null.
   if unsafe { crate::ui_tap::is_right_button(event) } {
      // SAFETY: forwards the arguments of this call.
      unsafe { action_mouse_down(self_ptr, event, phase, hitbox, window, app) };
   }
}

/// [`action_mouse_down`] for every other button.
unsafe extern "C" fn left_mouse_down(
   self_ptr: *const u64,
   event: *const c_void,
   phase: u8,
   hitbox: *const c_void,
   window: *mut c_void,
   app: *mut c_void,
) {
   // SAFETY: Discord passes the live `MouseDownEvent`, or null.
   if !unsafe { crate::ui_tap::is_right_button(event) } {
      // SAFETY: forwards the arguments of this call.
      unsafe { action_mouse_down(self_ptr, event, phase, hitbox, window, app) };
   }
}

unsafe extern "C" fn select_callback(
   self_ptr: *const u64,
   value: *const SharedString,
   window: *mut c_void,
   app: *mut c_void,
) {
   let chosen = |list| {
      // SAFETY: Discord passes the live value of the chosen option.
      if let Some(value) = unsafe { shared_string_to_str(value) } {
         chat_modal::selected(list, value);
      }
   };
   // SAFETY: `self_ptr` is the pinned action id of the list.
   if unsafe { in_chat(self_ptr, chosen) } {
      return;
   }
   if self_ptr.is_null() {
      return;
   }
   let _ = std::panic::catch_unwind(|| {
      let id = unsafe { *self_ptr };
      let Some(action) = lookup_action(id) else {
         return;
      };
      let Some(val) = (unsafe { shared_string_to_str(value) }) else {
         return;
      };
      native_input::blur();
      match action {
         Action::SelectPluginFilter => {
            let next = match val {
               "working" => PluginFilter::Working,
               "not_working" => PluginFilter::NotWorking,
               "enabled" => PluginFilter::Enabled,
               "disabled" => PluginFilter::Disabled,
               _ => PluginFilter::All,
            };
            *PLUGIN_FILTER.lock().unwrap_or_else(PoisonError::into_inner) = next;
         },
         Action::SelectPluginTag => {
            *PLUGIN_TAG_FILTER
               .lock()
               .unwrap_or_else(PoisonError::into_inner) = val.to_owned();
         },
         Action::SelectPluginSetting(plugin_id, key) => {
            let Some(json_val) = coerce_plugin_setting_value(&plugin_id, &key, val) else {
               return;
            };
            if crate::wasm_bridge::find_wasm_plugin(&plugin_id).is_some() {
               if let Some((cfg_gen, cfg)) = mutate_config_save_only(false, |cfg| {
                  cfg.set_plugin_setting(&plugin_id, &key, json_val);
               }) {
                  crate::wasm_bridge::enqueue_sync_config(cfg_gen, cfg);
               }
            } else {
               mutate_config_and_reload(|cfg| {
                  cfg.set_plugin_setting(&plugin_id, &key, json_val);
               });
            }
         },
         Action::SelectThemeParam(theme_file, param_name) => {
            commit_theme_param(&theme_file, &param_name, val);
         },
         Action::SelectFakeNitroEmojiSize => {
            if let Ok(sz) = val.parse::<u32>() {
               mutate_config_and_reload(|cfg| cfg.fake_nitro.emoji_size = sz);
            }
         },
         Action::SelectFakeNitroStickerSize => {
            if let Ok(sz) = val.parse::<u32>() {
               mutate_config_and_reload(|cfg| cfg.fake_nitro.sticker_size = sz);
            }
         },
         Action::SelectWallpaperBlur => {
            if let Ok(px) = val.parse::<u16>() {
               let blur = BackdropChange::Blur(f32::from(px));
               mutate_config_and_reload(|cfg| cfg.change_backdrop(blur));
            }
         },
         Action::SelectWallpaperDim => {
            if let Ok(pct) = val.parse::<u16>() {
               let dim = BackdropChange::Dim(f32::from(pct) / 100.0);
               mutate_config_and_reload(|cfg| cfg.change_backdrop(dim));
            }
         },
         Action::SelectWallpaperOpacity => {
            if let Ok(pct) = val.parse::<u16>() {
               let opacity = BackdropChange::SurfaceOpacity(f32::from(pct) / 100.0);
               mutate_config_and_reload(|cfg| cfg.change_backdrop(opacity));
            }
         },
         Action::SelectWallpaperFit => {
            let fit = match val {
               "contain" => BackdropFit::Contain,
               "stretch" => BackdropFit::Stretch,
               _ => BackdropFit::Cover,
            };
            mutate_config_and_reload(|cfg| cfg.change_backdrop(BackdropChange::Fit(fit)));
         },
         Action::SelectCheckEvery => {
            if let Ok(hours) = val.parse::<u32>() {
               let hours = phencord_common::config::UpdateConfig::clamp_check_every_hours(hours);
               mutate_config_and_reload(|cfg| cfg.updates.check_every_hours = hours);
            }
         },
         Action::SelectUpdateChannel => {
            let ch = UpdateChannel::parse(val);
            crate::self_update::note_ui_channel_switch(ch);
            mutate_config_and_reload(|cfg| {
               cfg.updates.channel = ch.as_str().to_owned();
               cfg.updates.dismissed_version = None;
            });
            if let Ok(paths) = PhencordPaths::resolve() {
               spawn_update_check(&paths);
            } else {
               set_notice(format!("Release channel switched to {}.", ch.label()));
            }
         },
         _ => {},
      }
   });
   crate::settings::notify_app(app);
   crate::settings::refresh_window(window);
}

unsafe extern "C" fn button_callback(
   self_ptr: *const u64,
   _event: *const c_void,
   window: *mut c_void,
   app: *mut c_void,
) {
   if self_ptr.is_null() {
      return;
   }
   let _ = std::panic::catch_unwind(|| {
      let id = unsafe { *self_ptr };
      let Some(action) = lookup_action(id) else {
         return;
      };
      dispatch_action(action, window, app);
   });
}
