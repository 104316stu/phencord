use std::collections::BTreeMap;

use super::*;
use crate::{
   color::Color,
   css::parse_theme_sheet,
};

fn parse_dark(css: &str) -> ElementRules {
   parse_theme_sheet(css, "test.theme.css", None, &BTreeMap::new())
      .dark
      .elements
}

#[test]
fn accepts_all_spec_selectors_and_rejects_invalid_ones() {
   let valid = [
      "#dm-list #dm",
      "#app-body > #sidebar-nav",
      "#chat-row-*",
      "#list > * > #row",
      "Avatar > div",
      "mana_gpui::components::avatar::Avatar > div",
      "div",
      "div[id]",
      "div:not([id])",
      "#x:nth-child(2)",
      "#x:first-child",
      "#x:last-child",
      "#x:nth-last-child(2)",
      "#x:nth-child(odd)",
      "#x:nth-child(even)",
      "#x:not(:first-child)",
      "#x:not(#a):not(#b)",
      "#x:hover",
      "#x svg",
      "#x > node",
      "#x::text",
      "#x::icon",
      "#x::image",
      "#x::box",
      "#x::after",
      "#x::before",
   ];
   for sel in valid {
      assert!(
         parse_selector(sel).is_ok(),
         "expected valid selector '{sel}', got {:?}",
         parse_selector(sel)
      );
   }

   let invalid = [
      "*",
      "body",
      "#app-mount",
      "Avatar",
      "dm-list",
      ".dm",
      "div#x",
      "#a + #b",
      "#a ~ #b",
      "#a img",
      "#a:focus",
      "#a:active",
      "#x > div:hover",
      "#x svg:hover",
      "#a:nth-child(2n+1)",
      "#a:nth-child(0)",
      "#a:not(#b, #c)",
      "div:nth-child(2)::text",
      "#x:first-child::icon",
   ];
   for sel in invalid {
      assert!(
         parse_selector(sel).is_err(),
         "expected rejected selector '{sel}', got {:?}",
         parse_selector(sel)
      );
   }
}

#[test]
fn accepts_all_spec_properties_and_rejects_disallowed_ones() {
   let css = r#"
:root { --panel: #16181d; --line: #53607933; }
#a {
   background: var(--panel);
   background-tint: #ffffff20;
   color: #fff;
   border: 2px solid #333;
   border-color: rgb(83 96 121 / 50%);
   border-top-width: 0;
   border-width: 1px 0;
   border-inline-width: 1dpx 2dpx;
   border-block-end-width: 3px;
   border-radius: 16px;
   border-top-left-radius: 0;
   padding: 4px 8px;
   padding-inline: 4px 8px;
   padding-inline-start: 6px;
   margin-right: -12px;
   margin-block: 2px;
   inset: 0;
   top: 100%;
   inset-block-end: 4px;
   width: 49px;
   height: 50%;
   min-width: 0;
   max-height: 10px;
   gap: 4px 8px;
   row-gap: 6px;
   column-gap: 12px;
   position: absolute;
   display: none;
   flex-direction: column;
   align-items: center;
   align-self: flex-end;
   justify-content: space-between;
   flex-wrap: wrap;
   flex-grow: 1;
   flex-shrink: 0;
   opacity: 0.5;
   overflow: hidden visible;
   overflow-y: clip;
   font-family: "DM Mono";
   font-size: 16px;
   font-weight: 500;
   line-height: 16px;
}
#a::before {
   content: "chat";
   color: #abcdef;
}
#a::after {
   content: "";
}
"#;
   let rules = parse_dark(css);
   assert!(
      rules.problems.is_empty(),
      "unexpected problems: {:?}",
      rules.problems
   );
   // #a container + derived #a::text from `color: #fff` + #a::before +
   // #a::after
   assert_eq!(rules.rules.len(), 4);
   let st = &rules.rules[0].style;
   assert_eq!(st.background, Some(Color::rgba(0x16, 0x18, 0x1D, 255)));
   assert_eq!(
      st.background_tint,
      Some(Color::rgba(0xFF, 0xFF, 0xFF, 0x20))
   );
   assert_eq!(st.border_widths.left, Some(LengthVal::DevicePx(1.0)));
   assert_eq!(st.border_widths.right, Some(LengthVal::DevicePx(2.0)));
   assert_eq!(st.border_widths.bottom, Some(LengthVal::Rem(3.0 / 16.0)));
   assert_eq!(st.corner_radii.top_left, Some(LengthVal::DevicePx(0.0)));
   assert_eq!(st.corner_radii.top_right, Some(LengthVal::Rem(1.0)));
   assert_eq!(st.padding.left, Some(LengthVal::Rem(6.0 / 16.0)));
   assert_eq!(st.margin.right, Some(LengthVal::Rem(-12.0 / 16.0)));
   assert_eq!(st.inset.top, Some(LengthVal::Fraction(1.0)));
   assert_eq!(st.width, Some(LengthVal::Rem(49.0 / 16.0)));
   assert_eq!(st.height, Some(LengthVal::Fraction(0.5)));
   assert_eq!(st.row_gap, Some(LengthVal::Rem(6.0 / 16.0)));
   assert_eq!(st.column_gap, Some(LengthVal::Rem(12.0 / 16.0)));
   assert_eq!(st.position, Some(PositionVal::Absolute));
   assert!(st.display_none);
   assert_eq!(st.flex_direction, Some(FlexDir::Column));
   assert_eq!(st.align_items, Some(AlignVal::Center));
   assert_eq!(st.align_self, Some(AlignVal::FlexEnd));
   assert_eq!(st.justify_content, Some(JustifyVal::SpaceBetween));
   assert_eq!(st.flex_wrap, Some(FlexWrapVal::Wrap));
   assert_eq!(st.flex_grow, Some(1.0));
   assert_eq!(st.flex_shrink, Some(0.0));
   assert_eq!(st.opacity, Some(0.5));
   assert_eq!(st.overflow_x, Some(OverflowVal::Hidden));
   assert_eq!(st.overflow_y, Some(OverflowVal::Clip));
   assert_eq!(rules.rules[2].style.content.as_deref(), Some("chat"));
   assert_eq!(rules.rules[3].style.content.as_deref(), Some(""));
}

#[test]
fn rejects_bad_declarations_with_exact_line_numbers_and_keeps_valid_rest() {
   let css = "\
#bad {\n\
   display: flex;\n\
   align-items: middle;\n\
   opacity: 50%;\n\
   overflow: scroll;\n\
   line-height: 1.5;\n\
   color: #fff !important;\n\
   width: calc(100%);\n\
   height: 12;\n\
   colour: #fff;\n\
   border: 1px dashed #333;\n\
   background: #112233;\n\
}\n";
   let rules = parse_dark(css);
   assert_eq!(rules.rules.len(), 1);
   assert_eq!(
      rules.rules[0].style.background,
      Some(Color::rgba(0x11, 0x22, 0x33, 255))
   );
   assert_eq!(rules.problems.len(), 10);
   assert_eq!(rules.problems[0].line, 2);
   assert_eq!(rules.problems[9].line, 11);
   assert!(
      rules.problems[0]
         .to_string()
         .starts_with("element rules: test.theme.css: line 2: ")
   );
}

