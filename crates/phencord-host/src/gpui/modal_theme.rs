//! Local Theme Info modal card with Sunbird `@param` controls and element-rule
//! parser warnings.

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_themes::{
   ElementProblem,
   ParamKind,
   ParamSpec,
   ThemeEngine,
   color::parse_css_color,
   css::ThemeMeta,
};

use super::{
   actions::Action,
   builder::Builder,
   builder_page::ROW_GAP,
   cache::cached_local_themes,
   modal_window::Head,
   raw_div::RawDiv,
   state::theme_param_error,
   style::gpui_px,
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
   let head = Head {
      title: &title,
      note:  &desc,
      icons: b.push_button(
         b.h_row_auto(0.0, false),
         b.window_cross("pc-th-modal-close"),
      ),
      pills: Vec::new(),
   };
   let mut sections = Vec::new();
   if !problems.is_empty() {
      sections.push(b.warning_card(Some("Theme Warnings"), &problem_lines(&problems)));
   }
   if !params.is_empty() {
      sections.push(parameters(b, cfg, fname, &params));
   }
   let file = fpath.display().to_string();
   let facts = [("Made by", author), ("Version", version), ("File", file)];
   let mut about = b.push_div(b.v_stack(16.0), b.facts(facts));
   about = b.push_div(
      about,
      b.buttons([(
         "pc-th-info-dir",
         "Open Themes Folder",
         b.sym.icons.as_ref().map(|i| i.folder),
         Action::OpenThemesDir,
      )]),
   );
   sections.push(b.page_section("About", "", about));
   b.window(&format!("pc-th-scroll-{fname}"), head, sections)
}

fn problem_lines(problems: &[ElementProblem]) -> String {
   let mut lines: Vec<String> = problems
      .iter()
      .take(MAX_SHOWN_PROBLEMS)
      .map(|p| format!("Line {}: {}", p.line, p.message))
      .collect();
   if problems.len() > MAX_SHOWN_PROBLEMS {
      lines.push(format!(
         "... and {} more warning(s) (see phencord.log)",
         problems.len() - MAX_SHOWN_PROBLEMS
      ));
   }
   lines.join("\n")
}

/// The `@param` controls of a theme.
fn parameters(b: &Builder, cfg: &PhencordConfig, fname: &str, params: &[ParamSpec]) -> RawDiv {
   let mut body = b.v_stack(ROW_GAP);
   for spec in params {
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
            let opts: Vec<(String, String)> =
               options.iter().map(|o| (o.clone(), o.clone())).collect();
            let select = b.native_select(
               &ctl_id,
               label,
               &saved,
               &opts,
               Action::SelectThemeParam(fname.to_owned(), spec.name.clone()),
            );
            body = b.push_div(body, b.setting(label, &var_hint, select));
         },
         ParamKind::Color { .. } => {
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
            let mut sec = b.setting(label, &var_hint, Some(row));
            if let Some(err) = theme_param_error(fname, &spec.name) {
               sec = b.push_div(sec, b.text_line(&err, 12.0, None, b.pal.text_error));
            }
            body = b.push_div(body, sec);
         },
         ParamKind::Number { min, max, .. } => {
            let range_hint = match (min, max) {
               (Some(lo), Some(hi)) => format!("{var_hint} ({lo}..{hi})"),
               _ => var_hint,
            };
            let ph = match (min, max) {
               (Some(lo), Some(hi)) => format!("{lo}..{hi}"),
               _ => "Number".to_owned(),
            };
            let input = b.text_input_theme_param(fname, &spec.name, &saved, &ph);
            let mut sec = b.setting(label, &range_hint, Some(input));
            if let Some(err) = theme_param_error(fname, &spec.name) {
               sec = b.push_div(sec, b.text_line(&err, 12.0, None, b.pal.text_error));
            }
            body = b.push_div(body, sec);
         },
      }
   }
   body = b.push_div(
      body,
      b.reset_button(
         &format!("pc-tp-reset-{fname}"),
         Action::ResetThemeParams(fname.to_owned()),
      ),
   );
   b.page_section("Theme parameters", "", body)
}
