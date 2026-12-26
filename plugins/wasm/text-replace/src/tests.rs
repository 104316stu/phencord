//! Unit tests for `TextReplace` (`textReplace`).

use phencord_sdk::{
   Grant,
   Plugin,
   SettingKind,
   SettingValue,
   Verdict,
   testing::TestHarness,
};
use serde_json::{
   Value,
   json,
};

use super::{
   TextReplace,
   regex_parser::MAX_REGEX_GROUPS,
   regex_vm::{
      CompiledRegex,
      MAX_REGEX_STEPS,
   },
   rules::MAX_TEXT_REPLACE_OUTPUT_BYTES,
};

fn send(string_rules: &str, regex_rules: &str, content: &str) -> String {
   let mut harness = TestHarness::<TextReplace>::new();
   harness.set_setting("stringRules", SettingValue::String(string_rules.to_owned()));
   harness.set_setting("regexRules", SettingValue::String(regex_rules.to_owned()));
   harness.enable().expect("enable textReplace");
   let msg = json!({ "content": content }).to_string();
   match harness.dispatch_outgoing(&msg) {
      Verdict::Modified(out) => {
         let parsed: Value = serde_json::from_str(&out).expect("valid json");
         parsed["content"].as_str().unwrap_or_default().to_owned()
      },
      Verdict::Pass | Verdict::Block => content.to_owned(),
   }
}

fn regex(spec: &str, input: &str) -> Option<String> {
   CompiledRegex::parse_spec(spec).map(|re| re.replace_in(input, "X", &[]))
}

#[test]
fn manifest_matches_native_spec_and_grants() {
   let manifest = <TextReplace as Plugin>::manifest();
   assert_eq!(manifest.id, "textReplace");
   assert_eq!(manifest.name, "TextReplace");
   assert_eq!(manifest.authors, vec!["aerosstube"]);
   assert_eq!(manifest.tags, vec!["Chat", "Customisation", "Utility"]);
   assert!(!manifest.default_enabled);
   assert!(!manifest.requires_restart);
   assert!(manifest.dependencies.is_empty());
   assert_eq!(manifest.needs, vec![
      Grant::OutgoingMessage,
      Grant::DynamicTheme
   ]);
   let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, ["stringRules", "regexRules"]);
}

#[test]
fn the_examples_in_the_settings_work() {
   let settings = <TextReplace as Plugin>::manifest().settings;
   let example = |index: usize| {
      match &settings[index].kind {
         SettingKind::String(field) => field.placeholder.clone(),
         other => panic!("{other:?}"),
      }
   };
   assert_eq!(send(&example(0), "", "I find it"), "I replace it");
   assert_eq!(send("", &example(1), "a Pattern"), "a replace");
   assert!(settings[1].description.ends_with(&example(1)));

   let several = r#"[{"find":"a","replace":"b"}]"#;
   assert!(settings[0].description.contains(&example(0)));
   assert!(settings[0].description.contains(several));
   assert_eq!(send(several, "", "a"), "b");
   let two = r#"[{"find":"a","replace":"b"},{"find":"c","replace":"d"}]"#;
   assert_eq!(send(two, "", "a c"), "b d");
}

#[test]
fn line_rules_ignore_spaces_around_the_arrow_and_skip_glued_lines() {
   assert_eq!(send("omw => on my way", "", "omw home"), "on my way home");
   assert_eq!(send("", "/(\\d+)c/g => $1°C ", "it is 20c"), "it is 20°C");
   // Two lines pasted into the one-line field arrive glued; nothing may be sent
   // from them.
   assert_eq!(
      send("спс=>спасибомб=>может быть", "", "мб и спс"),
      "мб и спс"
   );
}

#[test]
fn ignore_case_covers_non_latin_letters() {
   assert_eq!(send("", "/привет/gi=>hi", "ПРИВЕТ всем"), "hi всем");
   assert_eq!(
      regex("/[а-я]+/gi", "ЁЖ ПРИВЕТ ok").as_deref(),
      Some("ЁX X ok")
   );
   assert_eq!(regex("/σ/gi", "ΣΑΣ ς").as_deref(), Some("XΑX X"));
   assert_eq!(regex("/привет/g", "ПРИВЕТ").as_deref(), Some("ПРИВЕТ"));
}

#[test]
fn unsupported_regex_syntax_rejects_the_rule_instead_of_matching_letters() {
   for spec in [
      "/(a)\\1/g",
      "/\\p{L}/gu",
      "/a\\z/g",
      "/\\k<n>/g",
      "/[\\B]/g",
      "/\\x4/g",
   ] {
      assert!(
         CompiledRegex::parse_spec(spec).is_none(),
         "{spec} must be rejected"
      );
   }
   assert_eq!(send("", "/(a)\\1/g=>X", "aa a1"), "aa a1");
   assert_eq!(
      regex("/\\x41\\u0042\\u{43}/g", "ABC abc").as_deref(),
      Some("X abc")
   );
   assert_eq!(regex("/[\\b]/g", "a\u{8}b").as_deref(), Some("aXb"));
   assert_eq!(regex("/\\.\\?/g", "a.? b").as_deref(), Some("aX b"));
}

