//! Local Theme Info modal card with Sunbird `@param` controls and element-rule
//! parser warnings.

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_themes::{
   ParamKind,
   ThemeEngine,
   color::parse_css_color,
   css::ThemeMeta,
};

use super::{
   actions::Action,
   builder::Builder,
   cache::cached_local_themes,
   raw_div::RawDiv,
   state::theme_param_error,
   style::{
      BtnSize,
      BtnVariant,
      FG_ICON_MUTED,
      OVERFLOW_HIDDEN,
      POSITION_RELATIVE,
      gpui_frac,
      gpui_px,
   },
};

const MAX_SHOWN_PROBLEMS: usize = 8;

/// Builds the floating Theme Info modal for `fname`, showing metadata,
/// editable Sunbird `@param` controls, and any parser warnings for the active
/// theme.
pub(super) fn build_theme_info_popup_card(
   b: &Builder,
   paths: &PhencordPaths,
   cfg: &PhencordConfig,
   fname: &str,
) -> RawDiv {
   let cached = cached_local_themes(paths);
   let (fpath, meta, params) = cached
      .iter()
      .find(|t| t.fname == fname)
      .map(|t| (t.path.clone(), t.meta.clone(), t.params.clone()))
      .unwrap_or_else(|| {
         (
            paths.themes_dir.join(fname),
            ThemeMeta::default(),
            Vec::new(),
         )
      });
   let title = if meta.name.is_empty() {
      fname.trim_end_matches(".theme.css").to_owned()
   } else {
      meta.name
   };
   let desc = meta
      .description
      .unwrap_or_else(|| format!("Local .theme.css theme ({fname})"));
   let author = meta.author.unwrap_or_else(|| "Local Theme".to_owned());
   let version = meta.version.unwrap_or_else(|| "1.0.0".to_owned());
   let is_active = cfg.active_theme.as_deref() == Some(fname);
   let problems = if is_active {
      ThemeEngine::global().theme_problems()
   } else {
      Vec::new()
   };
   let has_scroll_content = !params.is_empty() || !problems.is_empty();

   let mut modal = b.flex_col(b.flex(b.raw_div()));
   modal = b.style_div(modal, |s| {
      s.position(POSITION_RELATIVE);
      if has_scroll_content {
         s.size(gpui_px(580.0), gpui_frac(0.82));
         s.max_size(gpui_frac(0.92), gpui_px(800.0));
      } else {
         s.width(gpui_px(520.0));
         s.max_size(gpui_frac(0.90), gpui_frac(0.75));
      }
      s.border_widths(1.0, 1.0, 1.0, 1.0);
      s.corner_radii(12.0, 12.0, 12.0, 12.0);
      s.bg(b.pal.modal_bg);
      s.border_color(b.pal.modal_border);
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
   });
   modal = b.occlude(modal);

   let mut header = b.v_stack(6.0);
   header = b.style_div(header, |s| {
      s.flex_shrink(0.0);
      s.padding(20.0, 22.0, 14.0, 22.0);
      s.border_widths(0.0, 0.0, 1.0, 0.0);
      s.border_color(b.pal.divider);
   });
   let mut hdr = b.h_row(12.0, true, false);
   hdr = b.push_div(
      hdr,
      b.text_line(&title, 20.0, Some(700.0), b.pal.text_strong),
   );
   hdr = b.push_button(
      hdr,
      b.icon_button_styled(
         "pc-th-modal-close",
         b.sym.icons.as_ref().map(|i| i.close_large),
         "✕",
         "Close",
         32.0,
         None,
         Some(FG_ICON_MUTED),
         Action::ClosePluginModal,
      ),
   );
   header = b.push_div(header, hdr);
   header = b.push_div(header, b.body_text(&desc));
   modal = b.push_div(modal, header);

   let mut body = if has_scroll_content {
      b.scroll_v_stack(&format!("pc-th-scroll-{fname}"), 12.0, 16.0, 22.0)
   } else {
      let mut v = b.v_stack(10.0);
      v = b.style_div(v, |s| {
         s.padding(16.0, 22.0, 20.0, 22.0);
      });
      v
   };

   let author_ref = [author.as_str()];
   body = b.push_div(body, b.authors_section_for("pc-th-info", &author_ref));
   body = b.push_div(body, b.body_text(&format!("Version: v{version}")));
   body = b.push_div(body, b.muted_text(&format!("File: {}", fpath.display())));
   let mut btns = b.h_row(10.0, false, true);
   btns = b.push_button(
      btns,
      b.button_with_icon(
         "pc-th-info-dir",
         "Open Themes Folder",
         b.sym.icons.as_ref().map(|i| i.folder),
         BtnVariant::Secondary,
         BtnSize::Md,
         Action::OpenThemesDir,
      ),
   );
   body = b.push_div(body, btns);

   if !params.is_empty() {
      body = b.push_div(body, b.divider());
      body = b.push_div(body, b.section_heading("Theme Parameters"));
      for spec in &params {
         let saved_raw = cfg.theme_param(fname, &spec.name);
         let saved = spec.resolve_css_value(saved_raw);
         let ctl_id = format!("pc-tp-{fname}-{}", spec.name);
         let label = spec.display_label();
         let var_hint = format!("--param-{}", spec.name);
         match &spec.kind {
            ParamKind::Switch { .. } => {
               let on = spec.resolve_bool(saved_raw);
               body = b.push_div(
                  body,
                  b.switch_row(
                     &ctl_id,
                     label,
                     &var_hint,
                     on,
                     Action::ToggleThemeParamBool(fname.to_owned(), spec.name.clone()),
                  ),
               );
            },
            ParamKind::Select { options } => {
               let mut sec = b.v_stack(6.0);
               sec = b.push_div(sec, b.card_title(label));
               sec = b.push_div(sec, b.muted_text(&var_hint));
               let opts: Vec<(String, String)> =
                  options.iter().map(|o| (o.clone(), o.clone())).collect();
               if let Some(sel) = b.native_select(
                  &ctl_id,
                  label,
                  &saved,
                  &opts,
                  Action::SelectThemeParam(fname.to_owned(), spec.name.clone()),
               ) {
                  sec = b.push_div(sec, sel);
               }
               body = b.push_div(body, sec);
            },
            ParamKind::Color { .. } => {
               let mut sec = b.v_stack(6.0);
               sec = b.push_div(sec, b.card_title(label));
               sec = b.push_div(sec, b.muted_text(&var_hint));
               let mut row = b.h_row(8.0, false, false);
               let mut swatch = b.raw_div();
               let swatch_bg = parse_css_color(&saved)
                  .map(|c| c.to_hsla_f32())
                  .unwrap_or(b.pal.input_bg);
               swatch = b.style_div(swatch, |s| {
                  s.size(gpui_px(36.0), gpui_px(36.0));
                  s.flex_shrink(0.0);
                  s.corner_radii(8.0, 8.0, 8.0, 8.0);
                  s.border_widths(1.0, 1.0, 1.0, 1.0);
                  s.border_color(b.pal.card_border);
                  s.bg(swatch_bg);
               });
               row = b.push_div(row, swatch);
               let mut input_wrap = b.v_stack(0.0);
               input_wrap = b.style_div(input_wrap, |s| {
                  s.flex_grow(1.0);
                  s.min_width(gpui_px(0.0));
               });
               input_wrap = b.push_div(
                  input_wrap,
                  b.text_input_theme_param(fname, &spec.name, &saved, "#rrggbb"),
               );
               row = b.push_div(row, input_wrap);
               sec = b.push_div(sec, row);
               if let Some(err) = theme_param_error(fname, &spec.name) {
                  sec = b.push_div(sec, b.text_line(&err, 12.0, None, b.pal.text_error));
               }
               body = b.push_div(body, sec);
            },
            ParamKind::Number { min, max, .. } => {
               let mut sec = b.v_stack(6.0);
               sec = b.push_div(sec, b.card_title(label));
               let range_hint = match (min, max) {
                  (Some(lo), Some(hi)) => format!("{var_hint} ({lo}..{hi})"),
                  _ => var_hint,
               };
               sec = b.push_div(sec, b.muted_text(&range_hint));
               let ph = match (min, max) {
                  (Some(lo), Some(hi)) => format!("{lo}..{hi}"),
                  _ => "Number".to_owned(),
               };
               sec = b.push_div(
                  sec,
                  b.text_input_theme_param(fname, &spec.name, &saved, &ph),
               );
               if let Some(err) = theme_param_error(fname, &spec.name) {
                  sec = b.push_div(sec, b.text_line(&err, 12.0, None, b.pal.text_error));
               }
               body = b.push_div(body, sec);
            },
         }
      }

      body = b.push_div(body, b.divider());
      let mut reset_row = b.h_row(10.0, true, false);
      reset_row = b.push_button(
         reset_row,
         b.button(
            &format!("pc-tp-reset-{fname}"),
            "Reset to Defaults",
            BtnVariant::CriticalPrimary,
            BtnSize::Sm,
            Action::ResetThemeParams(fname.to_owned()),
         ),
      );
      body = b.push_div(body, reset_row);
   }

   if !problems.is_empty() {
      body = b.push_div(body, b.divider());
      let mut lines = Vec::new();
      for p in problems.iter().take(MAX_SHOWN_PROBLEMS) {
         lines.push(format!("Line {}: {}", p.line, p.message));
      }
      if problems.len() > MAX_SHOWN_PROBLEMS {
         lines.push(format!(
            "... and {} more warning(s) (see phencord.log)",
            problems.len() - MAX_SHOWN_PROBLEMS
         ));
      }
      let msg = lines.join("\n");
      body = b.push_div(body, b.warning_card(Some("Theme Warnings"), &msg));
   }

   if has_scroll_content {
      modal = b.push_stateful_div(modal, body);
   } else {
      modal = b.push_div(modal, body);
   }
   modal
}