#[test]
fn enforces_mode_scopes_media_queries_quickcss_and_param_substitution() {
   let theme = r#"
/**
 * @name Dual Mode
 * @param glow color #ff7a3c Glow
 * @param pad number 12 0..32 Padding
 */
:root {
   --bg-1: #0d0f14;
   --bg-3: #16181d;
   --accent: var(--param-glow);
}
.theme-light {
   --bg-3: #f2f3f5;
   #sidebar-nav {
      background: var(--bg-3);
   }
}
@media (prefers-color-scheme: dark) {
   #sidebar-nav {
      background: var(--bg-3);
      border-color: var(--accent);
   }
}
#user-panels {
   padding: 8px;
   border-color: var(--qcss-line, #222222);
}
@import "palette.css";
@layer base { #x { opacity: 0.5; } }
@media (min-width: 800px) { #x { opacity: 0.5; } }
@shader background { /* ignored cleanly */ }
"#;
   let quickcss = r#"
:root {
   --qcss-line: #46aec5;
}
#user-panels {
   border-radius: 16px;
}
"#;
   let mut overrides = BTreeMap::new();
   overrides.insert("glow".to_owned(), "#123456".to_owned());

   let sheet = parse_theme_sheet(theme, "dual.theme.css", Some(quickcss), &overrides);
   assert_eq!(sheet.params.len(), 2);
   // Dark mode gets dark surface & overridden `@param` glow color.
   assert_eq!(
      sheet.dark.semantic_colors.get("background-base-low"),
      Some(&Color::rgba(0x16, 0x18, 0x1D, 255))
   );
   assert_eq!(
      sheet.dark.semantic_colors.get("background-brand"),
      Some(&Color::rgba(0x12, 0x34, 0x56, 255))
   );
   // Light mode gets light surface without polluting dark mode.
   assert_eq!(
      sheet.light.semantic_colors.get("background-base-low"),
      Some(&Color::rgba(0xF2, 0xF3, 0xF5, 255))
   );
   // QuickCSS var reached theme rule `#user-panels`, and QuickCSS rule applied
   // after it.
   let path = [PathNode {
      id:          Some("user-panels"),
      is_div:      true,
      child_index: Some(1),
      child_count: Some(1),
   }];
   let matched = sheet.dark.elements.match_div(&path);
   let st = matched.base.expect("matched #user-panels");
   assert_eq!(st.border_color, Some(Color::rgba(0x46, 0xAE, 0xC5, 255)));
   assert_eq!(st.corner_radii.top_left, Some(LengthVal::Rem(1.0)));

   // Dark vs light element rule separation on `#sidebar-nav`.
   let nav_path = [PathNode {
      id:          Some("sidebar-nav"),
      is_div:      true,
      child_index: Some(1),
      child_count: Some(1),
   }];
   let dark_nav = sheet.dark.elements.match_div(&nav_path).base.unwrap();
   let light_nav = sheet.light.elements.match_div(&nav_path).base.unwrap();
   assert_eq!(
      dark_nav.background,
      Some(Color::rgba(0x16, 0x18, 0x1D, 255))
   );
   assert_eq!(
      dark_nav.border_color,
      Some(Color::rgba(0x12, 0x34, 0x56, 255))
   );
   assert_eq!(
      light_nav.background,
      Some(Color::rgba(0xF2, 0xF3, 0xF5, 255))
   );
   assert_eq!(light_nav.border_color, None);

   // `@import`, `@layer`, and `@media (min-width: 800px)` logged problems;
   // `@shader` did NOT.
   assert_eq!(sheet.dark.elements.problems.len(), 3);
   assert!(
      sheet
         .dark
         .elements
         .problems
         .iter()
         .all(|p| !p.message.contains("shader"))
   );
}

#[test]
fn matcher_handles_combinators_wildcards_typenames_nth_not_hover_and_text() {
   let css = r#"
#app-body > #sidebar-nav { background: #101010; }
#app-body #sidebar-nav { border-color: #202020; }
#sidebar-nav:hover { border-color: #46aec5; }
#chat-row-* { opacity: 0.9; }
#list > * > #row:nth-child(odd):not(#row-skip) { padding: 4px; }
#list > div:not([id]):nth-last-child(1) { display: none; }
Avatar > div { border-radius: 99px; }
#sidebar-nav { color: #aabbcc; }
#sidebar-nav::text { color: #ddeeff; }
"#;
   let rules = parse_dark(css);
   assert!(rules.problems.is_empty(), "{:?}", rules.problems);

   let nav_path = [
      PathNode {
         id:          Some("app-body"),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      },
      PathNode {
         id:          Some("sidebar-nav"),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(2),
      },
   ];
   let nav = rules.match_div(&nav_path);
   let base = nav.base.expect("base match");
   assert_eq!(base.background, Some(Color::rgba(0x10, 0x10, 0x10, 255)));
   assert_eq!(base.border_color, Some(Color::rgba(0x20, 0x20, 0x20, 255)));
   assert_eq!(
      nav.hover.and_then(|h| h.border_color),
      Some(Color::rgba(0x46, 0xAE, 0xC5, 255))
   );
   // Explicit `#sidebar-nav::text` came after `#sidebar-nav { color: ... }` ->
   // file order wins!
   assert_eq!(
      rules.match_text_color(&nav_path),
      Some(Color::rgba(0xDD, 0xEE, 0xFF, 255))
   );

   // Wildcard `#chat-row-*`
   let row_path = [PathNode {
      id:          Some("chat-row-42"),
      is_div:      true,
      child_index: Some(1),
      child_count: Some(1),
   }];
   assert_eq!(
      rules.match_div(&row_path).base.and_then(|s| s.opacity),
      Some(0.9)
   );

   // `#list > * > #row:nth-child(odd):not(#row-skip)`
   let odd_row = [
      PathNode {
         id:          Some("list"),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      },
      PathNode {
         id:          None,
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      },
      PathNode {
         id:          Some("row"),
         is_div:      true,
         child_index: Some(3),
         child_count: Some(5),
      },
   ];
   assert_eq!(
      rules.match_div(&odd_row).base.and_then(|s| s.padding.top),
      Some(LengthVal::Rem(0.25))
   );
   let mut even_row = odd_row;
   even_row[2].child_index = Some(2);
   assert!(rules.match_div(&even_row).base.is_none());

   // `#list > div:not([id]):nth-last-child(1)`
   let anon_last = [
      PathNode {
         id:          Some("list"),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      },
      PathNode {
         id:          None,
         is_div:      true,
         child_index: Some(4),
         child_count: Some(4),
      },
   ];
   assert!(
      rules
         .match_div(&anon_last)
         .base
         .is_some_and(|s| s.display_none)
   );

   // Component type name `Avatar > div` matches full path
   // `mana_gpui::components::avatar::Avatar`
   let avatar_div = [
      PathNode {
         id:          Some("mana_gpui::components::avatar::Avatar"),
         is_div:      false,
         child_index: None,
         child_count: None,
      },
      PathNode {
         id:          None,
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      },
   ];
   assert_eq!(
      rules
         .match_div(&avatar_div)
         .base
         .and_then(|s| s.corner_radii.top_left),
      Some(LengthVal::Rem(99.0 / 16.0))
   );
}

#[test]
fn enforces_rule_and_selector_and_content_and_problem_caps() {
   assert_eq!(MAX_RULES_PER_MODE, 4096);
   assert_eq!(MAX_SELECTOR_BYTES, 1024);
   assert_eq!(MAX_CONTENT_BYTES, 200);
   assert_eq!(MAX_PROBLEMS_PER_MODE, 100);

   let huge_sel = format!(
      "#{} {{ opacity: 0.5; }}",
      "a".repeat(MAX_SELECTOR_BYTES + 10)
   );
   let r_sel = parse_dark(&huge_sel);
   assert!(r_sel.rules.is_empty());
   assert_eq!(r_sel.problems.len(), 1);

   let huge_content = format!(
      "#x::before {{ content: \"{}\"; }}",
      "x".repeat(MAX_CONTENT_BYTES + 5)
   );
   let r_cnt = parse_dark(&huge_content);
   assert!(r_cnt.rules.is_empty());
   assert_eq!(r_cnt.problems.len(), 1);

   let mut many = String::new();
   for i in 0..(MAX_RULES_PER_MODE + 20) {
      many.push_str(&format!("#r{i} {{ opacity: 0.5; }}\n"));
   }
   let r_cap = parse_dark(&many);
   assert_eq!(r_cap.rules.len(), MAX_RULES_PER_MODE);
   assert_eq!(r_cap.problems.len(), 1);

   let mut many_bad = String::new();
   for i in 0..(MAX_PROBLEMS_PER_MODE + 30) {
      many_bad.push_str(&format!(".bad{i} {{ opacity: 0.5; }}\n"));
   }
   let r_prob = parse_dark(&many_bad);
   assert_eq!(r_prob.problems.len(), MAX_PROBLEMS_PER_MODE);
}

