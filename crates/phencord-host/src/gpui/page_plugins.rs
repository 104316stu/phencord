//! Plugins tab renderer: search/filter bar and unified native + WASM plugin
//! 2-column grid.

use std::sync::PoisonError;

use phencord_common::PhencordConfig;
use phencord_wasm_host::{
   DiscoveredPlugin,
   PluginHealth,
};

use super::{
   actions::Action,
   builder::Builder,
   modal_fakenitro::render_fakenitro_modal_inline,
   modal_plugin::render_plugin_info_modal_inline,
   raw_div::RawDiv,
   state::{
      OPEN_PLUGIN_MODAL,
      PLUGIN_FILTER,
      PLUGIN_TAG_FILTER,
      PluginFilter,
      PluginModal,
   },
   style::{
      BtnSize,
      BtnVariant,
      gpui_px,
   },
};
use crate::{
   native_input::{
      self,
      InputField,
   },
   plugins::{
      PluginSupport,
      api::{
         ALL_PLUGIN_TAGS,
         PluginSpec,
      },
      canonical_plugin_id,
      plugin_support,
   },
   wasm_bridge::{
      RejectedWasmFile,
      WasmUiSnapshot,
      is_shadow_forbidden,
      is_wasm_enabled,
      truncate_reason_to,
      ui_snapshot,
   },
};

const MAX_SHOWN_REJECTED_WASM: usize = 8;
const MAX_CARD_ERROR_BYTES: usize = 120;
const SEARCH_WIDTH: f32 = 300.0;
const MENU_WIDTH: f32 = 184.0;

fn plugins_restart_required(cfg: &PhencordConfig) -> bool {
   crate::plugins::needs_restart(cfg)
}

/// Zero-allocation ASCII case-insensitive substring match against an
/// already-lowercased needle.
fn contains_ascii_icase(haystack: &str, needle_lower: &str) -> bool {
   let n = needle_lower.as_bytes();
   if n.is_empty() {
      return true;
   }
   haystack
      .as_bytes()
      .windows(n.len())
      .any(|w| w.iter().zip(n).all(|(h, &t)| h.to_ascii_lowercase() == t))
}

/// Matches a pre-trimmed, lowercased search query against a plugin card's
/// visible metadata and badge text only, without allocating.
pub(crate) fn plugin_matches_search(
   spec: &PluginSpec,
   support: &PluginSupport,
   query_lower: &str,
) -> bool {
   if query_lower.is_empty() {
      return true;
   }
   contains_ascii_icase(spec.name, query_lower)
      || contains_ascii_icase(spec.id, query_lower)
      || contains_ascii_icase(spec.description, query_lower)
      || spec
         .authors
         .iter()
         .any(|a| contains_ascii_icase(a, query_lower))
      || spec
         .tags
         .iter()
         .any(|t| contains_ascii_icase(t, query_lower))
      || support
         .card_badge()
         .is_some_and(|badge| contains_ascii_icase(badge, query_lower))
}

/// Matches a pre-trimmed, lowercased search query against a discovered WASM
/// plugin's visible metadata, `"wasm"` label, health badge, and trap reason.
pub(crate) fn wasm_plugin_matches_search(plugin: &DiscoveredPlugin, query_lower: &str) -> bool {
   if query_lower.is_empty() {
      return true;
   }
   let m = &plugin.manifest;
   let source_label = match plugin.source {
      phencord_wasm_host::PluginSource::Builtin => "built-in",
      phencord_wasm_host::PluginSource::User => "user",
      phencord_wasm_host::PluginSource::UserOverride => "override",
   };
   if contains_ascii_icase("wasm", query_lower)
      || contains_ascii_icase(source_label, query_lower)
      || contains_ascii_icase(&m.name, query_lower)
      || contains_ascii_icase(&m.id, query_lower)
      || contains_ascii_icase(&m.description, query_lower)
      || m
         .authors
         .iter()
         .any(|a| contains_ascii_icase(a, query_lower))
      || m.tags.iter().any(|t| contains_ascii_icase(t, query_lower))
   {
      return true;
   }
   match &plugin.health {
      PluginHealth::NeedsRestart => contains_ascii_icase("needs restart", query_lower),
      PluginHealth::Tripped { reason } => {
         contains_ascii_icase("tripped", query_lower)
            || contains_ascii_icase(
               &truncate_reason_to(reason, MAX_CARD_ERROR_BYTES),
               query_lower,
            )
      },
      PluginHealth::Disabled | PluginHealth::Active => false,
   }
}

