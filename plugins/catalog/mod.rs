//! Compact declarative catalog of non-Native Discord Phoenix plugin stubs and
//! hidden platform-unavailable metadata.
//!
//! Preserves all 81 non-Native user catalog entries (`10`
//! `UnsupportedOnPhoenix`, `68` `NotYetWorking`, `3` `BuiltIntoDiscord`) with
//! all 113 `SettingDef` keys, plus the hidden `noMiddleClickPaste` marker,
//! without compiling individual stub modules.

use crate::plugins::api::{
   NativePlugin,
   PluginSpec,
};

macro_rules! s_bool {
   ($key:expr, $label:expr, $desc:expr, $default:expr, $restart:expr) => {
      $crate::plugins::api::SettingDef {
         key:              $key,
         label:            $label,
         description:      $desc,
         kind:             $crate::plugins::api::SettingKind::Bool { default: $default },
         requires_restart: $restart,
      }
   };
}

macro_rules! s_str {
   ($key:expr, $label:expr, $desc:expr, $default:expr, $ph:expr, $restart:expr) => {
      $crate::plugins::api::SettingDef {
         key:              $key,
         label:            $label,
         description:      $desc,
         kind:             $crate::plugins::api::SettingKind::String {
            default:     $default,
            placeholder: $ph,
         },
         requires_restart: $restart,
      }
   };
}

macro_rules! s_num {
   (
      $key:expr,
      $label:expr,
      $desc:expr,
      $def:expr,
      $min:expr,
      $max:expr,
      $step:expr,
      $unit:expr,
      $restart:expr
   ) => {
      $crate::plugins::api::SettingDef {
         key:              $key,
         label:            $label,
         description:      $desc,
         kind:             $crate::plugins::api::SettingKind::Number {
            default: $def,
            min:     $min,
            max:     $max,
            step:    $step,
            unit:    $unit,
         },
         requires_restart: $restart,
      }
   };
}

macro_rules! s_sel {
   ($key:expr, $label:expr, $desc:expr, $default:expr, [$(($ol:expr, $ov:expr)),* $(,)?], $restart:expr) => {
      $crate::plugins::api::SettingDef {
         key:              $key,
         label:            $label,
         description:      $desc,
         kind:             $crate::plugins::api::SettingKind::Select {
            default: $default,
            options: &[
               $($crate::plugins::api::SelectChoice { label: $ol, value: $ov },)*
            ],
         },
         requires_restart: $restart,
      }
   };
}

macro_rules! spec {
   (
      $id:expr, $name:expr, $desc:expr,
      [$($author:expr),* $(,)?],
      [$($tag:expr),* $(,)?],
      ($req:expr, $hid:expr, $restart:expr, $def_en:expr),
      [$($dep:expr),* $(,)?],
      $caps:expr,
      [$($setting:expr),* $(,)?] $(,)?
   ) => {
      PluginSpec {
         id:               $id,
         name:             $name,
         description:      $desc,
         authors:          &[$($author),*],
         tags:             &[$($tag),*],
         required:         $req,
         hidden:           $hid,
         requires_restart: $restart,
         default_enabled:  $def_en,
         dependencies:     &[$($dep),*],
         capabilities:     $caps,
         settings:         &[$($setting),*],
      }
   };
}

mod entries_a;
mod entries_b;
mod entries_c;

/// Zero-hook, zero-state marker wrapper for declarative catalog specs.
pub struct CatalogPlugin(&'static PluginSpec);

impl NativePlugin for CatalogPlugin {
   fn spec(&self) -> &'static PluginSpec {
      self.0
   }
}

/// All 81 non-Native declarative catalog entries (`10` `UnsupportedOnPhoenix`,
/// `68` `NotYetWorking`, `3` `BuiltIntoDiscord`).
pub fn non_native_plugins() -> Vec<Box<dyn NativePlugin>> {
   let mut out: Vec<Box<dyn NativePlugin>> =
      Vec::with_capacity(entries_a::SPECS.len() + entries_b::SPECS.len() + entries_c::SPECS.len());
   for spec in entries_a::SPECS
      .iter()
      .chain(entries_b::SPECS.iter())
      .chain(entries_c::SPECS.iter())
   {
      out.push(Box::new(CatalogPlugin(spec)));
   }
   out
}

/// Hidden platform-unavailable marker specs (`noMiddleClickPaste`).
pub fn hidden_unavailable_plugins() -> Vec<Box<dyn NativePlugin>> {
   entries_c::HIDDEN_UNAVAILABLE_SPECS
      .iter()
      .map(|spec| Box::new(CatalogPlugin(spec)) as Box<dyn NativePlugin>)
      .collect()
}

/// All catalog plugins registered alongside `FakeNitro` (81 non-Native user
/// entries + 1 hidden platform-unavailable marker).
pub fn plugins() -> Vec<Box<dyn NativePlugin>> {
   let mut out = non_native_plugins();
   out.extend(hidden_unavailable_plugins());
   out
}

/// Returns references to the 81 non-Native declarative catalog specs.
#[cfg(test)]
pub fn non_native_specs() -> Vec<&'static PluginSpec> {
   entries_a::SPECS
      .iter()
      .chain(entries_b::SPECS.iter())
      .chain(entries_c::SPECS.iter())
      .collect()
}