#[test]
fn dark_and_light_palette_aliases_step_opposite_directions() {
   let css = r#"
:root {
   --bg-3: #20222a;
   --accent: #5865f2;
   --radius-scale: 1.5;
}
.theme-light {
   --bg-3: #e8eaed;
   --accent: #eef0f5;
}
"#;
   let sheet = parse_theme_sheet(css, "alias.theme.css", None, &BTreeMap::new());
   assert!(!sheet.dark.semantic_colors.contains_key("radius-scale"));
   let dark_base = sheet.dark.semantic_colors["background-base-low"];
   let dark_elev = sheet.dark.semantic_colors["background-surface-highest"];
   assert!(dark_elev.relative_luminance() > dark_base.relative_luminance());

   let light_base = sheet.light.semantic_colors["background-base-low"];
   let light_elev = sheet.light.semantic_colors["background-surface-highest"];
   assert!(light_elev.relative_luminance() < light_base.relative_luminance());

   // Light accent gets dark contrasting text; dark/mid blurple gets white text.
   assert_eq!(
      sheet.dark.semantic_colors["control-primary-text-default"],
      Color::rgba(255, 255, 255, 255)
   );
   assert_eq!(
      sheet.light.semantic_colors["control-primary-text-default"],
      Color::rgba(0x11, 0x12, 0x14, 255)
   );
}

#[test]
fn classifies_visual_refresh_and_enforces_case_sensitive_tags_and_conflicts() {
   assert_eq!(
      classify_token_selector(".visual-refresh.theme-dark"),
      Some(TokenScope::Dark)
   );
   assert_eq!(
      classify_token_selector("  .VISUAL-REFRESH\t\n.theme-dark "),
      Some(TokenScope::Dark)
   );
   assert_eq!(
      classify_token_selector(".visual-refresh   .theme-dark"),
      Some(TokenScope::Dark)
   );
   assert_eq!(
      classify_token_selector(".visual-refresh.theme-darker"),
      Some(TokenScope::Dark)
   );
   assert_eq!(
      classify_token_selector(".visual-refresh .theme-darker"),
      Some(TokenScope::Dark)
   );
   assert_eq!(
      classify_token_selector(".visual-refresh.theme-midnight"),
      Some(TokenScope::Dark)
   );
   assert_eq!(
      classify_token_selector(".visual-refresh .theme-midnight"),
      Some(TokenScope::Dark)
   );
   assert_eq!(
      classify_token_selector(".visual-refresh.theme-light"),
      Some(TokenScope::Light)
   );
   assert_eq!(
      classify_token_selector(".Visual-Refresh  .Theme-Light"),
      Some(TokenScope::Light)
   );
   assert_eq!(
      classify_token_selector(".visual-refresh"),
      Some(TokenScope::Root)
   );

   for cap in ["Div > div", "Svg > div", "Node > div", "Img > div"] {
      let sel = parse_selector(cap).expect("capitalized component type");
      assert!(matches!(sel.segments[0].kind, SegmentKind::TypeName(_)));
   }
   assert!(matches!(
      parse_selector("div").unwrap().segments[0].kind,
      SegmentKind::Div { has_id: None }
   ));
   assert!(matches!(
      parse_selector("svg").unwrap().segments[0].kind,
      SegmentKind::Svg
   ));
   assert!(matches!(
      parse_selector("node").unwrap().segments[0].kind,
      SegmentKind::Node
   ));
   assert!(parse_selector("img").is_err());
   assert!(parse_selector("#x:not(#a>b)").is_err());
   assert!(parse_selector("div[id]:not([id])").is_err());
   assert!(parse_selector("div:not([id])[id]").is_err());
}

#[test]
fn parses_quoted_content_escapes_and_allows_calc_or_important_inside_quotes() {
   let css = r#"
#a::before { content: "calc(100%)"; }
#b::before { content: "hello !important"; }
#c::before { content: "a\"b"; }
#d::before { content: "\2022  hi"; }
#e::before { content: "\000041B"; }
#f::before { content: "\41\42"; }
#g::before { content: "\0"; }
#h::before { content: "\D800"; }
#i::before { content: "\FFFFFF"; }
#j { font-family: "Calc(1) !important"; }
#bad1::before { content: "a" "b"; }
#bad2::before { content: "hello" !important; }
#bad3 { font-family: "Inter" !important; }
"#;
   let rules = parse_dark(css);
   assert_eq!(rules.rules.len(), 10, "{:?}", rules.rules);
   assert_eq!(rules.rules[0].style.content.as_deref(), Some("calc(100%)"));
   assert_eq!(
      rules.rules[1].style.content.as_deref(),
      Some("hello !important")
   );
   assert_eq!(rules.rules[2].style.content.as_deref(), Some("a\"b"));
   assert_eq!(rules.rules[3].style.content.as_deref(), Some("\u{2022} hi"));
   assert_eq!(rules.rules[4].style.content.as_deref(), Some("AB"));
   assert_eq!(rules.rules[5].style.content.as_deref(), Some("AB"));
   assert_eq!(rules.rules[6].style.content.as_deref(), Some("\u{FFFD}"));
   assert_eq!(rules.rules[7].style.content.as_deref(), Some("\u{FFFD}"));
   assert_eq!(rules.rules[8].style.content.as_deref(), Some("\u{FFFD}"));
   assert_eq!(
      rules.rules[9].style.font_family.as_deref(),
      Some("Calc(1) !important")
   );
   assert_eq!(rules.problems.len(), 3, "{:?}", rules.problems);
}

#[test]
fn quickcss_overrides_same_property_and_negations_filter_correctly() {
   let theme = r#"
#user-panels { padding: 8px; }
#item-*:not(#item-skip) { opacity: 0.5; }
#item:not(:first-child) { margin-top: 4px; }
"#;
   let quickcss = "#user-panels { padding: 20px; }";
   let sheet = parse_theme_sheet(theme, "m.theme.css", Some(quickcss), &BTreeMap::new());
   assert!(sheet.dark.elements.problems.is_empty());

   let pad = sheet
      .dark
      .elements
      .match_div(&[PathNode {
         id:          Some("user-panels"),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      }])
      .base
      .and_then(|s| s.padding.top);
   assert_eq!(pad, Some(LengthVal::Rem(20.0 / 16.0)));

   let skip = [PathNode {
      id:          Some("item-skip"),
      is_div:      true,
      child_index: Some(1),
      child_count: Some(2),
   }];
   let keep = [PathNode {
      id:          Some("item-keep"),
      is_div:      true,
      child_index: Some(1),
      child_count: Some(2),
   }];
   assert!(sheet.dark.elements.match_div(&skip).base.is_none());
   assert_eq!(
      sheet
         .dark
         .elements
         .match_div(&keep)
         .base
         .and_then(|s| s.opacity),
      Some(0.5)
   );

   let first = [PathNode {
      id:          Some("item"),
      is_div:      true,
      child_index: Some(1),
      child_count: Some(3),
   }];
   let second = [PathNode {
      id:          Some("item"),
      is_div:      true,
      child_index: Some(2),
      child_count: Some(3),
   }];
   assert!(sheet.dark.elements.match_div(&first).base.is_none());
   assert_eq!(
      sheet
         .dark
         .elements
         .match_div(&second)
         .base
         .and_then(|s| s.margin.top),
      Some(LengthVal::Rem(4.0 / 16.0))
   );
}

