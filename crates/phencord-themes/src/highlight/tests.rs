#![forbid(unsafe_code)]

use std::time::Instant;

use super::{
   HighlightSpan,
   HighlightTheme,
   MAX_HIGHLIGHT_BYTES,
   MAX_THEME_JSON_BYTES,
   TokenKind,
   available_themes,
   highlight_code,
   normalize_language,
   parse_vscode_theme_json,
   theme_by_name,
   themes::{
      CATPPUCCIN_MOCHA,
      DARK_PLUS,
      DRACULA,
      GITHUB_DARK,
      GRUVBOX_DARK,
      MONOKAI,
      NORD,
      ONE_DARK_PRO,
      SOLARIZED_DARK,
      TOKYO_NIGHT,
   },
};

fn assert_valid_spans(code: &str, spans: &[HighlightSpan]) {
   let mut prev_end = 0usize;
   for span in spans {
      assert!(
         span.start < span.end,
         "empty or inverted span {:?} in code len {}",
         span,
         code.len()
      );
      assert!(
         span.end <= code.len(),
         "span end {} exceeds code len {}",
         span.end,
         code.len()
      );
      assert!(
         code.is_char_boundary(span.start),
         "span start {} is not a UTF-8 char boundary",
         span.start
      );
      assert!(
         code.is_char_boundary(span.end),
         "span end {} is not a UTF-8 char boundary",
         span.end
      );
      assert!(
         span.start >= prev_end,
         "overlapping or non-monotonic span {:?} after prev_end {}",
         span,
         prev_end
      );
      prev_end = span.end;
   }
}

fn span_for(code: &str, spans: &[HighlightSpan], needle: &str) -> Option<HighlightSpan> {
   let target_start = code.find(needle)?;
   let target_end = target_start + needle.len();
   spans
      .iter()
      .copied()
      .find(|s| s.start <= target_start && s.end >= target_end)
      .or_else(|| {
         spans
            .iter()
            .copied()
            .find(|s| s.start == target_start && s.end == target_end)
      })
}

fn fg_of(theme: &HighlightTheme, kind: TokenKind) -> Option<[u8; 3]> {
   theme.style_for(kind).fg
}

#[test]
fn language_alias_resolution_covers_all_supported_languages() {
   let cases = [
      ("rs", "rust"),
      ("rust", "rust"),
      ("RS", "rust"),
      ("js", "javascript"),
      ("jsx", "javascript"),
      ("javascript", "javascript"),
      ("ts", "typescript"),
      ("tsx", "typescript"),
      ("typescript", "typescript"),
      ("py", "python"),
      ("python", "python"),
      ("go", "go"),
      ("golang", "go"),
      ("c", "c"),
      ("h", "c"),
      ("cpp", "cpp"),
      ("cc", "cpp"),
      ("cxx", "cpp"),
      ("hpp", "cpp"),
      ("java", "java"),
      ("cs", "csharp"),
      ("csharp", "csharp"),
      ("json", "json"),
      ("jsonc", "json"),
      ("html", "html"),
      ("xml", "html"),
      ("svg", "html"),
      ("css", "css"),
      ("scss", "css"),
      ("sql", "sql"),
      ("sh", "shell"),
      ("bash", "shell"),
      ("zsh", "shell"),
      ("shell", "shell"),
      ("yaml", "yaml"),
      ("yml", "yaml"),
      ("toml", "toml"),
      ("md", "markdown"),
      ("markdown", "markdown"),
      ("diff", "diff"),
      ("patch", "diff"),
      ("lua", "lua"),
      ("rb", "ruby"),
      ("ruby", "ruby"),
      ("php", "php"),
   ];

   for (alias, expected) in cases {
      assert_eq!(
         normalize_language(alias),
         Some(expected),
         "alias {alias:?} did not normalize to {expected:?}"
      );
   }
   assert_eq!(normalize_language(""), None);
   assert_eq!(normalize_language("unknown-lang"), None);
}

