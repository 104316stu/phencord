//! Universal plugin settings modal dispatcher for WASM, FakeNitro, native
//! built-in, and unknown plugin IDs.

use phencord_common::PhencordConfig;

use super::{
   actions::Action,
   builder::Builder,
   modal_fakenitro::build_fakenitro_popup_card,
   modal_plugin_settings::{
      SettingControl,
      plugin_settings_section,
   },
   modal_plugin_wasm::build_wasm_plugin_popup_card,
   modal_window::Head,
   raw_div::RawDiv,
};
use crate::plugins::canonical_plugin_id;

pub(super) const NEEDS_RESTART: &str = "Toggling this plugin requires restarting Discord to apply.";

pub(super) fn is_favorite_id(cfg: &PhencordConfig, plugin_id: &str) -> bool {
   let cid = canonical_plugin_id(plugin_id);
   cfg.favorite_plugins
      .iter()
      .any(|id| canonical_plugin_id(id) == cid)
}

fn build_native_plugin_popup_card(
   b: &Builder,
   cfg: &PhencordConfig,
   spec: &'static crate::plugins::api::PluginSpec,
) -> RawDiv {
   let head = Head {
      title: spec.name,
      note:  spec.description,
      icons: b.modal_header_actions(spec.id, is_favorite_id(cfg, spec.id)),
      pills: spec.tags.iter().map(|tag| b.tag_pill(tag)).collect(),
   };
   let mut sections = Vec::new();
   sections.extend(b.plugin_modal_notice(spec.id));
   if spec.requires_restart && crate::plugins::plugin_support(spec.id).is_working() {
      sections.push(b.note(NEEDS_RESTART));
   }
   let controls: Vec<SettingControl<'_>> = spec.settings.iter().map(SettingControl::from).collect();
   sections.push(plugin_settings_section(b, cfg, spec.id, &controls));
   let about = b.facts([("Made by", authors(spec.authors))]);
   sections.push(b.page_section("About", "", about));
   b.window(&format!("pc-np-scroll-{}", spec.id), head, sections)
}

pub(super) fn authors<S: AsRef<str>>(authors: &[S]) -> String {
   if authors.is_empty() {
      return "aerosstube".to_owned();
   }
   let names: Vec<&str> = authors.iter().map(AsRef::as_ref).collect();
   names.join(", ")
}

pub(super) fn build_plugin_info_popup_card(
   b: &Builder,
   cfg: &PhencordConfig,
   plugin_id: &str,
) -> RawDiv {
   if let Some(wasm_plugin) = crate::wasm_bridge::find_wasm_plugin(plugin_id) {
      return build_wasm_plugin_popup_card(b, cfg, &wasm_plugin);
   }
   if let Some(spec) = crate::plugins::find_spec(plugin_id) {
      if spec.id == crate::plugins::FAKENITRO_SPEC.id {
         return build_fakenitro_popup_card(b, cfg);
      }
      return build_native_plugin_popup_card(b, cfg, spec);
   }
   let head = Head {
      title: plugin_id,
      note:  &format!("Unknown plugin ({plugin_id})"),
      icons: b.modal_header_actions(plugin_id, is_favorite_id(cfg, plugin_id)),
      pills: Vec::new(),
   };
   let switch = b.switch_row(
      &format!("pc-pi-sw-{plugin_id}"),
      &format!("Enable {plugin_id}"),
      "Changes save and hot-reload automatically",
      cfg.plugins.get(plugin_id).copied().unwrap_or(false),
      Action::TogglePlugin(plugin_id.to_owned()),
   );
   b.window(&format!("pc-pi-scroll-{plugin_id}"), head, vec![switch])
}

pub(super) fn render_plugin_info_modal_inline(
   b: &Builder,
   root: RawDiv,
   cfg: &PhencordConfig,
   plugin_id: &str,
) -> RawDiv {
   b.push_div(root, build_plugin_info_popup_card(b, cfg, plugin_id))
}