#[test]
fn indexed_text_rules_keep_file_order_and_derived_icon_reports_cap() {
   let css = r#"
#outer::text { color: #111111; }
#inner::text { color: #222222; }
#outer::text { color: #333333; }
"#;
   let rules = parse_dark(css);
   let path = [
      PathNode {
         id:          Some("outer"),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      },
      PathNode {
         id:          Some("inner"),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      },
   ];
   assert_eq!(
      rules.match_text_color(&path),
      Some(Color::rgba(0x33, 0x33, 0x33, 255))
   );

   // Fill to MAX_RULES_PER_MODE - 1, then add an `svg { color: ... }` whose
   // derived `Icon` rule hits the 4096 cap.
   let mut css_cap = String::new();
   for i in 0..(MAX_RULES_PER_MODE - 1) {
      css_cap.push_str(&format!("#r{i} {{ opacity: 0.5; }}\n"));
   }
   css_cap.push_str("#last svg { color: #ffffff; }\n");
   let capped = parse_dark(&css_cap);
   assert_eq!(capped.rules.len(), MAX_RULES_PER_MODE);
   assert_eq!(capped.problems.len(), 1);
   assert!(capped.problems[0].message.contains("4096"));
}

#[test]
fn rejects_child_position_on_all_painted_parts_including_earlier_segments() {
   let invalid = [
      "#a:first-child::text",
      "#a:last-child::icon",
      "#a:nth-child(2)::image",
      "#a:nth-last-child(1)::box",
      "#a:not(:first-child)::text",
      "#a:first-child #b::text",
      "#a:last-child > #b::icon",
      "#a:nth-child(odd) #b::image",
      "#a:nth-last-child(2) > #b::box",
      "#a:not(:last-child) #b::box",
   ];
   for sel in invalid {
      assert!(
         parse_selector(sel).is_err(),
         "expected painted-part child-position rejection for '{sel}'"
      );
   }
}

#[test]
fn isolates_per_surface_hook_predicates() {
   let box_only = parse_dark("#card::box { background: #112233; }");
   assert!(box_only.has_any_rules());
   assert!(box_only.needs_paint_quad_hook());
   assert!(!box_only.needs_paint_glyph_hook());
   assert!(!box_only.needs_paint_svg_hook());
   assert!(!box_only.needs_svg_layout_hook());
   assert!(!box_only.needs_paint_image_hook());
   assert!(!box_only.needs_node_hook());
   assert!(!box_only.needs_div_hook());
   assert!(!box_only.needs_text_hook());
   assert!(box_only.has_painted_part_rules());
   assert!(!box_only.has_svg_or_node_rules());

   let img_only = parse_dark("#pic::image { opacity: 0.5; }");
   assert!(img_only.has_any_rules());
   assert!(img_only.needs_paint_image_hook());
   assert!(!img_only.needs_paint_quad_hook());
   assert!(!img_only.needs_paint_glyph_hook());
   assert!(!img_only.needs_paint_svg_hook());
   assert!(!img_only.needs_svg_layout_hook());
   assert!(!img_only.needs_node_hook());
   assert!(!img_only.needs_div_hook());
   assert!(!img_only.needs_text_hook());

   let icon_only = parse_dark("#btn::icon { color: #ff0000; }");
   assert!(icon_only.has_any_rules());
   assert!(icon_only.needs_paint_svg_hook());
   assert!(!icon_only.needs_svg_layout_hook());
   assert!(!icon_only.needs_paint_image_hook());
   assert!(!icon_only.needs_paint_quad_hook());
   assert!(!icon_only.needs_paint_glyph_hook());
   assert!(!icon_only.needs_node_hook());
   assert!(!icon_only.needs_div_hook());

   let svg_layout_only = parse_dark("#btn svg { width: 20px; }");
   assert!(svg_layout_only.has_any_rules());
   assert!(svg_layout_only.needs_svg_layout_hook());
   assert!(!svg_layout_only.needs_paint_svg_hook());
   assert!(!svg_layout_only.needs_paint_image_hook());
   assert!(!svg_layout_only.needs_paint_quad_hook());
   assert!(!svg_layout_only.needs_paint_glyph_hook());
   assert!(!svg_layout_only.needs_node_hook());
   assert!(svg_layout_only.has_svg_or_node_rules());

   // Non-positional `svg { color }` drives both layout and paint_svg hooks;
   // positional ancestor `svg { color }` stays layout-only.
   let svg_color = parse_dark("#btn svg { color: #00ff00; }");
   assert!(svg_color.needs_svg_layout_hook());
   assert!(svg_color.needs_paint_svg_hook());
   let svg_pos_color = parse_dark("#btn:first-child svg { color: #00ff00; }");
   assert!(svg_pos_color.needs_svg_layout_hook());
   assert!(!svg_pos_color.needs_paint_svg_hook());

   let node_only = parse_dark("#wrap > node { gap: 4px; }");
   assert!(node_only.has_any_rules());
   assert!(node_only.needs_node_hook());
   assert!(!node_only.needs_svg_layout_hook());
   assert!(!node_only.needs_paint_svg_hook());
   assert!(!node_only.needs_paint_image_hook());
   assert!(!node_only.needs_paint_quad_hook());
   assert!(!node_only.needs_paint_glyph_hook());
   assert!(!node_only.needs_div_hook());

   let text_only = parse_dark("#msg::text { color: #abcdef; }");
   assert!(text_only.has_any_rules());
   assert!(text_only.needs_paint_glyph_hook());
   assert!(text_only.needs_text_hook());
   assert!(!text_only.needs_div_hook());
   assert!(!text_only.needs_paint_svg_hook());
   assert!(!text_only.needs_svg_layout_hook());
   assert!(!text_only.needs_paint_image_hook());
   assert!(!text_only.needs_paint_quad_hook());
   assert!(!text_only.needs_node_hook());
}