#[test]
fn regex_rules_split_flags_like_vencord() {
   assert_eq!(regex("foo/gi", "FOO foo").as_deref(), Some("X X"));
   assert_eq!(regex("/a/", "aaa").as_deref(), Some("Xaa"));
   assert_eq!(regex("/a", "aaa").as_deref(), Some("XXX"));
   assert_eq!(regex("/a/gy", "aaba").as_deref(), Some("XXba"));
   assert_eq!(regex("/a/y", "baa").as_deref(), Some("baa"));
   assert_eq!(regex("/a/x", "a/x a").as_deref(), Some("X a"));
   assert!(CompiledRegex::parse_spec("/a/uv").is_none());
}

#[test]
fn word_rules_leave_links_and_discord_tags_as_typed() {
   let text = "cat https://example.com/cat/1 <:cat:150000000000000001> <@1> [cat](<https://cat.example>) cat";
   let want = "dog https://example.com/cat/1 <:cat:150000000000000001> <@1> [dog](<https://cat.example>) dog";
   assert_eq!(send("cat=>dog", "", text), want);
   assert_eq!(send("", "/\\bcat\\b/g=>dog", text), want);
   let quote = r#"[{"find":"/^/g","replace":"> "}]"#;
   assert_eq!(
      send("", quote, "see https://example.com"),
      "> see https://example.com"
   );
   // Rules that name link or tag characters are meant for links and tags.
   assert_eq!(
      send("x.com=>fixupx.com", "", "https://x.com/a/status/1"),
      "https://fixupx.com/a/status/1"
   );
   assert_eq!(send("", "/<@1>/g=>@someone", "hi <@1>"), "hi @someone");
}

#[test]
fn rules_run_on_send_only_and_disable_clears_state() {
   let mut harness = TestHarness::<TextReplace>::new();
   harness.set_setting("stringRules", SettingValue::String("u=>you".to_owned()));
   assert_eq!(
      harness.dispatch_outgoing(&json!({ "content": "u" }).to_string()),
      Verdict::Pass
   );

   harness.enable().expect("enable textReplace");
   assert!(harness.host().css.is_some());
   assert_eq!(harness.dispatch_edit("u"), Verdict::Pass);

   harness.disable();
   assert!(harness.host().css.is_none());
   assert!(harness.plugin().cache.is_none());
   assert_eq!(
      harness.dispatch_outgoing(&json!({ "content": "u" }).to_string()),
      Verdict::Pass
   );
}

#[test]
fn spaced_json_rules_match_whole_words_at_both_ends_like_vencord() {
   let rules = r#"[{"find":" u ","replace":" you "},{"find":"lol ","replace":""}]"#;
   assert_eq!(send(rules, "", "u ok, u?"), "you ok, u?");
   assert_eq!(send(rules, "", "see u"), "see you");
   assert_eq!(send(rules, "", "lol that is funny"), "that is funny");
   assert_eq!(send(rules, "", "  menu  "), "  menu  ");
}

#[test]
fn string_and_regex_rules_respect_codeblocks_and_guards() {
   let mut harness = TestHarness::<TextReplace>::new();
   harness.set_setting(
      "stringRules",
      SettingValue::String("shrug=>¯\\_(ツ)_/¯\nsecret=>REDACTED||trigger".to_owned()),
   );
   harness.set_setting(
      "regexRules",
      SettingValue::String(
         json!([
             {
                 "name": "swap-pair",
                 "find": "/(\\w+):(\\d+)/gi",
                 "replace": "[$2=$1]",
                 "onlyIfIncludes": ""
             },
             {
                 "name": "guarded",
                 "find": "/foo+/gi",
                 "replace": "BAR",
                 "onlyIfIncludes": "allow"
             }
         ])
         .to_string(),
      ),
   );
   harness.enable().expect("enable textReplace");

   let msg = json!({
       "content": "shrug item:42 secret fooo `shrug item:99` ```\nshrug item:11\n```"
   })
   .to_string();
   let Verdict::Modified(out) = harness.dispatch_outgoing(&msg) else {
      panic!("expected Modified");
   };
   let parsed: Value = serde_json::from_str(&out).expect("valid json");
   assert_eq!(
      parsed["content"],
      "¯\\_(ツ)_/¯ [42=item] secret fooo `shrug item:99` ```\nshrug item:11\n```"
   );

   let guarded = json!({ "content": "trigger allow secret foooo `foooo`" }).to_string();
   let Verdict::Modified(out2) = harness.dispatch_outgoing(&guarded) else {
      panic!("expected Modified");
   };
   let parsed2: Value = serde_json::from_str(&out2).expect("valid json");
   assert_eq!(parsed2["content"], "trigger allow REDACTED BAR `foooo`");
}