#[test]
fn highlights_all_20_languages_with_valid_spans_and_distinct_tokens() {
   let samples = [
      (
         "rust",
         "#[derive(Debug)]\npub fn greet<'a>(name: &'a str) -> String {\n   // comment\n   let x: usize = 0xFF_u8 as usize;\n   if x > 0 { println!(\"hi {name}\"); }\n   'z'.to_string()\n}\nlet raw = r#\"a\"b\"#;",
      ),
      (
         "js",
         "// JS sample\nexport async function fetchData(url) {\n  const res = await fetch(`${url}`);\n  return res ?? null;\n}",
      ),
      (
         "ts",
         "interface User { id: number; name: string; }\nexport const get = (u: User): boolean => u.id > 0;",
      ),
      (
         "py",
         "@decorator\ndef run(items: list[str]) -> bool:\n    \"\"\"doc\"\"\"\n    # comment\n    if not items:\n        return False\n    return True",
      ),
      (
         "go",
         "package main\n// greet\nfunc main() {\n\ts := `raw`\n\tfor i := 0; i < 10; i++ { println(s, i, nil) }\n}",
      ),
      (
         "c",
         "#include <stdio.h>\n/* block */\nint main(void) {\n  const int n = 42;\n  return n;\n}",
      ),
      (
         "cpp",
         "#pragma once\nnamespace demo {\nconstexpr auto count = 100;\nclass Foo { public: void bar() {} };\n}",
      ),
      (
         "java",
         "@Override\npublic class App {\n  public static void main(String[] args) {\n    System.out.println(\"ok\");\n  }\n}",
      ),
      (
         "cs",
         "[Attribute]\npublic class Service {\n  public async Task<int> RunAsync() => await Task.FromResult(1);\n}",
      ),
      (
         "json",
         "{\n  // jsonc comment\n  \"name\": \"phencord\",\n  \"version\": 2,\n  \"enabled\": true\n}",
      ),
      (
         "html",
         "<!-- header -->\n<!DOCTYPE html>\n<div class=\"card\" data-id='7'>Hello &amp; world</div>",
      ),
      (
         "css",
         "@media (min-width: 600px) {\n  #app .card {\n    color: #1e1e2e;\n    font-size: 14px;\n  }\n}",
      ),
      (
         "sql",
         "-- fetch active users\nSELECT id, COUNT(*) FROM users WHERE active = TRUE AND note = 'it''s fine';",
      ),
      (
         "bash",
         "#!/bin/bash\nexport MODE=\"prod\"\nif [ -n \"$MODE\" ]; then\n  echo \"${MODE}\"\nfi",
      ),
      (
         "yaml",
         "# config\nserver:\n  host: \"localhost\" # inline\n  port: 8080\n  enabled: true\n  - item",
      ),
      (
         "toml",
         "# pkg\n[package]\nname = \"phencord\"\nversion = 1\nenabled = true\nnote = \"\"\"\nmulti\nline\n\"\"\"",
      ),
      (
         "md",
         "# Heading\n> quote\nUse `inline_code` and <!-- note -->\n```rust\nlet x = 1;\n```",
      ),
      (
         "diff",
         "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-old\n+new\n ctx",
      ),
      (
         "lua",
         "--[[ block ]]\nlocal function add(a, b)\n  if a == nil then return 0 end\n  return a + b\nend",
      ),
      (
         "rb",
         "# ruby\nclass Bot\n  def ready?\n    return true if @ok\n  end\nend",
      ),
      (
         "php",
         "<?php\n// greet\nfunction hello($name) {\n  if ($name === null) { return false; }\n  echo \"hi\";\n}\n?>",
      ),
   ];

   assert!(samples.len() >= 20);
   for (lang, code) in samples {
      let spans = highlight_code(lang, code, &DARK_PLUS);
      assert_valid_spans(code, &spans);
      assert!(!spans.is_empty(), "expected spans for language {lang}");
      let distinct_colors = spans
         .iter()
         .filter_map(|s| s.fg)
         .collect::<std::collections::BTreeSet<_>>();
      assert!(
         distinct_colors.len() >= 2,
         "expected at least 2 distinct colors for language {lang}, got {distinct_colors:?}"
      );
   }
}