#[test]
fn matches_phase2_icon_image_box_svg_and_node_in_file_order() {
   let node = |id| {
      PathNode {
         id:          Some(id),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      }
   };
   let leaf = PathNode {
      id:          None,
      is_div:      false,
      child_index: None,
      child_count: None,
   };

   // `match_icon_color`: bare, derived descendant, derived child, explicit
   // override.
   let icon_css = r#"
svg { color: #010101; }
#outer svg { color: #111111; }
#outer > svg { color: #222222; }
#inner::icon { color: #333333; }
#outer::icon { color: #444444; }
"#;
   let icon_rules = parse_dark(icon_css);
   assert!(icon_rules.problems.is_empty());
   // `#outer::icon` is last in file order, beating `#inner::icon` and derived
   // `svg`.
   assert_eq!(
      icon_rules.match_icon_color(&[node("outer"), node("inner")]),
      Some(Color::rgba(0x44, 0x44, 0x44, 255))
   );
   assert_eq!(
      icon_rules.match_icon_color(&[node("other")]),
      Some(Color::rgba(0x01, 0x01, 0x01, 255))
   );

   let child_svg = parse_dark("#outer > svg { color: #aa0000; }");
   assert_eq!(
      child_svg.match_icon_color(&[node("outer")]),
      Some(Color::rgba(0xAA, 0x00, 0x00, 255))
   );
   assert_eq!(
      child_svg.match_icon_color(&[node("outer"), node("inner")]),
      None
   );

   // `match_image_style`: file-order merge across ancestor prefixes.
   let img_rules = parse_dark(
      r#"
#outer::image { border-radius: 8px; opacity: 0.4; }
#inner::image { border-radius: 16px; }
#outer::image { opacity: 0.9; }
"#,
   );
   let img_st = img_rules
      .match_image_style(&[node("outer"), node("inner")])
      .expect("matched image");
   assert_eq!(img_st.corner_radii.top_left, Some(LengthVal::Rem(1.0)));
   assert_eq!(img_st.opacity, Some(0.9));
   assert!(img_rules.match_image_style(&[node("other")]).is_none());

   // `match_box_style`: file-order merge across ancestor prefixes.
   let box_rules = parse_dark(
      r#"
#outer::box { background: #111111; border-color: #aaaaaa; }
#inner::box { background: #222222; }
#outer::box { background: #333333; }
"#,
   );
   let box_st = box_rules
      .match_box_style(&[node("outer"), node("inner")])
      .expect("matched box");
   assert_eq!(box_st.background, Some(Color::rgba(0x33, 0x33, 0x33, 255)));
   assert_eq!(
      box_st.border_color,
      Some(Color::rgba(0xAA, 0xAA, 0xAA, 255))
   );

   // `match_svg_layout`: descendant vs direct child vs bare.
   let svg_rules = parse_dark(
      r#"
#outer svg { width: 12px; opacity: 0.6; }
#outer > svg { width: 24px; }
#other svg { height: 16px; }
"#,
   );
   let direct_svg = svg_rules
      .match_svg_layout(&[node("outer"), leaf])
      .expect("direct svg");
   assert_eq!(direct_svg.width, Some(LengthVal::Rem(24.0 / 16.0)));
   assert_eq!(direct_svg.opacity, Some(0.6));
   let nested_svg = svg_rules
      .match_svg_layout(&[node("outer"), node("mid"), leaf])
      .expect("nested svg");
   assert_eq!(nested_svg.width, Some(LengthVal::Rem(12.0 / 16.0)));
   assert_eq!(nested_svg.opacity, Some(0.6));
   assert_eq!(nested_svg.height, None);

   // `match_node_layout`: exact parent `#id` lookup for `>` and descendant
   // fallback.
   let node_rules = parse_dark(
      r#"
#outer node { row-gap: 4px; }
#outer > node { column-gap: 8px; }
#inner > node { padding: 16px; }
"#,
   );
   let direct_node = node_rules
      .match_node_layout(&[node("outer"), leaf])
      .expect("direct node");
   assert_eq!(direct_node.row_gap, Some(LengthVal::Rem(0.25)));
   assert_eq!(direct_node.column_gap, Some(LengthVal::Rem(0.5)));
   assert_eq!(direct_node.padding.top, None);

   let nested_node = node_rules
      .match_node_layout(&[node("outer"), node("inner"), leaf])
      .expect("nested node");
   assert_eq!(nested_node.row_gap, Some(LengthVal::Rem(0.25)));
   assert_eq!(nested_node.column_gap, None);
   assert_eq!(nested_node.padding.top, Some(LengthVal::Rem(1.0)));
}

#[test]
fn match_glyph_color_suppresses_derived_color_on_hover_color_but_keeps_explicit_text() {
   let node = |id| {
      PathNode {
         id:          Some(id),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      }
   };

   // `#outer:hover { color }` suppresses derived `#outer { color }` on itself
   // and on descendants.
   let suppressed = parse_dark(
      r#"
#outer { color: #111111; }
#outer:hover { color: #00ff00; }
"#,
   );
   assert!(suppressed.rules[1].derived_from_container);
   assert_eq!(suppressed.match_glyph_color(&[node("outer")]), None);
   assert_eq!(
      suppressed.match_glyph_color(&[node("outer"), node("inner")]),
      None
   );

   // Hover without `color` does NOT suppress derived container color.
   let border_hover = parse_dark(
      r#"
#outer { color: #222222; }
#outer:hover { border-color: #00ff00; }
"#,
   );
   assert_eq!(
      border_hover.match_glyph_color(&[node("outer"), node("inner")]),
      Some(Color::rgba(0x22, 0x22, 0x22, 255))
   );

   // Child's own derived color still applies when only ancestor has `:hover {
   // color }`.
   let child_derived = parse_dark(
      r#"
#outer { color: #111111; }
#outer:hover { color: #00ff00; }
#inner { color: #333333; }
"#,
   );
   assert_eq!(
      child_derived.match_glyph_color(&[node("outer"), node("inner")]),
      Some(Color::rgba(0x33, 0x33, 0x33, 255))
   );

   // Child's `:hover { color }` suppresses child's derived color, falling back
   // to ancestor's non-hover derived color.
   let child_suppressed = parse_dark(
      r#"
#outer { color: #444444; }
#inner { color: #555555; }
#inner:hover { color: #00ff00; }
"#,
   );
   assert_eq!(
      child_suppressed.match_glyph_color(&[node("outer"), node("inner")]),
      Some(Color::rgba(0x44, 0x44, 0x44, 255))
   );

   // Explicit `::text` always applies even when `:hover { color }` is present
   // (both before and after derived rules).
   let explicit_before = parse_dark(
      r#"
#outer::text { color: #666666; }
#outer { color: #777777; }
#outer:hover { color: #00ff00; }
"#,
   );
   assert!(!explicit_before.rules[0].derived_from_container);
   assert_eq!(
      explicit_before.match_glyph_color(&[node("outer")]),
      Some(Color::rgba(0x66, 0x66, 0x66, 255))
   );

   let explicit_after = parse_dark(
      r#"
#outer { color: #777777; }
#outer:hover { color: #00ff00; }
#outer::text { color: #888888; }
"#,
   );
   assert_eq!(
      explicit_after.match_glyph_color(&[node("outer"), node("inner")]),
      Some(Color::rgba(0x88, 0x88, 0x88, 255))
   );
}

#[test]
fn parses_generic_type_combinators_and_reports_unknown_pseudo_elements() {
   let generic = parse_selector("Hosted<Avatar> > div").expect("generic type child selector");
   assert_eq!(generic.segments.len(), 2);
   assert_eq!(
      generic.segments[0].kind,
      SegmentKind::TypeName("Hosted<Avatar>".to_owned())
   );
   assert_eq!(generic.segments[1].kind, SegmentKind::Div { has_id: None });
   assert_eq!(generic.segments[1].combinator, Some(Combinator::Child));

   let tight = parse_selector("Hosted<Avatar>>div").expect("generic without spaces");
   assert_eq!(tight, generic);

   let nested = parse_selector("Outer<Inner<T>> > #card").expect("nested generic selector");
   assert_eq!(
      nested.segments[0].kind,
      SegmentKind::TypeName("Outer<Inner<T>>".to_owned())
   );
   assert!(parse_selector("Hosted<Avatar>").is_err());
   assert!(parse_selector("Hosted<Avatar").is_err());
   assert!(parse_selector("Hosted<Avatar > div").is_err());

   // Leading `<` inside `#id` remains accepted.
   assert!(parse_selector("#foo<bar").is_ok());

   for sel in ["div::unknown", "svg::unknown", "node::unknown"] {
      let err = parse_selector(sel).expect_err("unknown pseudo-element must fail");
      assert!(
         err.contains("pseudo-element") && err.contains("::unknown"),
         "unexpected error for '{sel}': {err}"
      );
   }
   let empty_err = parse_selector("div::").expect_err("empty pseudo-element must fail");
   assert!(
      empty_err.contains("invalid pseudo-element"),
      "unexpected error for 'div::': {empty_err}"
   );
   assert!(parse_selector("div::sub::Comp > div").is_ok());
   assert!(parse_selector("svg::Icon > div").is_ok());
}

#[test]
fn merges_split_before_after_rules_and_gates_child_pos_on_is_div() {
   let node = |id, is_div, idx, count| {
      PathNode {
         id: Some(id),
         is_div,
         child_index: idx,
         child_count: count,
      }
   };

   let split = parse_dark(
      r#"
#x::before { content: "hi"; }
#x::before { color: #ff0000; }
#x::after { color: #00ff00; }
#x::after { content: "!"; }
"#,
   );
   assert!(split.problems.is_empty(), "{:?}", split.problems);
   assert!(split.needs_div_hook());
   let matched = split.match_div(&[node("x", true, Some(1), Some(1))]);
   let before = matched.before.expect("merged ::before");
   assert_eq!(before.content.as_deref(), Some("hi"));
   assert_eq!(before.color, Some(Color::rgba(0xFF, 0x00, 0x00, 255)));
   let after = matched.after.expect("merged ::after");
   assert_eq!(after.content.as_deref(), Some("!"));
   assert_eq!(after.color, Some(Color::rgba(0x00, 0xFF, 0x00, 255)));

   // QuickCSS style override merges onto the theme's `::before` rule.
   let qcss_sheet = parse_theme_sheet(
      r#"#x::before { content: "☾"; color: #ffffff; }"#,
      "t.theme.css",
      Some(r#"#x::before { color: #123456; }"#),
      &BTreeMap::new(),
   );
   let q_before = qcss_sheet
      .dark
      .elements
      .match_div(&[node("x", true, Some(1), Some(1))])
      .before
      .expect("quickcss-merged ::before");
   assert_eq!(q_before.content.as_deref(), Some("☾"));
   assert_eq!(q_before.color, Some(Color::rgba(0x12, 0x34, 0x56, 255)));

   // Without any matching `content`, `::before` is not emitted and does not
   // request the `Div` layout hook.
   let no_content = parse_dark("#x::before { color: #ff0000; }");
   assert!(no_content.problems.is_empty());
   assert!(!no_content.needs_div_hook());
   assert!(
      no_content
         .match_div(&[node("x", true, Some(1), Some(1))])
         .before
         .is_none()
   );

   // Child-position pseudo-classes never match `is_div: false`, even when the
   // caller supplies `child_index`/`child_count`.
   let non_div = [node("x", false, Some(1), Some(1))];
   let is_div = [node("x", true, Some(1), Some(1))];
   for sel in [
      "#x:first-child",
      "#x:last-child",
      "#x:nth-child(1)",
      "#x:nth-last-child(1)",
   ] {
      let parsed = parse_selector(sel).expect("valid positional selector");
      assert!(!selector_matches(&parsed, &non_div), "{sel}");
      assert!(selector_matches(&parsed, &is_div), "{sel}");
   }
   let not_first = parse_selector("#x:not(:first-child)").unwrap();
   assert!(selector_matches(&not_first, &non_div));
   assert!(!selector_matches(&not_first, &is_div));
}

#[test]
fn parses_font_family_fallback_lists() {
   let css = r#"
#a::before { content: "1"; font-family: "DM Mono", monospace; }
#b::before { content: "2"; font-family: 'Inter', sans-serif; }
#c::before { content: "3"; font-family: 'Inter'; }
#d::before { content: "4"; font-family: gg sans; }
#e::before { content: "5"; font-family: gg sans, Arial, sans-serif; }
#f::before { content: "6"; font-family: "Foo, Bar", monospace; }
#g::before { content: "7"; font-family: "", "DM Mono", monospace; }
#h::before { content: "8"; font-family: , monospace; }
#i::before { content: "9"; font-family: "Foo\"Bar", monospace; }
#bad1::before { content: "x"; font-family: ""; }
#bad2::before { content: "y"; font-family: , , ; }
"#;
   let rules = parse_dark(css);
   assert_eq!(rules.rules[0].style.font_family.as_deref(), Some("DM Mono"));
   assert_eq!(rules.rules[1].style.font_family.as_deref(), Some("Inter"));
   assert_eq!(rules.rules[2].style.font_family.as_deref(), Some("Inter"));
   assert_eq!(rules.rules[3].style.font_family.as_deref(), Some("gg sans"));
   assert_eq!(rules.rules[4].style.font_family.as_deref(), Some("gg sans"));
   assert_eq!(
      rules.rules[5].style.font_family.as_deref(),
      Some("Foo, Bar")
   );
   assert_eq!(rules.rules[6].style.font_family.as_deref(), Some("DM Mono"));
   assert_eq!(
      rules.rules[7].style.font_family.as_deref(),
      Some("monospace")
   );
   assert_eq!(
      rules.rules[8].style.font_family.as_deref(),
      Some("Foo\\\"Bar")
   );
   assert_eq!(rules.problems.len(), 2, "{:?}", rules.problems);
}

#[test]
fn rejects_too_many_selector_segments_and_memoizes_descendant_backtracking() {
   use std::time::Instant;

   let too_long = std::iter::repeat_n("div", MAX_SELECTOR_SEGMENTS + 1)
      .collect::<Vec<_>>()
      .join(" ");
   let err = parse_selector(&too_long).expect_err("over-limit segment count must fail");
   assert!(
      err.contains(&MAX_SELECTOR_SEGMENTS.to_string()),
      "unexpected error: {err}"
   );

   let mut parts = vec!["#missing"];
   parts.extend(std::iter::repeat_n("*", 24));
   parts.push("#target");
   let sel = parse_selector(&parts.join(" ")).expect("26 segments fits limit");

   let mut path = vec![
      PathNode {
         id:          None,
         is_div:      true,
         child_index: None,
         child_count: None,
      };
      48
   ];
   path[47].id = Some("target");

   let t0 = Instant::now();
   assert!(!selector_matches(&sel, &path));
   assert!(
      t0.elapsed().as_millis() < 1000,
      "memoized selector match took too long: {:?}",
      t0.elapsed()
   );

   // Deep path (> 64 nodes) exercises Heap bitset fallback cleanly.
   let mut deep = vec![
      PathNode {
         id:          None,
         is_div:      true,
         child_index: None,
         child_count: None,
      };
      80
   ];
   deep[79].id = Some("target");
   assert!(!selector_matches(&sel, &deep));
   deep[10].id = Some("missing");
   assert!(selector_matches(&sel, &deep));
}

#[test]
fn positional_container_color_does_not_derive_text_rule_or_glyph_hook() {
   let node = |id, idx, count| {
      PathNode {
         id:          Some(id),
         is_div:      true,
         child_index: idx,
         child_count: count,
      }
   };

   let first = parse_dark("#list > #row:first-child { color: #ff0000; }");
   assert!(first.problems.is_empty(), "{:?}", first.problems);
   assert!(!first.needs_paint_glyph_hook());
   assert!(!first.needs_text_hook());
   assert!(first.needs_div_hook());
   assert_eq!(
      first
         .match_div(&[
            node("list", Some(1), Some(1)),
            node("row", Some(1), Some(2))
         ])
         .base
         .and_then(|s| s.color),
      Some(Color::rgba(0xFF, 0x00, 0x00, 255))
   );

   let not_first = parse_dark("#list > #row:not(:first-child) { color: #ff0000; }");
   assert!(not_first.problems.is_empty(), "{:?}", not_first.problems);
   assert!(!not_first.needs_paint_glyph_hook());
   assert!(!not_first.needs_text_hook());
   assert_eq!(
      not_first.match_glyph_color(&[node("list", None, None), node("row", None, None)]),
      None
   );
}

#[test]
fn parses_pseudo_content_url_and_object_fit_and_rejects_invalid_targets() {
   let css = r#"
#a::before {
   content: url("backgrounds/new-year/panel.webp");
   position: absolute; left: 0; top: -10px; width: 100%; height: 26px;
   object-fit: cover;
}
#b::after {
   content: url('backgrounds/snow.png');
   object-fit: contain;
}
#c::before {
   content: URL(backgrounds/tree.jpg);
   object-fit: FILL;
}
#d::before {
   content: "url(literal-text)";
}
#override::before { content: "text-first"; }
#override::before { content: url("backgrounds/wins.png"); }
#override2::before { content: url("backgrounds/first.png"); }
#override2::before { content: "text-wins"; }
"#;
   let rules = parse_dark(css);
   assert!(rules.problems.is_empty(), "{:?}", rules.problems);
   assert_eq!(
      rules.rules[0].style.content_image.as_deref(),
      Some("backgrounds/new-year/panel.webp")
   );
   assert_eq!(rules.rules[0].style.content, None);
   assert_eq!(rules.rules[0].style.object_fit, Some(ObjectFitVal::Cover));
   assert_eq!(
      rules.rules[1].style.content_image.as_deref(),
      Some("backgrounds/snow.png")
   );
   assert_eq!(rules.rules[1].style.object_fit, Some(ObjectFitVal::Contain));
   assert_eq!(
      rules.rules[2].style.content_image.as_deref(),
      Some("backgrounds/tree.jpg")
   );
   assert_eq!(rules.rules[2].style.object_fit, Some(ObjectFitVal::Fill));
   assert_eq!(
      rules.rules[3].style.content.as_deref(),
      Some("url(literal-text)")
   );
   assert_eq!(rules.rules[3].style.content_image, None);

   let node = |id| {
      [PathNode {
         id:          Some(id),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      }]
   };
   assert!(rules.match_div(&node("a")).before.is_none());
   assert_eq!(
      rules.match_div(&node("d")).before.and_then(|s| s.content),
      Some("url(literal-text)".to_owned())
   );
   assert!(rules.match_div(&node("override")).before.is_none());
   assert_eq!(
      rules
         .match_div(&node("override2"))
         .before
         .and_then(|s| s.content),
      Some("text-wins".to_owned())
   );

   let bad_css = r#"
