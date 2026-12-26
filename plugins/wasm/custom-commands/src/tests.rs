//! Unit tests for `CustomCommands` (`customCommands`).

use std::collections::BTreeMap;

use phencord_sdk::{
   Grant,
   SettingKind,
   SettingValue,
   StringSpec,
   Verdict,
   testing::{
      MockHost,
      TestHarness,
   },
};
use serde_json::{
   Value,
   json,
};

use super::*;

#[test]
fn manifest_matches_native_spec_and_settings() {
   let manifest = CustomCommands::manifest();
   assert_eq!(manifest.id, "customCommands");
   assert_eq!(manifest.name, "CustomCommands");
   assert_eq!(manifest.authors, vec!["aerosstube"]);
   assert_eq!(manifest.tags, vec!["Commands", "Customisation", "Utility"]);
   assert!(!manifest.default_enabled);
   assert!(!manifest.requires_restart);
   assert_eq!(manifest.needs, vec![
      Grant::OutgoingMessage,
      Grant::EditMessage,
      Grant::DynamicTheme,
      Grant::LocalStore,
   ]);
   assert_eq!(manifest.settings.len(), 2);
   assert_eq!(manifest.settings[0].key, "tagsList");
   assert_eq!(
      manifest.settings[0].kind,
      SettingKind::String(StringSpec {
         default_val: String::new(),
         placeholder: "hello=Hi there".to_owned(),
      })
   );
   assert_eq!(manifest.settings[1].key, "tagComponent");
   assert_eq!(
      manifest.settings[1].kind,
      SettingKind::String(StringSpec {
         default_val: String::new(),
         placeholder: "bye=See you".to_owned(),
      })
   );
}

#[test]
fn the_examples_in_the_settings_work() {
   let several = r#"{"hello":"Hi there","bye":"See you"}"#;
   assert!(
      CustomCommands::manifest().settings[0]
         .description
         .ends_with(several)
   );
   for (list, component) in [("hello=Hi there", "bye=See you"), (several, "")] {
      let mut host = MockHost::for_plugin::<CustomCommands>();
      host.set_string("tagsList", list);
      host.set_string("tagComponent", component);
      let mut harness = TestHarness::<CustomCommands>::with_host(host);
      harness.enable().expect("enable");
      for (command, text) in [("/hello", "Hi there"), ("/bye", "See you")] {
         let message = json!({ "content": command }).to_string();
         let Verdict::Modified(out) = harness.dispatch_outgoing(&message) else {
            panic!("{command} with {list}");
         };
         assert_eq!(
            serde_json::from_str::<Value>(&out).unwrap()["content"],
            json!(text)
         );
      }
   }
}

