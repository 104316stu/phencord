//! Cross-platform binary image parser (Mach-O 64, PE32+, ELF 64) and signature
//! locators for Discord Phoenix on `aarch64` and `x86_64`.

#[forbid(unsafe_code)] pub mod arch_arm64;
#[forbid(unsafe_code)] pub mod arch_x64;
#[forbid(unsafe_code)] pub(crate) mod build_id;
pub mod elf;
#[forbid(unsafe_code)] pub mod func_decode;
pub mod image;
#[forbid(unsafe_code)] pub mod imports;
#[forbid(unsafe_code)] pub(crate) mod index;
#[forbid(unsafe_code)] pub mod locate;
#[forbid(unsafe_code)] pub mod locate_actions;
#[forbid(unsafe_code)] pub mod locate_fakenitro;
#[forbid(unsafe_code)] pub mod locate_gpui;
#[forbid(unsafe_code)] pub mod locate_menus;
#[forbid(unsafe_code)] pub mod locate_pages;
#[forbid(unsafe_code)] pub mod locate_plugins;
#[forbid(unsafe_code)] pub mod locate_settings;
pub mod macho;
#[forbid(unsafe_code)] pub mod patcher;
pub mod pe;
#[forbid(unsafe_code)] pub mod sig_cache;

pub use image::{
   Arch,
   BinaryFormat,
   BinaryImage,
   CodeRef,
   Section,
   Tables,
};
pub use locate::{
   AccessGateSigs,
   GatewaySigs,
   ManaThemeSigs,
   SCAN_SCHEMA_VERSION,
   ScanReport,
   SemanticTokenEntry,
   locate_all,
};
pub use locate_actions::{
   ActionSigs,
   OpsActionSigs,
   RestActionSigs,
   StoreActionSigs,
};
pub use locate_fakenitro::FakeNitroSigs;
pub use locate_gpui::{
   GpuiSigs,
   ImgObjectFitSigs,
   ResolvedStyleOffsets,
   StyleOffsets,
   ThemeFontSigs,
   ThemeNodeSigs,
   ThemeP2Sigs,
   ThemePaintSigs,
   UiTapSigs,
   WindowBackgroundSigs,
};
pub use locate_menus::MenuSigs;
pub use locate_pages::PageSigs;
pub use locate_plugins::{
   CHANNEL_FLAGS_OFF,
   CHANNEL_GUILD_OFF,
   CHANNEL_ID_OFF,
   CHANNEL_KIND_OFF,
   ClientActionSigs,
   CodePatch,
   ComposerHookSigs,
   MAX_EDIT_ROWS,
   MAX_MEMBER_ROWS,
   MEMBER_CROWN_OFF,
   MESSAGE_ID_OFF,
   MessageGateSigs,
   MessagePageSigs,
   NOTE_BOX_OFF,
   NOTE_STYLE_SIZE,
   NOTE_TEXT_LEN_OFF,
   NOTE_TEXT_PTR_OFF,
   PAGE_ANCHOR_OFF,
   PAGE_CHANNEL_OFF,
   PAGE_LIMIT_FROM_STATE,
   PAGE_PARSE_FAILED,
   PAGE_PART_OFF,
   PARSE_ID_OFF,
   PARSE_KIND_OFF,
   PluginHookSigs,
   PresenceLoopSigs,
   SidebarCollapseSigs,
   TOOLTIP_GUILD_OFF,
   TOOLTIP_PAUSED_OFF,
   Wave3HookSigs,
};
pub use locate_settings::{
   SettingsIcons,
   SettingsSigs,
   VisibilityGuardSig,
};
pub use sig_cache::{
   prewarm_executable,
   prewarm_sig_cache,
   read_sig_cache,
   resolve_scan_executable,
   write_sig_cache_atomic,
};