#box { content: url("backgrounds/a.png"); }
#box:hover { content: url("backgrounds/a.png"); }
#box::image { content: url("backgrounds/a.png"); }
#box::box { content: url("backgrounds/a.png"); }
#box::text { content: url("backgrounds/a.png"); }
#box::icon { content: url("backgrounds/a.png"); }
#box svg { content: url("backgrounds/a.png"); }
#box > node { content: url("backgrounds/a.png"); }
#box { object-fit: cover; }
#box:hover { object-fit: cover; }
#box::image { object-fit: cover; }
#bad1::before { content: url(); }
#bad2::before { content: url(""); }
#bad4::before { content: url(a.png b.png); }
#bad5::before { content: url("a.png") "x"; }
#bad6::before { content: "x"; object-fit: scale-down; }
#bad7::before { content: "x"; object-fit: none; }
"#;
   let bad = parse_dark(bad_css);
   assert_eq!(bad.problems.len(), 17, "{:?}", bad.problems);

   // Mismatched quotes inside url() also produce a rule error.
   let unclosed = parse_dark(r#"#bad3::before { content: url("a.png'); }"#);
   assert_eq!(unclosed.problems.len(), 1, "{:?}", unclosed.problems);

   // Deduplicated warning: same missing image referenced across multiple rules
   // and both modes produces exactly one warning per failing file.
   let dir = std::env::temp_dir().join(format!("phencord-elem-warn-dedup-{}", std::process::id()));
   let _ = std::fs::remove_dir_all(&dir);
   let paths = phencord_common::PhencordPaths::from_root(dir.clone());
   paths.ensure_dirs().unwrap();
   let mut sheet = parse_theme_sheet(
      r#"
#a::before { content: url("backgrounds/missing.png"); }
#a::after { content: url("backgrounds/missing.png"); }
#b::before { content: url("backgrounds/other-missing.webp"); }
"#,
      "dedup.theme.css",
      None,
      &Default::default(),
   );
   let mut cache = std::collections::HashMap::new();
   let mut warned = Vec::new();
   super::images::resolve_rules_images_with(
      &mut sheet.dark.elements,
      &paths,
      &mut cache,
      &mut |raw, _| {
         warned.push(raw.to_owned());
      },
   );
   super::images::resolve_rules_images_with(
      &mut sheet.light.elements,
      &paths,
      &mut cache,
      &mut |raw, _| {
         warned.push(raw.to_owned());
      },
   );
   assert_eq!(
      warned,
      vec![
         "backgrounds/missing.png".to_owned(),
         "backgrounds/other-missing.webp".to_owned(),
      ],
      "each failing file must log exactly one warning across all rules and both modes"
   );
   let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parses_phencord_effect_snow_and_rejects_invalid_values_targets_and_missing_image() {
   let css = r#"
#user-panels-card::before {
   content: url("backgrounds/new-year/snow-card.webp");
   position: absolute; left: 0; right: 0; top: -14px; height: 26px;
   -phencord-effect: snow;
}
#rail-guild::after {
   content: url("backgrounds/new-year/snow-guild.webp");
   -phencord-effect: SNOW;
}
#composer-scroller::after {
   content: url("backgrounds/new-year/snowman.webp");
   -phencord-effect: snowman;
}
#over::before {
   content: url("backgrounds/new-year/snow-card.webp");
   -phencord-effect: snow;
}
#over::before {
   content: "plain text";
}
"#;
   let mut rules = parse_dark(css);
   assert!(rules.problems.is_empty(), "{:?}", rules.problems);
   assert_eq!(rules.rules[0].style.effect, Some(PseudoEffect::Snow));
   assert_eq!(rules.rules[1].style.effect, Some(PseudoEffect::Snow));
   assert_eq!(rules.rules[2].style.effect, Some(PseudoEffect::Snowman));
   assert!(
      !rules.has_snow_effect(),
      "unresolved image is not renderable"
   );

   // Simulate load-time resolution, first of the snowman. He is no snow.
   rules.rules[2].style.content_image_path = Some("/abs/snowman.webp".to_owned());
   assert!(!rules.has_snow_effect());
   rules.rules[0].style.content_image_path = Some("/abs/snow-card.webp".to_owned());
   assert!(rules.has_snow_effect());

   let node = |id| {
      [PathNode {
         id:          Some(id),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      }]
   };
   let over = rules.match_div(&node("over")).before.expect("merged");
   assert_eq!(over.content.as_deref(), Some("plain text"));
   assert_eq!(over.content_image, None);
   assert_eq!(over.effect, None, "text content must clear snow effect");

   let bad_css = r#"
