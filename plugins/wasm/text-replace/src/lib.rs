//! WASM port of `TextReplace` (`textReplace`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod regex_parser;
mod regex_vm;
mod rules;

use phencord_sdk::{Cx, Plugin, PluginError, PluginManifest, SettingValue, Settings, Verdict};
use regex_vm::{split_regex_spec, CompiledRegex, MAX_REGEX_STEPS};
use rules::{
    capped_string_replace, parse_replace_rules, protected_ranges, transform_outside_code,
    truncate_utf8_bytes, Reach, ReplaceRule, MAX_TEXT_REPLACE_OUTPUT_BYTES,
};
use serde_json::Value;

const TEXT_REPLACE_CSS: &str =
    ".vc-textreplace-rule { display: flex; gap: 8px; align-items: center; }";

/// All 2 configurable settings for `TextReplace`, matching the native plugin keys.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct TextReplaceSettings {
    #[setting(
        key = "stringRules",
        label = "String Rules",
        description = "Rules for replacing text using string matching.",
        default = "",
        placeholder = "find=>replace (one per line) or JSON array"
    )]
    pub string_rules: String,
    #[setting(
        key = "regexRules",
        label = "Regex Rules",
        description = "Rules for replacing text using regular expressions.",
        default = "",
        placeholder = "/pattern/gi=>replace (one per line) or JSON array"
    )]
    pub regex_rules: String,
}

#[derive(Debug)]
struct CompiledTextReplaceRules {
    raw_string_rules: String,
    raw_regex_rules: String,
    string_rules: Vec<(ReplaceRule, Reach)>,
    regex_rules: Vec<(ReplaceRule, CompiledRegex, Reach)>,
}

impl CompiledTextReplaceRules {
    fn compile(
        raw_string_rules: &str,
        raw_regex_rules: &str,
        mut on_warn: impl FnMut(&str),
    ) -> Self {
        let string_rules = parse_replace_rules(raw_string_rules, &mut on_warn)
            .into_iter()
            .map(|r| {
                let reach = Reach::of(&r.find);
                (r, reach)
            })
            .collect();
        let regex_rules = parse_replace_rules(raw_regex_rules, &mut on_warn)
            .into_iter()
            .filter_map(|r| {
                let Some(compiled) = CompiledRegex::parse_spec(&r.find) else {
                    on_warn("TextReplace: skipped a regex rule with unsupported syntax");
                    return None;
                };
                let reach = Reach::of(split_regex_spec(&r.find).0);
                Some((r, compiled, reach))
            })
            .collect();
        Self {
            raw_string_rules: raw_string_rules.to_owned(),
            raw_regex_rules: raw_regex_rules.to_owned(),
            string_rules,
            regex_rules,
        }
    }
}

#[phencord_sdk::plugin(
    id = "textReplace",
    name = "TextReplace",
    description = "Replace text in your messages. You can find pre-made rules in the #textreplace-rules channel in Vencord's Server",
    authors = ["aerosstube"],
    tags = ["Chat", "Customisation", "Utility"],
    default_enabled = false,
    requires_restart = false,
    // Like Vencord, rules run on send only: an edit starts from already replaced
    // text, so running them again would replace the replacements.
    needs = [OutgoingMessage, DynamicTheme],
)]
#[derive(Debug, Default)]
pub struct TextReplace {
    enabled: bool,
    cache: Option<CompiledTextReplaceRules>,
}

impl TextReplace {
    fn ensure_compiled(&mut self, cx: &mut Cx<'_, TextReplaceSettings>) {
        let raw_str = cx.settings().string_rules.clone();
        let raw_re = cx.settings().regex_rules.clone();
        let up_to_date = self
            .cache
            .as_ref()
            .is_some_and(|c| c.raw_string_rules == raw_str && c.raw_regex_rules == raw_re);
        if !up_to_date {
            let compiled = CompiledTextReplaceRules::compile(&raw_str, &raw_re, |msg| {
                cx.log().warn(msg);
            });
            self.cache = Some(compiled);
        }
    }

    fn apply_rules(&mut self, content: &str, cx: &mut Cx<'_, TextReplaceSettings>) -> Option<String> {
        self.ensure_compiled(cx);
        let rules = self.cache.as_ref()?;
        if rules.string_rules.is_empty() && rules.regex_rules.is_empty() {
            return None;
        }

        let mut current = content.to_owned();

        for (rule, reach) in &rules.string_rules {
            if !rule.only_if_includes.is_empty() && !current.contains(&rule.only_if_includes) {
                continue;
            }
            // Like Vencord, the text gets a space on both ends while the rule
            // runs, so a find text such as " u " also matches the first and the
            // last word.
            let replaced = transform_outside_code(&format!(" {current} "), |chunk| {
                let protected = protected_ranges(chunk, *reach);
                capped_string_replace(
                    chunk,
                    &rule.find,
                    &rule.replace,
                    MAX_TEXT_REPLACE_OUTPUT_BYTES,
                    &protected,
                )
            });
            let unpadded = replaced
                .strip_prefix(char::is_whitespace)
                .unwrap_or(&replaced);
            current = unpadded
                .strip_suffix(char::is_whitespace)
                .unwrap_or(unpadded)
                .to_owned();
            if current.len() > MAX_TEXT_REPLACE_OUTPUT_BYTES {
                current = truncate_utf8_bytes(&current, MAX_TEXT_REPLACE_OUTPUT_BYTES);
            }
        }

        let mut regex_steps = 0usize;
        for (rule, re, reach) in &rules.regex_rules {
            if regex_steps > MAX_REGEX_STEPS {
                break;
            }
            if !rule.only_if_includes.is_empty() && !current.contains(&rule.only_if_includes) {
                continue;
            }
            current = transform_outside_code(&current, |chunk| {
                if regex_steps > MAX_REGEX_STEPS {
                    return chunk.to_owned();
                }
                re.replace_in_with_budget(
                    chunk,
                    &rule.replace,
                    &protected_ranges(chunk, *reach),
                    &mut regex_steps,
                )
            });
            if current.len() > MAX_TEXT_REPLACE_OUTPUT_BYTES {
                current = truncate_utf8_bytes(&current, MAX_TEXT_REPLACE_OUTPUT_BYTES);
            }
        }

        (current != content).then_some(current)
    }
}

impl Plugin for TextReplace {
    type Settings = TextReplaceSettings;

    fn manifest() -> PluginManifest {
        TextReplace::manifest()
    }

    fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.ensure_compiled(cx);
        cx.ui().set_css(TEXT_REPLACE_CSS)?;
        Ok(())
    }

    fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
        self.cache = None;
        let _ = cx.ui().clear_css();
        let _ = cx.ui().clear_semantic_tokens();
    }

    fn on_setting_changed(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        if !self.enabled {
            return;
        }
        self.ensure_compiled(cx);
        let _ = cx.ui().set_css(TEXT_REPLACE_CSS);
    }

    fn on_outgoing_message(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(content) = msg.get("content").and_then(Value::as_str).map(str::to_owned) else {
            return Verdict::Pass;
        };
        let Some(updated) = self.apply_rules(&content, cx) else {
            return Verdict::Pass;
        };
        if updated == content {
            return Verdict::Pass;
        }
        let Some(obj) = msg.as_object_mut() else {
            return Verdict::Pass;
        };
        obj.insert("content".to_owned(), Value::String(updated));
        serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
    }
}

#[cfg(test)]
mod tests;
