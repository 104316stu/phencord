//! WASM port of `BetterGifAltText` (`betterGifAltText`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod gif;

pub use gif::derive_gif_alt_text;
use gif::{is_generic_gif_description, is_gif_attachment, is_gif_embed};
use phencord_sdk::{Cx, NoSettings, Plugin, PluginError, PluginManifest, Verdict};
use serde_json::Value;

#[phencord_sdk::plugin(
    id = "betterGifAltText",
    name = "BetterGifAltText",
    description = "Change GIF alt text from simply being 'GIF' to containing the gif tags / filename",
    authors = ["aerosstube"],
    tags = ["Media", "Accessibility", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [IncomingMessage],
)]
#[derive(Debug, Default)]
pub struct BetterGifAltText {
    enabled: bool,
}

fn contains_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    haystack
        .windows(needle_lower.len())
        .any(|w| w.eq_ignore_ascii_case(needle_lower))
}

fn may_contain_gif(payload_json: &str) -> bool {
    if !payload_json.contains("attachments") && !payload_json.contains("embeds") {
        return false;
    }
    let bytes = payload_json.as_bytes();
    contains_ascii_ci(bytes, b"gif")
        || contains_ascii_ci(bytes, b"tenor.com")
        || contains_ascii_ci(bytes, b"giphy.com")
        || contains_ascii_ci(bytes, b"klipy.com")
}

impl Plugin for BetterGifAltText {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        BetterGifAltText::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        Ok(())
    }

    fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
    }

    fn on_incoming_message(
        &mut self,
        _cx: &mut Cx<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled || !may_contain_gif(payload_json) {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
            return Verdict::Pass;
        };
        let mut modified = false;

        if let Some(attachments) = msg.get_mut("attachments").and_then(Value::as_array_mut) {
            for att in attachments {
                let Some(att_obj) = att.as_object_mut() else {
                    continue;
                };
                if !is_gif_attachment(att_obj) {
                    continue;
                }
                let existing = att_obj.get("description").and_then(Value::as_str);
                if !is_generic_gif_description(existing) {
                    continue;
                }
                let alt = att_obj
                    .get("filename")
                    .and_then(Value::as_str)
                    .and_then(derive_gif_alt_text)
                    .or_else(|| {
                        att_obj
                            .get("url")
                            .and_then(Value::as_str)
                            .and_then(derive_gif_alt_text)
                    })
                    .or_else(|| {
                        att_obj
                            .get("proxy_url")
                            .and_then(Value::as_str)
                            .and_then(derive_gif_alt_text)
                    });
                if let Some(alt_text) = alt {
                    att_obj.insert("description".to_owned(), Value::String(alt_text));
                    modified = true;
                }
            }
        }

        if let Some(embeds) = msg.get_mut("embeds").and_then(Value::as_array_mut) {
            for embed in embeds {
                let Some(embed_obj) = embed.as_object_mut() else {
                    continue;
                };
                // Rich embeds render their own description; gifv media ALT reads nested media descriptions.
                let rich = embed_obj.get("type").and_then(Value::as_str) == Some("rich");
                if rich || !is_gif_embed(embed_obj) {
                    continue;
                }
                let candidate_urls = [
                    embed_obj.get("url").and_then(Value::as_str),
                    embed_obj
                        .get("image")
                        .and_then(|v| v.get("url"))
                        .and_then(Value::as_str),
                    embed_obj
                        .get("thumbnail")
                        .and_then(|v| v.get("url"))
                        .and_then(Value::as_str),
                    embed_obj
                        .get("video")
                        .and_then(|v| v.get("url"))
                        .and_then(Value::as_str),
                ];
                let Some(alt_text) = candidate_urls
                    .into_iter()
                    .flatten()
                    .find_map(derive_gif_alt_text)
                else {
                    continue;
                };
                for key in ["video", "thumbnail", "image"] {
                    let Some(media) = embed_obj.get_mut(key).and_then(Value::as_object_mut) else {
                        continue;
                    };
                    if is_generic_gif_description(media.get("description").and_then(Value::as_str))
                    {
                        media.insert("description".to_owned(), Value::String(alt_text.clone()));
                        modified = true;
                    }
                }
            }
        }

        if modified {
            serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
        } else {
            Verdict::Pass
        }
    }
}

#[cfg(test)]
mod tests;