#a::before { content: url("backgrounds/a.png"); -phencord-effect: rain; }
#b::before { content: url("backgrounds/a.png"); -phencord-effect: none; }
#c::before { -phencord-effect: snow; }
#d::after { content: "text"; -phencord-effect: snow; }
#e::before { content: url("backgrounds/a.png"); -phencord-effect: snow; content: "text"; }
#f { -phencord-effect: snow; }
#g:hover { -phencord-effect: snow; }
#h::image { -phencord-effect: snow; }
#i::box { -phencord-effect: snow; }
#j::text { -phencord-effect: snow; }
#k::icon { -phencord-effect: snow; }
#l svg { -phencord-effect: snow; }
#m > node { -phencord-effect: snow; }
#n::after { -phencord-effect: snowman; }
#o { -phencord-effect: snowman; }
"#;
   let bad = parse_dark(bad_css);
   assert_eq!(bad.problems.len(), 15, "{:?}", bad.problems);
   assert!(
      bad.rules.iter().all(|r| r.style.effect.is_none()),
      "no invalid rule may keep effect: {:?}",
      bad.rules
   );
}

#[test]
fn parses_phencord_pick_resolves_paths_and_picks_by_instance_key() {
   let css = r#"
#guild::after {
   content: url("backgrounds/new-year/snow-icon-a.webp");
   -phencord-pick: url("backgrounds/new-year/snow-icon-a.webp"), url('backgrounds/new-year/snow-icon-b.webp'), URL(backgrounds/new-year/snow-icon-c.webp);
}
#guild::after {
   top: -10px;
}
#light-override::after {
   content: url("backgrounds/a.png");
   -phencord-pick: url("backgrounds/a.png"), url("backgrounds/b.png");
}
#light-override::after {
   content: url("backgrounds/c.png");
}
#text-override::after {
   content: url("backgrounds/a.png");
   -phencord-pick: url("backgrounds/a.png"), url("backgrounds/b.png");
}
#text-override::after {
   content: "text";
}
"#;
   let mut rules = parse_dark(css);
   assert!(rules.problems.is_empty(), "{:?}", rules.problems);
   assert_eq!(rules.rules[0].style.content_picks, vec![
      "backgrounds/new-year/snow-icon-a.webp",
      "backgrounds/new-year/snow-icon-b.webp",
      "backgrounds/new-year/snow-icon-c.webp",
   ]);

   // Simulate load-time resolved paths.
   rules.rules[0].style.content_image_path = Some("/abs/a.webp".to_owned());
   rules.rules[0].style.content_pick_paths = vec![
      "/abs/a.webp".to_owned(),
      "/abs/b.webp".to_owned(),
      "/abs/c.webp".to_owned(),
   ];
   rules.rules[2].style.content_image_path = Some("/abs/a.png".to_owned());
   rules.rules[2].style.content_pick_paths = vec!["/abs/a.png".to_owned(), "/abs/b.png".to_owned()];
   rules.rules[3].style.content_image_path = Some("/abs/c.png".to_owned());

   let node = |id| {
      [PathNode {
         id:          Some(id),
         is_div:      true,
         child_index: Some(1),
         child_count: Some(1),
      }]
   };
   let guild = rules.match_div(&node("guild")).after.expect("merged guild");
   assert_eq!(
      guild.pick_image_path(None),
      Some("/abs/a.webp"),
      "without instance key, pick falls back to content"
   );
   let mut seen = std::collections::HashSet::new();
   for k in 0..64u64 {
      let chosen = guild.pick_image_path(Some(k)).expect("picked");
      assert_eq!(
         guild.pick_image_path(Some(k)),
         Some(chosen),
         "pick must be deterministic for key {k}"
      );
      seen.insert(chosen);
   }
   assert_eq!(
      seen.len(),
      3,
      "all three pick variants must be reached across keys"
   );

   let light_over = rules
      .match_div(&node("light-override"))
      .after
      .expect("light-override");
   assert_eq!(light_over.content_image_path.as_deref(), Some("/abs/c.png"));
   assert!(
      light_over.content_pick_paths.is_empty(),
      "replacing content url without -phencord-pick must drop stale picks"
   );
   assert_eq!(light_over.pick_image_path(Some(1)), Some("/abs/c.png"));

   let text_over = rules
      .match_div(&node("text-override"))
      .after
      .expect("text-override");
   assert!(text_over.content_picks.is_empty());
   assert!(text_over.content_pick_paths.is_empty());

   let bad_css = r#"