#[test]
fn rust_distinguishes_keywords_control_flow_macros_lifetimes_and_raw_strings() {
   let code = "#[inline]\npub fn f<'static>(x: &'static str) -> bool {\n   if true { println!(\"ok\"); }\n   let s = r#\"a\"b\"#;\n   let c = '\\n';\n   let n = 0xDEAD_BEEF;\n   x != s && c == 'x' && n > 0\n}";
   let spans = highlight_code("rust", code, &DARK_PLUS);
   assert_valid_spans(code, &spans);

   assert_eq!(
      span_for(code, &spans, "#[").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::Macro)
   );
   assert_eq!(
      span_for(code, &spans, "pub").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::Keyword)
   );
   assert_eq!(
      span_for(code, &spans, "if").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::ControlFlow)
   );
   assert_eq!(
      span_for(code, &spans, "println!").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::Macro)
   );
   assert_eq!(
      span_for(code, &spans, "'static").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::TypeName)
   );
   assert_eq!(
      span_for(code, &spans, "r#\"a\"b\"#").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::String)
   );
   assert_eq!(
      span_for(code, &spans, "'\\n'").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::String)
   );
   assert_eq!(
      span_for(code, &spans, "0xDEAD_BEEF").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::Number)
   );
   assert_eq!(
      span_for(code, &spans, "!=").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::Operator)
   );
}

#[test]
fn diff_colors_add_del_and_header_lines_distinctly() {
   let code = "diff --git a/x.rs b/x.rs\n--- a/x.rs\n+++ b/x.rs\n@@ -1,3 +1,3 @@\n-removed line\n+added line\n context line";
   let spans = highlight_code("diff", code, &DARK_PLUS);
   assert_valid_spans(code, &spans);

   let hdr = span_for(code, &spans, "@@ -1,3 +1,3 @@").expect("header span");
   let del = span_for(code, &spans, "-removed line").expect("del span");
   let add = span_for(code, &spans, "+added line").expect("add span");
   let ctx = span_for(code, &spans, " context line").expect("ctx span");

   assert_eq!(hdr.fg, fg_of(&DARK_PLUS, TokenKind::DiffHeader));
   assert!(hdr.bold);
   assert_eq!(del.fg, fg_of(&DARK_PLUS, TokenKind::DiffDel));
   assert_eq!(del.bg, DARK_PLUS.style_for(TokenKind::DiffDel).bg);
   assert_eq!(add.fg, fg_of(&DARK_PLUS, TokenKind::DiffAdd));
   assert_eq!(add.bg, DARK_PLUS.style_for(TokenKind::DiffAdd).bg);
   assert_ne!(add.fg, del.fg);
   assert_ne!(add.bg, del.bg);
   assert_eq!(ctx.fg, Some(DARK_PLUS.fg));
   assert_eq!(ctx.bg, None);
}

