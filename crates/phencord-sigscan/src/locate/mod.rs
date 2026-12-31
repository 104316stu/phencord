mod batch;
mod core;

pub use core::{
   locate_access_gate,
   locate_gateway,
   locate_mana_theme,
};
use std::collections::HashSet;

pub use batch::locate_all;
use serde::{
   Deserialize,
   Serialize,
};

use crate::{
   arch_arm64,
   arch_x64,
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      CodeRef,
   },
   locate_actions::ActionSigs,
   locate_fakenitro::FakeNitroSigs,
   locate_gpui::GpuiSigs,
   locate_menus::MenuSigs,
   locate_pages::PageSigs,
   locate_plugins::{
      PluginHookSigs,
      SidebarCollapseSigs,
   },
   locate_settings::SettingsSigs,
};

/// Increment whenever `ScanReport` fields or located values change so stale
/// disk caches auto-refresh.
pub const SCAN_SCHEMA_VERSION: u32 = 69;

pub(super) const ACCESS_EXPERIMENTS: &[&str] = &[
   "2026-11-phoenix-app-access",
   "2026-12-phoenix-app-access-desktop",
];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AccessGateSigs {
   /// Function RVAs (relative to `base_va`) to patch with `return true`.
   pub evaluator_rvas:      Vec<u64>,
   pub matched_experiments: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SemanticTokenEntry {
   pub name:       String,
   pub string_rva: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ManaThemeSigs {
   /// Functions referencing `"mana_gpui::theme::ManaTheme"` (`App::global` /
   /// `App::set_global`).
   pub mana_theme_ref_rvas:   Vec<u64>,
   /// `mana_gpui::theme::active_theme(app: &App) -> &ManaTheme` RVA.
   pub active_theme_rva:      Option<u64>,
   /// `App::global::<ManaTheme>(app: &App) -> &ManaTheme` RVA.
   pub global_theme_rva:      Option<u64>,
   /// `sizeof(ManaTheme)` decoded from override-stack stride (`0x180`).
   pub mana_theme_bytes:      usize,
   /// `SemanticColors::get_mut(&mut self, name: &str) -> Option<&mut u32>` RVA.
   pub semantic_get_mut_rva:  Option<u64>,
   /// `SemanticColors::get(&self, name: &str) -> Option<u32>` RVA.
   pub semantic_get_rva:      Option<u64>,
   /// Total byte size of the `SemanticColors` table, its trailing `f32`
   /// saturation included.
   pub semantic_table_bytes:  usize,
   /// Discovered `SemanticColors` token count inside `get_mut` / `rodata`.
   pub semantic_anchor_count: usize,
   /// Byte offset inside tag-1 (`Dynamic` / custom) `ManaTheme` semantic color
   /// storage (`0x40` on 101081, `0x70` on 101686).
   #[serde(default = "default_semantic_tag1_offset")]
   pub semantic_tag1_offset:  usize,
}

fn default_semantic_tag1_offset() -> usize {
   0x40
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GatewaySigs {
   /// Functions referencing `"gateway connect adopted the early socket"`.
   pub socket_adopt_rvas:      Vec<u64>,
   /// Functions referencing `"dispatch observer panicked"`.
   pub dispatch_observer_rvas: Vec<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScanReport {
   #[serde(default)]
   pub schema_version:   u32,
   pub format:           BinaryFormat,
   pub arch:             Arch,
   pub base_va:          u64,
   pub text_size:        usize,
   pub function_count:   usize,
   pub access_gate:      Result<AccessGateSigs, String>,
   pub mana_theme:       Result<ManaThemeSigs, String>,
   pub gateway:          Result<GatewaySigs, String>,
   pub settings:         Result<SettingsSigs, String>,
   pub gpui:             Result<GpuiSigs, String>,
   pub fake_nitro:       Result<FakeNitroSigs, String>,
   #[serde(default = "default_missing_plugin_hooks")]
   pub plugin_hooks:     Result<PluginHookSigs, String>,
   #[serde(default = "default_missing_actions")]
   pub actions:          Result<ActionSigs, String>,
   #[serde(default = "default_missing_menus")]
   pub menus:            Result<MenuSigs, String>,
   #[serde(default)]
   pub pages:            PageSigs,
   #[serde(default = "default_missing_sidebar_collapse")]
   pub sidebar_collapse: Result<SidebarCollapseSigs, String>,
}

fn default_missing_plugin_hooks() -> Result<PluginHookSigs, String> {
   Err("plugin_hooks not scanned".to_owned())
}

fn default_missing_actions() -> Result<ActionSigs, String> {
   Err("actions not scanned".to_owned())
}

fn default_missing_menus() -> Result<MenuSigs, String> {
   Err("menus not scanned".to_owned())
}

fn default_missing_sidebar_collapse() -> Result<SidebarCollapseSigs, String> {
   Err("sidebar collapse not scanned".to_owned())
}

pub(crate) fn find_code_refs(img: &BinaryImage<'_>, targets: &HashSet<u64>) -> Vec<CodeRef> {
   crate::index::code_refs(img, targets)
}

pub(super) fn fn_returns_loaded_u32(img: &BinaryImage<'_>, start: u64, end: u64) -> bool {
   match img.arch {
      Arch::Arm64 => arch_arm64::function_returns_loaded_u32(&img.text, start, end),
      Arch::X64 => arch_x64::function_returns_loaded_u32(&img.text, start, end),
   }
}

/// Finds Rust `(&str)` descriptor slots `(ptr: u64, len: u64)` in data segments
/// referencing any address in `string_vas`, plus one level of pointer
/// indirection (GOT / static table).
pub(crate) fn find_str_descriptor_slots(
   img: &BinaryImage<'_>,
   string_vas: &HashSet<u64>,
   str_len: u64,
) -> HashSet<u64> {
   let mut slots = HashSet::new();
   for slot in crate::index::data_pointers(img, string_vas) {
      if let Some(len_bytes) = img.data[slot.sec_idx].slice_at(slot.va + 8, 8) {
         if u64::from_le_bytes(len_bytes.try_into().unwrap()) == str_len {
            slots.insert(slot.va);
         }
      }
   }
   for rel_va in crate::index::relocated_pointers(img, string_vas) {
      if let Some(len_bytes) = img.read_va(rel_va + 8, 8) {
         if u64::from_le_bytes(len_bytes.try_into().unwrap()) == str_len {
            slots.insert(rel_va);
         }
      }
   }
   if !slots.is_empty() {
      add_indirect_slots(img, &slots.clone(), &mut slots);
   }
   slots
}

/// Appends one level of data/reloc pointer indirection targeting any VA in
/// `seeds`.
fn add_indirect_slots(img: &BinaryImage<'_>, seeds: &HashSet<u64>, out: &mut HashSet<u64>) {
   out.extend(
      crate::index::data_pointers(img, seeds)
         .into_iter()
         .map(|s| s.va),
   );
   out.extend(crate::index::relocated_pointers(img, seeds));
}

/// Collects both direct `(&str)` descriptor slots and `slot - 0x10` experiment
/// struct headers (plus one level of GOT/static pointer indirection for each).
pub(crate) fn find_access_gate_slots(
   img: &BinaryImage<'_>,
   string_vas: &HashSet<u64>,
   str_len: u64,
) -> (HashSet<u64>, HashSet<u64>) {
   let direct = find_str_descriptor_slots(img, string_vas, str_len);
   let mut struct_hdrs: HashSet<u64> = direct.iter().filter_map(|&s| s.checked_sub(0x10)).collect();
   add_indirect_slots(img, &struct_hdrs.clone(), &mut struct_hdrs);
   (direct, struct_hdrs)
}