pub(super) fn wasm_plugin_matches_filter(
   plugin: &DiscoveredPlugin,
   support: &PluginSupport,
   enabled: bool,
   filter: PluginFilter,
) -> bool {
   let tripped = matches!(plugin.health, PluginHealth::Tripped { .. });
   match filter {
      PluginFilter::All => true,
      PluginFilter::Working => !tripped && support.is_working(),
      PluginFilter::NotWorking => tripped || !support.is_working(),
      PluginFilter::Enabled => enabled,
      PluginFilter::Disabled => !enabled,
   }
}

/// The choices of the `Filter by Tags` menu, only tags that some plugin has.
/// The chosen one stays even after its last plugin is gone.
pub(super) fn tag_options(
   specs: &[&PluginSpec],
   wasm: &[DiscoveredPlugin],
   active_tag: &str,
) -> Vec<(String, String)> {
   let used = |tag: &str| {
      tag.eq_ignore_ascii_case(active_tag)
         || specs
            .iter()
            .any(|spec| !spec.hidden && spec.tags.contains(&tag))
         || wasm
            .iter()
            .any(|plugin| plugin.manifest.tags.iter().any(|t| t == tag))
   };
   let mut options = vec![("all".to_owned(), "Filter by Tags".to_owned())];
   options.extend(
      ALL_PLUGIN_TAGS
         .iter()
         .filter(|tag| used(tag))
         .map(|&tag| (tag.to_owned(), tag.to_owned())),
   );
   options
}

pub(super) fn is_favorite_plugin(cfg: &PhencordConfig, pid: &str) -> bool {
   let cid = canonical_plugin_id(pid);
   cfg.favorite_plugins
      .iter()
      .any(|f| canonical_plugin_id(f) == cid)
}

pub(super) fn is_shadowed_in_snapshot(snap: &WasmUiSnapshot, spec_id: &str) -> bool {
   if snap.shadowed.is_empty() || is_shadow_forbidden(spec_id) {
      return false;
   }
   snap.shadowed.contains(canonical_plugin_id(spec_id))
}

pub(super) fn format_rejected_wasm_body(rejected: &[RejectedWasmFile]) -> String {
   let mut lines = Vec::with_capacity(rejected.len().min(MAX_SHOWN_REJECTED_WASM) + 1);
   for entry in rejected.iter().take(MAX_SHOWN_REJECTED_WASM) {
      lines.push(format!("{}: {}", entry.file_name, entry.reason));
   }
   if rejected.len() > MAX_SHOWN_REJECTED_WASM {
      lines.push(format!(
         "... and {} more (see phencord.log)",
         rejected.len() - MAX_SHOWN_REJECTED_WASM
      ));
   }
   lines.join("\n")
}