#a::after { -phencord-pick: url("backgrounds/a.png"); }
#b::after { content: "hi"; -phencord-pick: url("backgrounds/a.png"); }
#c::after { content: url("backgrounds/a.png"); -phencord-pick: url("backgrounds/a.png"), ; }
#d::after { content: url("backgrounds/a.png"); -phencord-pick: "not-a-url"; }
#e::after { content: url("backgrounds/a.png"); -phencord-pick: url(); }
#f { -phencord-pick: url("backgrounds/a.png"); }
#g:hover { -phencord-pick: url("backgrounds/a.png"); }
#h::image { -phencord-pick: url("backgrounds/a.png"); }
#i::text { -phencord-pick: url("backgrounds/a.png"); }
#j svg { -phencord-pick: url("backgrounds/a.png"); }
"#;
   let bad = parse_dark(bad_css);
   assert_eq!(bad.problems.len(), 10, "{:?}", bad.problems);
   assert!(bad.rules.iter().all(|r| r.style.content_picks.is_empty()));

   // Disk validation uses the exact same containment and header checks as
   // `content: url(...)`, omitting bad entries and warning once per path.
   let dir = std::env::temp_dir().join(format!("phencord-pick-resolve-{}", std::process::id()));
   let _ = std::fs::remove_dir_all(&dir);
   let paths = phencord_common::PhencordPaths::from_root(dir.clone());
   paths.ensure_dirs().unwrap();
   let png = minimal_valid_png();
   std::fs::write(paths.backgrounds_dir.join("ok1.png"), &png).unwrap();
   std::fs::write(paths.backgrounds_dir.join("ok2.png"), &png).unwrap();
   let mut sheet = parse_theme_sheet(
      r#"
#g::after {
   content: url("backgrounds/ok1.png");
   -phencord-pick: url("backgrounds/ok1.png"), url("../escape.png"), url("backgrounds/missing.png"), url("backgrounds/ok2.png");
}
"#,
      "pick.theme.css",
      None,
      &Default::default(),
   );
   let mut cache = std::collections::HashMap::new();
   let mut warned = Vec::new();
   super::images::resolve_rules_images_with(
      &mut sheet.dark.elements,
      &paths,
      &mut cache,
      &mut |raw, _| warned.push(raw.to_owned()),
   );
   assert_eq!(warned, vec!["../escape.png", "backgrounds/missing.png"]);
   let resolved = &sheet.dark.elements.rules[0].style.content_pick_paths;
   assert_eq!(resolved.len(), 2);
   assert!(resolved[0].ends_with("ok1.png"));
   assert!(resolved[1].ends_with("ok2.png"));
   let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn content_takes_words_of_every_language() {
   for text in ["🎄", " • ", "Привет", "a🎄", "ab🎄", "é🎄", "日本", "url(ж"] {
      let rules = parse_dark(&format!("#x::before {{ content: \"{text}\"; }}"));
      assert!(rules.problems.is_empty(), "{text}: {:?}", rules.problems);
      assert_eq!(rules.rules[0].style.content.as_deref(), Some(text));
      let rules = parse_dark(&format!(
         "#x::after {{ content: url(\"backgrounds/a.png\"); -phencord-pick: \"{text}\"; }}"
      ));
      assert_eq!(rules.problems.len(), 1, "{text}: {:?}", rules.problems);
   }
}

fn minimal_valid_png() -> Vec<u8> {
   fn crc32(data: &[u8]) -> u32 {
      let mut crc = 0xFFFF_FFFFu32;
      for &b in data {
         crc ^= u32::from(b);
         for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
         }
      }
      !crc
   }
   fn chunk(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
      let mut out = Vec::with_capacity(12 + payload.len());
      out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
      out.extend_from_slice(kind);
      out.extend_from_slice(payload);
      let mut crc_in = Vec::with_capacity(4 + payload.len());
      crc_in.extend_from_slice(kind);
      crc_in.extend_from_slice(payload);
      out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
      out
   }
   let mut buf = b"\x89PNG\r\n\x1a\n".to_vec();
   let mut ihdr = Vec::new();
   ihdr.extend_from_slice(&4u32.to_be_bytes());
   ihdr.extend_from_slice(&4u32.to_be_bytes());
   ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
   buf.extend_from_slice(&chunk(b"IHDR", &ihdr));
   buf.extend_from_slice(&chunk(b"IDAT", &[]));
   buf.extend_from_slice(&chunk(b"IEND", &[]));
   buf
}