#[test]
fn all_10_builtin_themes_and_lookup_aliases_and_url_stems() {
   let all = available_themes();
   assert_eq!(all.len(), 10);

   let expected_ids = [
      "dark-plus",
      "dracula",
      "one-dark-pro",
      "nord",
      "catppuccin-mocha",
      "github-dark",
      "monokai",
      "solarized-dark",
      "tokyo-night",
      "gruvbox-dark",
   ];
   let actual_ids: Vec<&str> = all.iter().map(|t| t.id).collect();
   assert_eq!(actual_ids, expected_ids);

   assert_eq!(theme_by_name("dark-plus").id, DARK_PLUS.id);
   assert_eq!(theme_by_name("Dark Plus").id, DARK_PLUS.id);
   assert_eq!(theme_by_name("dracula").id, DRACULA.id);
   assert_eq!(theme_by_name("One Dark Pro").id, ONE_DARK_PRO.id);
   assert_eq!(theme_by_name("onedark").id, ONE_DARK_PRO.id);
   assert_eq!(theme_by_name("nord").id, NORD.id);
   assert_eq!(theme_by_name("Catppuccin Mocha").id, CATPPUCCIN_MOCHA.id);
   assert_eq!(theme_by_name("github_dark").id, GITHUB_DARK.id);
   assert_eq!(theme_by_name("monokai").id, MONOKAI.id);
   assert_eq!(theme_by_name("solarized").id, SOLARIZED_DARK.id);
   assert_eq!(theme_by_name("tokyonight").id, TOKYO_NIGHT.id);
   assert_eq!(theme_by_name("gruvbox-dark-medium").id, GRUVBOX_DARK.id);

   let cdn_url = "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518/packages/tm-themes/themes/catppuccin-mocha.json?v=1#top";
   assert_eq!(theme_by_name(cdn_url).id, CATPPUCCIN_MOCHA.id);
   assert_eq!(
      theme_by_name("https://example.com/themes/tokyo-night.json").id,
      TOKYO_NIGHT.id
   );
   assert_eq!(theme_by_name("does-not-exist").id, DARK_PLUS.id);

   let snippet = "fn main() { let s = \"hi\"; }";
   for theme in all {
      let spans = highlight_code("rust", snippet, theme);
      assert_valid_spans(snippet, &spans);
      assert_eq!(
         span_for(snippet, &spans, "fn").and_then(|s| s.fg),
         fg_of(theme, TokenKind::Keyword),
         "keyword mismatch for theme {}",
         theme.id
      );
      assert_eq!(
         span_for(snippet, &spans, "\"hi\"").and_then(|s| s.fg),
         fg_of(theme, TokenKind::String),
         "string mismatch for theme {}",
         theme.id
      );
   }
}

#[test]
fn parses_custom_vscode_theme_json_and_rejects_oversized_payload() {
   let json = r##"{
      "name": "Phencord Neon",
      "colors": {
         "editor.background": "#101218",
         "editor.foreground": "#EAEAEA",
         "ignored.key": "#FFFFFF"
      },
      "tokenColors": [
         {
            "scope": ["comment", "punctuation.definition.comment"],
            "settings": { "foreground": "#556677", "fontStyle": "italic" }
         },
         {
            "scope": "keyword.control",
            "settings": { "foreground": "#FF00AA", "fontStyle": "bold" }
         },
         {
            "scope": "keyword",
            "settings": { "foreground": "#00AAFF" }
         },
         {
            "scope": "string.quoted, string.template",
            "settings": { "foreground": "#00FF99" }
         }
      ]
   }"##;

   let theme = parse_vscode_theme_json(json).expect("valid theme JSON");
   assert_eq!(theme.id, "phencord-neon");
   assert_eq!(theme.name, "Phencord Neon");
   assert_eq!(theme.bg, [0x10, 0x12, 0x18]);
   assert_eq!(theme.fg, [0xEA, 0xEA, 0xEA]);
   assert_eq!(
      theme.style_for(TokenKind::Comment).fg,
      Some([0x55, 0x66, 0x77])
   );
   assert!(theme.style_for(TokenKind::Comment).italic);
   // Higher specificity (`keyword.control`) wins even though `keyword` comes
   // later.
   assert_eq!(
      theme.style_for(TokenKind::ControlFlow).fg,
      Some([0xFF, 0x00, 0xAA])
   );
   assert!(theme.style_for(TokenKind::ControlFlow).bold);
   assert_eq!(
      theme.style_for(TokenKind::Keyword).fg,
      Some([0x00, 0xAA, 0xFF])
   );
   assert_eq!(
      theme.style_for(TokenKind::String).fg,
      Some([0x00, 0xFF, 0x99])
   );

   let code = "// привет\nif true { let s = \"ok\"; }";
   let spans = theme.highlight_code("rust", code);
   assert_valid_spans(code, &spans);
   assert_eq!(
      span_for(code, &spans, "if").and_then(|s| s.fg),
      Some([0xFF, 0x00, 0xAA])
   );

   let oversized = format!("{{\"name\":\"{}\"}}", "x".repeat(MAX_THEME_JSON_BYTES));
   assert!(oversized.len() > MAX_THEME_JSON_BYTES);
   let err = parse_vscode_theme_json(&oversized).expect_err("must reject > 128 KiB");
   assert!(
      err.contains("exceeds maximum allowed size"),
      "unexpected err: {err}"
   );
   assert!(parse_vscode_theme_json("{not json").is_err());
}