#[test]
fn custom_commands_json_and_lines_expansion() {
   // Raw JSON map format (plain string and Vencord `{name, message}` object).
   let mut host = MockHost::for_plugin::<CustomCommands>();
   host.set_string(
      "tagsList",
      r#"{"hello":"Hello {args}!","docs":{"name":"docs","message":"https://phencord.dev"}}"#,
   );
   let mut harness = TestHarness::<CustomCommands>::with_host(host);
   harness.enable().expect("enable");
   assert_eq!(harness.host().css.as_deref(), Some(DYNAMIC_CSS));

   let msg1 = json!({ "content": "/hello Phencord" }).to_string();
   let Verdict::Modified(out1) = harness.dispatch_outgoing(&msg1) else {
      panic!("expected modified");
   };
   assert_eq!(
      serde_json::from_str::<Value>(&out1).unwrap()["content"],
      json!("Hello Phencord!")
   );

   let msg2 = json!({ "content": "!docs" }).to_string();
   let Verdict::Modified(out2) = harness.dispatch_outgoing(&msg2) else {
      panic!("expected modified");
   };
   assert_eq!(
      serde_json::from_str::<Value>(&out2).unwrap()["content"],
      json!("https://phencord.dev")
   );

   // JSON-encoded string wrapping a JSON object or lines.
   harness.set_setting(
      "tagsList",
      SettingValue::String(r#""{\"wrapped\":\"ok {0}\"}""#.to_owned()),
   );
   let wrapped = json!({ "content": "/wrapped yay" }).to_string();
   let Verdict::Modified(out_w) = harness.dispatch_outgoing(&wrapped) else {
      panic!("expected modified");
   };
   assert_eq!(
      serde_json::from_str::<Value>(&out_w).unwrap()["content"],
      json!("ok yay")
   );

   // `name=response` lines format.
   harness.set_setting(
      "tagsList",
      SettingValue::String(
         "gg=Good game everyone!\nrepo=https://github.com/example/repo?a=1".to_owned(),
      ),
   );
   let msg3 = json!({ "content": "/gg" }).to_string();
   let Verdict::Modified(out3) = harness.dispatch_outgoing(&msg3) else {
      panic!("expected modified");
   };
   assert_eq!(
      serde_json::from_str::<Value>(&out3).unwrap()["content"],
      json!("Good game everyone!")
   );

   let msg4 = json!({ "content": "/repo" }).to_string();
   let Verdict::Modified(out4) = harness.dispatch_outgoing(&msg4) else {
      panic!("expected modified");
   };
   assert_eq!(
      serde_json::from_str::<Value>(&out4).unwrap()["content"],
      json!("https://github.com/example/repo?a=1")
   );

   // Unrelated text stays untouched.
   let plain = json!({ "content": "regular chat message" }).to_string();
   assert_eq!(harness.dispatch_outgoing(&plain), Verdict::Pass);

   harness.disable();
   assert!(harness.host().css.is_none());
}

#[test]
fn custom_commands_accept_what_people_type_into_the_fields() {
   let send = |tags: &str, quick: &str, text: &str| {
      let mut host = MockHost::for_plugin::<CustomCommands>();
      host.set_string("tagsList", tags);
      host.set_string("tagComponent", quick);
      let mut harness = TestHarness::<CustomCommands>::with_host(host);
      harness.enable().expect("enable");
      let payload = json!({ "content": text }).to_string();
      match harness.dispatch_outgoing(&payload) {
         Verdict::Modified(out) => {
            serde_json::from_str::<Value>(&out).unwrap()["content"]
               .as_str()
               .unwrap()
               .to_owned()
         },
         Verdict::Pass => text.to_owned(),
         Verdict::Block => panic!("unexpected block"),
      }
   };

   assert_eq!(send("{}привет=Здравствуйте", "", "/привет"), "Здравствуйте");
   assert_eq!(
      send("{} Привет=Здравствуйте", "", "/ПРИВЕТ"),
      "Здравствуйте"
   );
   assert_eq!(send("", "hi: Hello there", "/hi"), "Hello there");
   assert_eq!(send("time: 12:30 sharp", "", "/time"), "12:30 sharp");
   assert_eq!(send("eq=a=b: c", "", "/eq"), "a=b: c");
   assert_eq!(send("duel={0} vs {1}", "", "/duel Bob"), "Bob vs ");
   assert_eq!(send("", "", "/unknown"), "/unknown");
}

#[test]
fn custom_commands_local_store_fallback_edit_and_builtins() {
   let mut host = MockHost::for_plugin::<CustomCommands>();
   host.store.insert(
      STORE_TAGS_KEY.to_owned(),
      r#"{"saved":"from store","override":"old"}"#.to_owned(),
   );
   host.set_string("tagsList", "override=from settings");
   let mut harness = TestHarness::<CustomCommands>::with_host(host);
   harness.enable().expect("enable");

   let saved = json!({ "content": "/saved" }).to_string();
   let Verdict::Modified(saved_out) = harness.dispatch_outgoing(&saved) else {
      panic!("expected store fallback match");
   };
   assert_eq!(
      serde_json::from_str::<Value>(&saved_out).unwrap()["content"],
      json!("from store")
   );

   let overridden = json!({ "content": "/override" }).to_string();
   let Verdict::Modified(over_out) = harness.dispatch_outgoing(&overridden) else {
      panic!("expected override match");
   };
   assert_eq!(
      serde_json::from_str::<Value>(&over_out).unwrap()["content"],
      json!("from settings")
   );

   assert_eq!(
      harness.dispatch_edit("/saved"),
      Verdict::Modified("from store".to_owned())
   );
   assert_eq!(harness.dispatch_edit("regular edit"), Verdict::Pass);
   assert_eq!(
      harness.dispatch_edit("/shrug hi"),
      Verdict::Modified(r"hi ¯\_(ツ)_/¯".to_owned())
   );
   assert_eq!(
      harness.dispatch_edit("/tableflip"),
      Verdict::Modified("(╯°□°)╯︵ ┻━┻".to_owned())
   );
   assert_eq!(
      harness.dispatch_edit("/unflip"),
      Verdict::Modified("┬─┬ノ( º _ ºノ)".to_owned())
   );

   // JSON Unicode-escaped `/` prefix (`\u002f`) bypasses naive `/` check and
   // still expands.
   let Verdict::Modified(esc_out) = harness.dispatch_outgoing(r#"{"content":"\u002fshrug hi"}"#)
   else {
      panic!("expected escaped slash command to expand");
   };
   assert_eq!(
      serde_json::from_str::<Value>(&esc_out).unwrap()["content"],
      json!(r"hi ¯\_(ツ)_/¯")
   );
   let Verdict::Modified(esc_bang) = harness.dispatch_outgoing(r#"{"content":"\u0021saved"}"#)
   else {
      panic!("expected escaped bang command to expand");
   };
   assert_eq!(
      serde_json::from_str::<Value>(&esc_bang).unwrap()["content"],
      json!("from store")
   );
}

#[test]
fn custom_commands_single_pass_prevents_exponential_expansion_and_caps_output() {
   let mut defs = BTreeMap::new();
   defs.insert("bomb".to_owned(), "{0} | {args} | {1}".to_owned());
   let single_pass = expand_custom_command("/bomb {args} {1}", &defs)
      .expect("single-pass expansion should succeed");
   assert_eq!(single_pass, "{args} | {args} {1} | {1}");

   defs.insert("huge".to_owned(), "{args} ".repeat(100));
   let arg = "🦀".repeat(200);
   let capped = expand_custom_command(&format!("/huge {arg}"), &defs)
      .expect("capped expansion should succeed");
   assert!(capped.len() <= MAX_CUSTOM_CMD_OUTPUT_BYTES);
   assert!(!capped.is_empty());
}