pub(super) fn render_plugins_page(b: &Builder, mut root: RawDiv, cfg: &PhencordConfig) -> RawDiv {
   // When the outer User Settings overlay hook is active, modals float above
   // the full dimmed window in `overlay_detour`, so always render the full
   // Plugins list behind them. Only fall back to in-page rendering if the
   // overlay hook was unavailable.
   if !crate::settings::has_overlay_hook() {
      let active_modal = OPEN_PLUGIN_MODAL
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .as_ref()
         .map(|st| st.modal().clone());
      if let Some(modal) = active_modal {
         return match modal {
            PluginModal::FakeNitro => render_fakenitro_modal_inline(b, root, cfg),
            PluginModal::PluginInfo(id) => render_plugin_info_modal_inline(b, root, cfg, &id),
            PluginModal::ThemeInfo(_) => root,
         };
      }
   }

   if plugins_restart_required(cfg) {
      root = b.push_div(root, b.near_the_next(b.restart_required_banner()));
   }

   // Read-only lock-free WASM snapshot (zero BRIDGE lock, zero disk I/O, zero
   // Wasmtime init).
   let wasm_snap = ui_snapshot();
   if !wasm_snap.rejected.is_empty() {
      let body = format_rejected_wasm_body(&wasm_snap.rejected);
      let card = b.warning_card(Some("Rejected WASM Plugins"), &body);
      root = b.push_div(root, b.near_the_next(card));
   }

   let filter = *PLUGIN_FILTER.lock().unwrap_or_else(PoisonError::into_inner);
   let active_tag = PLUGIN_TAG_FILTER
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone();
   let query = native_input::plugin_search_query()
      .trim()
      .to_ascii_lowercase();
   let matches_tag = |tags: &[&str]| -> bool {
      active_tag == "all" || tags.iter().any(|t| t.eq_ignore_ascii_case(&active_tag))
   };
   let all_specs = crate::plugins::all_specs_including_fakenitro();
   let tag_opts = tag_options(&all_specs, &wasm_snap.plugins, &active_tag);
   let mut top = b.v_stack(16.0);
   top = b.push_div(top, head(b, count_plugins(cfg)));
   top = b.push_div(top, filters(b, filter, &active_tag, &tag_opts));
   root = b.push_div(root, b.near_the_next(top));

   // Native and discovered WASM plugins in two columns, deduplicated by
   // canonical ID.
   struct CardEntry {
      sort_key: String,
      fav:      bool,
      card:     RawDiv,
   }

   let mut entries: Vec<CardEntry> = Vec::new();

   for spec in &all_specs {
      if spec.required || spec.hidden || is_shadowed_in_snapshot(&wasm_snap, spec.id) {
         continue;
      }
      let enabled = crate::plugins::is_enabled(cfg, spec);
      let support = plugin_support(spec.id);
      let status_ok = match filter {
         PluginFilter::All => true,
         PluginFilter::Working => support.is_working(),
         PluginFilter::NotWorking => !support.is_working(),
         PluginFilter::Enabled => enabled,
         PluginFilter::Disabled => !enabled,
      };
      if !status_ok || !plugin_matches_search(spec, &support, &query) || !matches_tag(spec.tags) {
         continue;
      }
      let is_fakenitro = spec.id == crate::plugins::FAKENITRO_SPEC.id;
      let has_settings = is_fakenitro || !spec.settings.is_empty();
      let toggle_action = if is_fakenitro {
         Action::ToggleFakeNitro
      } else {
         Action::TogglePlugin(spec.id.to_owned())
      };
      let open_action = if is_fakenitro {
         Action::OpenFakeNitroSettings
      } else {
         Action::OpenPluginInfo(spec.id.to_owned())
      };
      let card = b.vencord_plugin_card(
         spec.id,
         spec.name,
         spec.description,
         Some((enabled, toggle_action)),
         has_settings,
         open_action,
         &support,
         None,
      );
      entries.push(CardEntry {
         sort_key: spec.name.to_ascii_lowercase(),
         fav: is_favorite_plugin(cfg, spec.id),
         card,
      });
   }

   for plugin in &wasm_snap.plugins {
      let m = &plugin.manifest;
      let enabled = is_wasm_enabled(cfg, &m.id);
      let support = plugin_support(&m.id);
      let tag_ok =
         active_tag == "all" || m.tags.iter().any(|t| t.eq_ignore_ascii_case(&active_tag));
      if !wasm_plugin_matches_filter(plugin, &support, enabled, filter)
         || !wasm_plugin_matches_search(plugin, &query)
         || !tag_ok
      {
         continue;
      }
      let card_error = match &plugin.health {
         PluginHealth::Tripped { reason } => Some(truncate_reason_to(reason, MAX_CARD_ERROR_BYTES)),
         _ => None,
      };
      let card = b.vencord_wasm_plugin_card(
         &format!("wasm-{}", m.id),
         &m.name,
         &m.description,
         Some((enabled, Action::TogglePlugin(m.id.clone()))),
         !m.settings.is_empty(),
         Action::OpenPluginInfo(m.id.clone()),
         &support,
         &plugin.health,
         plugin.source,
         card_error.as_deref(),
      );
      entries.push(CardEntry {
         sort_key: m.name.to_ascii_lowercase(),
         fav: is_favorite_plugin(cfg, &m.id),
         card,
      });
   }

   // Favorites first, then by name.
   entries.sort_by(|a, b| b.fav.cmp(&a.fav).then_with(|| a.sort_key.cmp(&b.sort_key)));

   if entries.is_empty() {
      return b.push_div(root, b.note("No plugins match the current filter."));
   }
   let cards: Vec<RawDiv> = entries.into_iter().map(|e| e.card).collect();
   b.push_div(root, b.two_col_grid(cards, None))
}