#[test]
fn utf8_multibyte_and_emoji_strings_keep_char_boundaries() {
   let cases = [
      (
         "rust",
         "// Привет мир 🚀🦀\nlet msg = \"日本語テスト ✨ \\\"🔥\\\"\";\nlet ch = '🦀';\nlet raw = r#\"héllo 🌍\"#;",
      ),
      (
         "py",
         "# Привет 🐍\ns = \"\"\"émoji 🎉 \\\"Ω\\\"\"\"\"\nprint(s)",
      ),
      (
         "js",
         "/* こんにちは 🌟 */\nconst x = `тест ${1} 😀`; // نهاية",
      ),
      ("sql", "-- Запрос 🔍\nSELECT 'café ☕ ''тест''';"),
      (
         "html",
         "<!-- 🌈 коммент -->\n<p title=\"日本語 🚀\">Привет &amp; 👋</p>",
      ),
      (
         "yaml",
         "# ⚙ конфиг\nпривет: значение\nmsg: \"Привет 🌍\" # комментарий",
      ),
      (
         "toml",
         "title = \"Привет 🌍\" # 🚀\nnote = \"\"\"日本語\n🔥\"\"\"",
      ),
      ("md", "# Заголовок 🚀\nInline `код 🔥` и <!-- 🌙 -->"),
      ("diff", "@@ -1 +1 @@\n-старое 😢\n+новое 😄"),
   ];

   for (lang, code) in cases {
      let spans = highlight_code(lang, code, &DRACULA);
      assert_valid_spans(code, &spans);
      assert!(!spans.is_empty());
   }

   // Truncation at MAX_HIGHLIGHT_BYTES must never slice through a 4-byte emoji,
   // including when a 1-byte ASCII prefix misaligns every emoji across the cap.
   for emoji_payload in [
      "🦀".repeat(MAX_HIGHLIGHT_BYTES / 4 + 10),
      format!("a{}", "🦀".repeat(MAX_HIGHLIGHT_BYTES / 4 + 10)),
   ] {
      let spans = highlight_code("rust", &emoji_payload, &DARK_PLUS);
      assert_valid_spans(&emoji_payload, &spans);
      if let Some(last) = spans.last() {
         assert!(last.end <= MAX_HIGHLIGHT_BYTES);
         assert!(emoji_payload.is_char_boundary(last.end));
      }
   }
}

#[test]
fn adversarial_16kib_inputs_complete_in_under_5ms() {
   let payloads = [
      ("rust", "r######\"\"\"\"\"\"#".repeat(1_300)),
      ("js", "\"\\\\\"///*".repeat(2_048)),
      ("html", "<!--".repeat(4_096)),
      ("md", "`".repeat(MAX_HIGHLIGHT_BYTES)),
      ("rust", "'\\".repeat(8_192)),
      ("json", "\"\"".repeat(8_192)),
   ];

   for (lang, raw) in payloads {
      let start = Instant::now();
      let spans = highlight_code(lang, &raw, &DARK_PLUS);
      let elapsed = start.elapsed();
      assert_valid_spans(&raw, &spans);
      assert!(
         elapsed.as_millis() < 5,
         "adversarial {lang} input took {:?} (expected < 5 ms)",
         elapsed
      );
   }
}

