//! Universal plugin settings modal dispatcher for WASM, FakeNitro, native
//! built-in, and unknown plugin IDs.

use phencord_common::PhencordConfig;

use super::{
   actions::Action,
   builder::Builder,
   modal_fakenitro::build_fakenitro_popup_card,
   modal_plugin_settings::{
      SettingControl,
      append_plugin_settings_section,
   },
   modal_plugin_wasm::build_wasm_plugin_popup_card,
   raw_div::RawDiv,
   style::{
      BtnSize,
      BtnVariant,
      OVERFLOW_HIDDEN,
      POSITION_RELATIVE,
      gpui_frac,
      gpui_px,
   },
};
use crate::plugins::canonical_plugin_id;

fn is_favorite_id(cfg: &PhencordConfig, plugin_id: &str) -> bool {
   let cid = canonical_plugin_id(plugin_id);
   cfg.favorite_plugins
      .iter()
      .any(|id| canonical_plugin_id(id) == cid)
}

/// Universal 1-to-1 Vencord `PluginModal` for any registered native plugin.
fn build_native_plugin_popup_card(
   b: &Builder,
   cfg: &PhencordConfig,
   spec: &'static crate::plugins::api::PluginSpec,
) -> RawDiv {
   let mut modal = b.flex_col(b.flex(b.raw_div()));
   modal = b.style_div(modal, |s| {
      s.position(POSITION_RELATIVE);
      s.size(gpui_px(680.0), gpui_frac(0.86));
      s.max_size(gpui_frac(0.92), gpui_px(840.0));
      s.border_widths(1.0, 1.0, 1.0, 1.0);
      s.corner_radii(12.0, 12.0, 12.0, 12.0);
      s.bg(b.pal.modal_bg);
      s.border_color(b.pal.modal_border);
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
   });
   modal = b.occlude(modal);

   // Sticky Header (1-to-1 with FakeNitro / Vencord PluginModal)
   let mut header = b.v_stack(8.0);
   header = b.style_div(header, |s| {
      s.flex_shrink(0.0);
      s.padding(20.0, 24.0, 16.0, 24.0);
      s.border_widths(0.0, 0.0, 1.0, 0.0);
      s.border_color(b.pal.divider);
   });
   let is_fav = is_favorite_id(cfg, spec.id);
   let mut hdr = b.h_row(12.0, true, false);
   hdr = b.push_div(
      hdr,
      b.text_line(spec.name, 20.0, Some(700.0), b.pal.text_strong),
   );
   hdr = b.push_div(hdr, b.modal_header_actions(spec.id, is_fav));
   header = b.push_div(header, hdr);
   header = b.push_div(header, b.body_text(spec.description));
   if !spec.tags.is_empty() {
      let mut tags = b.h_row_auto(6.0, true);
      tags = b.style_div(tags, |s| {
         s.margin(4.0, 0.0, 0.0, 0.0);
      });
      for &tag in spec.tags {
         tags = b.push_div(tags, b.tag_pill(tag));
      }
      header = b.push_div(header, tags);
   }
   modal = b.push_div(modal, header);

   // Scrollable body: Support/partial warning + Authors + Native Settings +
   // Reset
   let mut body = b.scroll_v_stack(&format!("pc-np-scroll-{}", spec.id), 14.0, 18.0, 24.0);
   let support = crate::plugins::plugin_support(spec.id);
   body = b.push_plugin_modal_notice(body, spec.id);
   body = b.push_div(
      body,
      b.authors_section_for(&format!("pc-np-{}", spec.id), spec.authors),
   );

   if spec.requires_restart && support.is_working() {
      body = b.push_div(
         body,
         b.muted_text("Toggling this plugin requires restarting Discord to apply."),
      );
   }

   let controls: Vec<SettingControl<'_>> = spec.settings.iter().map(SettingControl::from).collect();
   body = append_plugin_settings_section(b, body, cfg, spec.id, &controls);

   modal = b.push_stateful_div(modal, body);
   modal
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
   let enabled = cfg.plugins.get(plugin_id).copied().unwrap_or(false);
   let title = plugin_id.to_owned();
   let desc = format!("Unknown plugin ({plugin_id})");

   let mut modal = b.flex_col(b.flex(b.raw_div()));
   modal = b.style_div(modal, |s| {
      s.position(POSITION_RELATIVE);
      s.width(gpui_px(520.0));
      s.max_size(gpui_frac(0.90), gpui_frac(0.78));
      s.border_widths(1.0, 1.0, 1.0, 1.0);
      s.corner_radii(12.0, 12.0, 12.0, 12.0);
      s.bg(b.pal.modal_bg);
      s.border_color(b.pal.modal_border);
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
   });
   modal = b.occlude(modal);

   // Header
   let mut header = b.v_stack(8.0);
   header = b.style_div(header, |s| {
      s.flex_shrink(0.0);
      s.padding(20.0, 22.0, 16.0, 22.0);
      s.border_widths(0.0, 0.0, 1.0, 0.0);
      s.border_color(b.pal.divider);
   });
   let is_fav = is_favorite_id(cfg, plugin_id);
   let mut hdr = b.h_row(12.0, true, false);
   hdr = b.push_div(
      hdr,
      b.text_line(&title, 20.0, Some(700.0), b.pal.text_strong),
   );
   hdr = b.push_div(hdr, b.modal_header_actions(plugin_id, is_fav));
   header = b.push_div(header, hdr);
   header = b.push_div(header, b.muted_text(&desc));
   modal = b.push_div(modal, header);

   // Body
   let mut body = b.v_stack(12.0);
   body = b.style_div(body, |s| {
      s.padding(16.0, 22.0, 16.0, 22.0);
   });
   body = b.push_div(body, b.authors_section(&format!("pc-pi-{plugin_id}")));
   body = b.push_div(body, b.divider());
   body = b.push_div(
      body,
      b.switch_row(
         &format!("pc-pi-sw-{plugin_id}"),
         &format!("Enable {title}"),
         "Changes save and hot-reload automatically",
         enabled,
         Action::TogglePlugin(plugin_id.to_owned()),
      ),
   );
   modal = b.push_div(modal, body);

   // Footer
   let mut footer_wrap = b.v_stack(0.0);
   footer_wrap = b.style_div(footer_wrap, |s| {
      s.flex_shrink(0.0);
      s.padding(14.0, 22.0, 18.0, 22.0);
      s.border_widths(1.0, 0.0, 0.0, 0.0);
      s.bg(b.pal.modal_footer_bg);
      s.border_color(b.pal.divider);
   });
   let mut footer = b.h_row(10.0, true, true);
   footer = b.push_button(
      footer,
      b.button(
         "pc-pi-back",
         "Close",
         BtnVariant::Primary,
         BtnSize::Md,
         Action::ClosePluginModal,
      ),
   );
   footer_wrap = b.push_div(footer_wrap, footer);
   modal = b.push_div(modal, footer_wrap);
   modal
}

pub(super) fn render_plugin_info_modal_inline(
   b: &Builder,
   mut root: RawDiv,
   cfg: &PhencordConfig,
   plugin_id: &str,
) -> RawDiv {
   let modal = build_plugin_info_popup_card(b, cfg, plugin_id);
   root = b.push_div(root, modal);
   root
}