#[test]
fn regex_compiler_rejects_nested_quantifier_oom_and_enforces_caps() {
   assert!(CompiledRegex::parse_spec("/(((a{100}){100}){100})/g").is_none());
   assert!(CompiledRegex::parse_spec("/((((?:){100}){100}){100})/g").is_none());
   assert!(CompiledRegex::parse_spec("/a{5000}/g").is_none());
   assert!(CompiledRegex::parse_spec("/a{0,5000}/g").is_none());

   let ok = CompiledRegex::parse_spec("/a{3}/g").expect("valid bounded quantifier");
   assert_eq!(ok.replace_in("aaa bbb aaa", "X", &[]), "X bbb X");

   // Skips OOM-bomb rule cleanly while applying valid rule and logging warning.
   let mut harness = TestHarness::<TextReplace>::new();
   harness.set_setting(
      "regexRules",
      SettingValue::String("/(((a{100}){100}){100})/g=>BOOM\n/foo/g=>bar".to_owned()),
   );
   harness.enable().expect("enable textReplace");
   assert!(!harness.host().logs.is_empty());
   let Verdict::Modified(out) =
      harness.dispatch_outgoing(&json!({ "content": "hello foo" }).to_string())
   else {
      panic!("expected Modified");
   };
   let parsed: Value = serde_json::from_str(&out).expect("valid json");
   assert_eq!(parsed["content"], "hello bar");

   // Output byte cap (16 KiB) on stringRules expansion bomb.
   let big_replacement = "X".repeat(1024);
   harness.set_setting(
      "stringRules",
      SettingValue::String(format!("a=>{big_replacement}")),
   );
   harness.set_setting("regexRules", SettingValue::String(String::new()));
   let Verdict::Modified(big_out) =
      harness.dispatch_outgoing(&json!({ "content": "a".repeat(200) }).to_string())
   else {
      panic!("expected Modified");
   };
   let big_parsed: Value = serde_json::from_str(&big_out).expect("valid json");
   assert!(big_parsed["content"].as_str().expect("str").len() <= MAX_TEXT_REPLACE_OUTPUT_BYTES);

   // Shared MAX_REGEX_STEPS budget prevents catastrophic backtracking ReDoS.
   let evil = CompiledRegex::parse_spec("/(a+)+b/g").expect("valid syntax");
   let input = format!("{}c", "a".repeat(40));
   assert_eq!(evil.replace_in(&input, "Z", &[]), input);

   // Capture groups > MAX_REGEX_GROUPS (16) are rejected cleanly.
   let too_many_groups = format!("/{}/g", "(a)".repeat(MAX_REGEX_GROUPS + 2));
   assert!(CompiledRegex::parse_spec(&too_many_groups).is_none());
}

#[test]
fn catastrophic_bounded_repeat_and_shared_budget_soft_skip() {
   let anchored_bomb = CompiledRegex::parse_spec("/^(a?){25}b/g").expect("valid syntax");
   let no_match = "a".repeat(25);
   let mut anchored_steps = 0usize;
   assert_eq!(
      anchored_bomb.replace_in_with_budget(&no_match, "Z", &[], &mut anchored_steps),
      no_match
   );
   assert!(
      anchored_steps < MAX_REGEX_STEPS,
      "expected Split memoization to finish well below cap, got {anchored_steps}"
   );

   let repeat_bomb = CompiledRegex::parse_spec("/(a?){25}b/g").expect("valid syntax");
   let mut steps = 0usize;
   assert_eq!(
      repeat_bomb.replace_in_with_budget(&no_match, "Z", &[], &mut steps),
      no_match
   );
   assert!(steps <= MAX_REGEX_STEPS + 1);

   // Positive match still succeeds with Split memoization.
   let with_match = format!("{}b", "a".repeat(25));
   assert_eq!(repeat_bomb.replace_in(&with_match, "Z", &[]), "Z");

   // Exhausted shared budget soft-skips immediately without rewriting text.
   let simple = CompiledRegex::parse_spec("/a/g").expect("valid syntax");
   let mut exhausted = MAX_REGEX_STEPS + 1;
   assert_eq!(
      simple.replace_in_with_budget("aaa", "Z", &[], &mut exhausted),
      "aaa"
   );

   // Bounded repeat syntax a{0,n} stays memoized and bounded by shared budget.
   let brace_bomb = CompiledRegex::parse_spec("/(a{0,5}){10}b/g").expect("valid syntax");
   let mut brace_steps = 0usize;
   assert_eq!(
      brace_bomb.replace_in_with_budget(&no_match, "Z", &[], &mut brace_steps),
      no_match
   );
   assert!(brace_steps <= MAX_REGEX_STEPS + 1);

   // Cross-chunk / cross-rule shared budget leaves message intact on soft-skip.
   let content = format!("{no_match} `keep` {no_match}");
   assert_eq!(
      send("", "/(a?){25}b/g=>Z\n/(a{0,5}){10}b/g=>Z", &content),
      content
   );
}