#[test]
fn unknown_language_falls_back_to_plain_span_and_empty_returns_empty() {
   let code = "plain text 123 fn let";
   let spans = highlight_code("nonexistent-lang", code, &NORD);
   assert_valid_spans(code, &spans);
   assert_eq!(spans.len(), 1);
   assert_eq!(spans[0].start, 0);
   assert_eq!(spans[0].end, code.len());
   assert_eq!(spans[0].fg, Some(NORD.fg));
   assert_eq!(spans[0].bg, None);
   assert!(!spans[0].bold && !spans[0].italic && !spans[0].underline);

   assert!(highlight_code("rust", "", &DARK_PLUS).is_empty());
   assert!(highlight_code("unknown", "", &DARK_PLUS).is_empty());
}

#[test]
fn multiline_html_xml_svg_tags_and_form_feed_terminate_with_valid_spans() {
   let cases = [
      ("html", "<div\n  class=\"a\"\n>hi</div>"),
      ("svg", "<svg\n  viewBox=\"0 0 24 24\"\n/>"),
      ("xml", "<root\x0c\n\tattr='1'\x0c>\x0c</root>"),
      ("html", "\x0c"),
      ("html", "<a\x0cb=\"c\"\r\n\td=e\n>"),
   ];

   for (lang, code) in cases {
      let start = Instant::now();
      let spans = highlight_code(lang, code, &DARK_PLUS);
      let elapsed = start.elapsed();
      assert_valid_spans(code, &spans);
      assert!(!spans.is_empty(), "expected spans for {lang}: {code:?}");
      assert!(
         elapsed.as_millis() < 50,
         "slow highlight on {lang}: {elapsed:?}"
      );
   }

   let div = "<div\n  class=\"a\"\n>hi</div>";
   let spans = highlight_code("html", div, &DARK_PLUS);
   assert_eq!(
      span_for(div, &spans, "div").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::Tag)
   );
   assert_eq!(
      span_for(div, &spans, "class").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::Attribute)
   );
   assert_eq!(
      span_for(div, &spans, "\"a\"").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::String)
   );
}

#[test]
fn all_21_languages_terminate_on_adversarial_control_and_whitespace_bytes() {
   let langs = [
      "rust", "js", "ts", "py", "go", "c", "cpp", "java", "cs", "json", "html", "css", "sql",
      "bash", "yaml", "toml", "md", "diff", "lua", "rb", "php",
   ];
   assert_eq!(langs.len(), 21);

   let mut payload = String::new();
   for b in 0u8..=127u8 {
      payload.push(b as char);
   }
   payload.push_str("<div\n\x0c\r\t attr=\"v\"\\\n>\"\\\n'''\\\n");
   payload.push_str("\u{000b}\u{000c}\u{0085}\u{2028}\u{2029}🦀");
   for lang in langs {
      let start = Instant::now();
      let spans = highlight_code(lang, &payload, &DARK_PLUS);
      let elapsed = start.elapsed();
      assert_valid_spans(&payload, &spans);
      assert!(!spans.is_empty(), "expected spans for {lang}");
      assert!(
         elapsed.as_millis() < 50,
         "slow control-byte highlight for {lang}: {elapsed:?}"
      );
   }
}

#[test]
fn toml_quoted_keys_highlight_as_property() {
   let code =
      "\"foo.bar\" = 1\n'single.key' = true\n\"a\\\"b\".c = \"val\"\n\"unclosed = 1\n\"bad\\\" = 2";
   let spans = highlight_code("toml", code, &DARK_PLUS);
   assert_valid_spans(code, &spans);

   assert_eq!(
      span_for(code, &spans, "\"foo.bar\"").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::Property)
   );
   assert_eq!(
      span_for(code, &spans, "'single.key'").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::Property)
   );
   assert_eq!(
      span_for(code, &spans, "\"a\\\"b\".c").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::Property)
   );
   assert_eq!(
      span_for(code, &spans, "\"unclosed = 1").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::String)
   );
   assert_eq!(
      span_for(code, &spans, "\"bad\\\" = 2").and_then(|s| s.fg),
      fg_of(&DARK_PLUS, TokenKind::String)
   );
}
