//! Action registry (pinned `RcBox<u64>`, deduplicated per `Action` -> zero
//! leak).

use std::{
   collections::HashMap,
   sync::{
      LazyLock,
      Mutex,
      PoisonError,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
};

use super::{
   chat_modal::Control,
   raw_div::RcInner,
};
use crate::native_input::InputField;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Action {
   Noop,
   /// In a window of a plugin over the chat.
   Chat(Control),
   HistoryMore,
   HistoryEveryone,
   HistoryOpen,
   HistoryTab(u8),
   HistoryProfile(u64),
   HistoryPicture(String),
   HistoryClosePicture,
   HistoryZoomPicture,
   HistoryPictureMenu,
   HistoryCopyImage(String),
   HistorySaveImage(String),
   HistoryClearSearch,
   /// Shows all of a bio, or only its start.
   HistoryBioMore(u64),
   /// Shows a bio as its owner sees it, or what changed.
   HistoryBioFormat(u64),
   HistoryLink(String),
   HistoryCopy(String),
   // Switches
   ToggleCustomCss,
   ToggleBackdrop,
   ToggleSnow,
   ToggleLyingSnow,
   ToggleStartupTimings,
   ToggleSafeMode,
   ToggleAutoUpdate,
   ToggleNotifyOnUpdate,
   ToggleFakeNitro,
   ToggleFakeNitroEmoji,
   ToggleFakeNitroTransformEmojis,
   ToggleFakeNitroSticker,
   ToggleFakeNitroTransformStickers,
   ToggleFakeNitroCompound,
   ToggleFakeNitroStream,
   ToggleFakeNitroThemes,
   ToggleFakeNitroHyperlinks,
   ToggleFakeNitroDisableEmbedCheck,
   TogglePlugin(String),
   TogglePluginSettingBool(String, String),
   /// Takes the theme off and hides the wallpaper.
   WearDefault,
   /// Puts a theme on, or takes it off when it is the one that is on.
   WearTheme(String),
   /// Makes a theme of a picture in the backgrounds folder and puts it on.
   WearPicture(String),
   /// The same with a picture from anywhere.
   AddPicture,
   ToggleThemeParamBool(String, String),
   // Navigation / filters / selects / native inputs / plugin modal
   SetThemesSubTab(u8),
   OpenFakeNitroSettings,
   OpenPluginInfo(String),
   OpenThemeInfo(String),
   ClosePluginModal,
   ToggleFavoritePlugin(String),
   PluginWebsite,
   PluginSource,
   OpenExternalUrl(&'static str),
   DismissNotice,
   ToggleSelect(u8),
   FocusInput(InputField),
   FocusPluginSettingText(String, String),
   FocusThemeParamText(String, String),
   SelectPluginFilter,
   SelectPluginTag,
   SelectPluginSetting(String, String),
   SelectThemeParam(String, String),
   SelectFakeNitroEmojiSize,
   SelectFakeNitroStickerSize,
   SelectWallpaperBlur,
   SelectWallpaperDim,
   SelectWallpaperOpacity,
   SelectWallpaperFit,
   SelectUpdateChannel,
   SetUpdateChannel(u8),
   SelectCheckEvery,
   SetCheckEvery(u32),
   SetFakeNitroEmojiSize(u32),
   SetFakeNitroStickerSize(u32),
   ResetFakeNitroDefaults,
   ResetPluginSettings(String),
   ResetWasmPlugin(String),
   ResetThemeParams(String),
   // Native Wallpaper controls
   ChooseWallpaperImage,
   SetWallpaperBlur(u16),
   SetWallpaperDim(u16),
   SetWallpaperOpacity(u16),
   SetWallpaperFit(u8),
   // Quick Actions & buttons
   EditQuickCss,
   OpenSettingsDir,
   OpenThemesDir,
   OpenPluginsDir,
   OpenBackgroundsDir,
   OpenLogFile,
   RelaunchDiscord,
   ReloadAll,
   TestNotification,
   CopyDebugInfo,
   CheckUpdates,
   InstallUpdate,
   UpdateDiscord,
   UpdateDiscordAndPhencord,
   SyncOnlineThemes,
   ExportSettings,
   ImportSettings,
   SpotifyPrev,
   SpotifyPlayPause,
   SpotifyNext,
   ToggleGameActivity,
   ToggleSpotifyActivity,
   SelectServerInfo(String),
   RefreshServerInfo,
   OpenServerInfoUrl(String),
}

struct ActionTable {
   by_action: HashMap<Action, (u64, usize, usize)>,
   by_id:     HashMap<u64, Action>,
}

static NEXT_ACTION_ID: AtomicU64 = AtomicU64::new(1);
static ACTIONS: LazyLock<Mutex<ActionTable>> = LazyLock::new(|| {
   Mutex::new(ActionTable {
      by_action: HashMap::new(),
      by_id:     HashMap::new(),
   })
});

fn ensure_action_entry(action: Action) -> (usize, usize) {
   let mut table = ACTIONS.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(&(_, rc_addr, box_addr)) = table.by_action.get(&action) {
      return (rc_addr, box_addr);
   }
   let id = NEXT_ACTION_ID.fetch_add(1, Ordering::Relaxed);
   let rc_ptr = Box::into_raw(Box::new(RcInner {
      strong:    usize::MAX / 4,
      weak:      usize::MAX / 4,
      action_id: id,
   }));
   let box_ptr = Box::into_raw(Box::new(id));
   table
      .by_action
      .insert(action.clone(), (id, rc_ptr as usize, box_ptr as usize));
   table.by_id.insert(id, action);
   (rc_ptr as usize, box_ptr as usize)
}

pub(super) fn rc_for_action(action: Action) -> *mut RcInner {
   ensure_action_entry(action).0 as *mut RcInner
}

pub(super) fn box_ptr_for_action(action: Action) -> *const u64 {
   ensure_action_entry(action).1 as *const u64
}

pub(super) fn lookup_action(id: u64) -> Option<Action> {
   ACTIONS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .by_id
      .get(&id)
      .cloned()
}

#[cfg(test)]
pub(super) fn register_action_id_for_tests(action: Action) -> u64 {
   let _ = ensure_action_entry(action.clone());
   ACTIONS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .by_action
      .get(&action)
      .expect("registered action")
      .0
}