/// How many plugins are on, and how many the page shows without a filter.
pub(super) fn count_plugins(cfg: &PhencordConfig) -> (usize, usize) {
   let snap = ui_snapshot();
   let native = crate::plugins::all_specs_including_fakenitro()
      .into_iter()
      .filter(|spec| !spec.required && !spec.hidden && !is_shadowed_in_snapshot(&snap, spec.id))
      .map(|spec| crate::plugins::is_enabled(cfg, spec))
      .collect::<Vec<_>>();
   let wasm = snap
      .plugins
      .iter()
      .map(|plugin| is_wasm_enabled(cfg, &plugin.manifest.id));
   native
      .into_iter()
      .chain(wasm)
      .fold((0, 0), |(on, all), is_on| {
         (on + usize::from(is_on), all + 1)
      })
}

/// What the page is about, with the way to the files at the right.
fn head(b: &Builder, (on, all): (usize, usize)) -> RawDiv {
   let note = format!("{on} of {all} are on. The gear opens the settings of a plugin.");
   let words = b.style_div(b.page_head("Plugins", &note), |s| {
      s.flex_grow(1.0);
      s.flex_shrink(1.0);
      s.min_width(gpui_px(0.0));
   });
   let icons = b.sym.icons.as_ref();
   let mut buttons = b.style_div(b.h_row_auto(8.0, false), |s| s.flex_shrink(0.0));
   for (id, label, icon, action) in [
      (
         "pc-pl-open-dir",
         "Plugins Folder",
         icons.map(|i| i.folder),
         Action::OpenPluginsDir,
      ),
      (
         "pc-pl-reload",
         "Reload",
         icons.map(|i| i.retry),
         Action::ReloadAll,
      ),
   ] {
      let gray = BtnVariant::Secondary;
      buttons = b.push_button(
         buttons,
         b.button_with_icon(id, label, icon, gray, BtnSize::Sm, action),
      );
   }
   let row = b.push_div(b.h_row(16.0, true, false), words);
   b.push_div(row, buttons)
}

/// The search and the two menus in one row. In a narrow window all three give
/// way.
fn filters(
   b: &Builder,
   filter: PluginFilter,
   active_tag: &str,
   tags: &[(String, String)],
) -> RawDiv {
   let value = match filter {
      PluginFilter::All => "all",
      PluginFilter::Working => "working",
      PluginFilter::NotWorking => "not_working",
      PluginFilter::Enabled => "enabled",
      PluginFilter::Disabled => "disabled",
   };
   let states = [
      ("all", "Show All"),
      ("working", "Show Working"),
      ("not_working", "Show Not Working"),
      ("enabled", "Show Enabled"),
      ("disabled", "Show Disabled"),
   ]
   .map(|(value, label)| (value.to_owned(), label.to_owned()));
   let search = b.text_input(InputField::PluginSearch, "", "Search for a plugin");
   let search = b.style_div(b.push_div(b.v_stack(0.0), search), |s| {
      s.width(gpui_px(SEARCH_WIDTH));
      s.flex_grow(1.0);
      s.flex_shrink(1.0);
      s.min_width(gpui_px(0.0));
   });
   let mut row = b.push_div(b.h_row(8.0, false, false), search);
   for (id, title, value, choices, action) in [
      (
         "pc-pl-filter-sel",
         "Show All",
         value,
         &states[..],
         Action::SelectPluginFilter,
      ),
      (
         "pc-pl-tag-sel",
         "Filter by Tags",
         active_tag,
         tags,
         Action::SelectPluginTag,
      ),
   ] {
      let Some(menu) = b.native_select(id, title, value, choices, action) else {
         continue;
      };
      let menu = b.style_div(menu, |s| {
         s.width(gpui_px(MENU_WIDTH));
         s.flex_shrink(1.0);
         s.min_width(gpui_px(0.0));
      });
      row = b.push_div(row, menu);
   }
   row
}
