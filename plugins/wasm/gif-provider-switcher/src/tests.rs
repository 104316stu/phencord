//! Unit tests for `GifProviderSwitcher`.

#![forbid(unsafe_code)]

use phencord_sdk::testing::TestHarnessV2;
use phencord_sdk::{
    Grant, GrantV2, ImplementedHooks, SelectChoice, SettingKind, SettingValue, Verdict,
};
use serde::Deserialize;

use crate::{
    rewrite_gif_links_in_text, rewrite_gif_search_url, GifProvider, GifProviderSwitcher,
    DISCORD_MAX_CONTENT_CHARS, PANEL_ID, STORE_KEY_PROVIDER,
};

#[derive(Deserialize)]
struct MsgContent {
    content: String,
    #[serde(default)]
    nonce: Option<String>,
}

#[derive(Deserialize)]
struct NestedMsg {
    content: String,
    meta: NestedMeta,
}

#[derive(Deserialize)]
struct NestedMeta {
    content: String,
}

#[test]
fn manifest_matches_catalog_metadata_and_provider_setting() {
    let m = GifProviderSwitcher::manifest_v2();
    assert_eq!(m.base.abi_version, 2);
    assert_eq!(m.base.id, "gifProviderSwitcher");
    assert_eq!(m.base.name, "GifProviderSwitcher");
    assert_eq!(
        m.base.description,
        "Allows you to use Tenor or Giphy GIF search instead of Klipy"
    );
    assert_eq!(m.base.authors, vec!["aerosstube"]);
    assert_eq!(m.base.tags, vec!["Media", "Chat", "Emotes"]);
    assert!(!m.base.default_enabled);
    assert!(!m.base.requires_restart);
    assert_eq!(
        m.base.needs,
        vec![
            Grant::OutgoingMessage,
            Grant::IncomingMessage,
            Grant::DynamicTheme,
            Grant::LocalStore,
        ]
    );
    assert_eq!(m.needs_v2, vec![GrantV2::SettingsPanelSnapshot]);
    assert_eq!(
        m.hooks,
        ImplementedHooks::OUTGOING_MESSAGE.union(ImplementedHooks::INCOMING_MESSAGE)
    );
    assert_eq!(m.base.settings.len(), 1);
    let s = &m.base.settings[0];
    assert_eq!(s.key, "provider");
    assert_eq!(s.label, "Provider");
    assert_eq!(
        s.description,
        "The provider to use. You can also change this directly in the GIF picker"
    );
    assert!(!s.requires_restart);
    match &s.kind {
        SettingKind::Select(spec) => {
            assert_eq!(spec.default_val, "tenor");
            assert_eq!(
                spec.options,
                vec![
                    SelectChoice {
                        label: "Tenor".to_owned(),
                        value: "tenor".to_owned(),
                    },
                    SelectChoice {
                        label: "Giphy".to_owned(),
                        value: "giphy".to_owned(),
                    },
                    SelectChoice {
                        label: "Klipy".to_owned(),
                        value: "klipy".to_owned(),
                    },
                ]
            );
        }
        other => panic!("expected select setting, got {other:?}"),
    }
}

#[test]
fn rewrites_gif_search_links_and_preserves_non_gif_and_direct_media_urls() {
    assert_eq!(
        rewrite_gif_search_url("https://klipy.com/search/cute%20cats", GifProvider::Tenor),
        Some("https://tenor.com/search/cute-cats-gifs".to_owned())
    );
    assert_eq!(
        rewrite_gif_search_url("https://tenor.com/search/happy-dance-gifs", GifProvider::Giphy),
        Some("https://giphy.com/search/happy-dance".to_owned())
    );
    assert_eq!(
        rewrite_gif_search_url("https://giphy.com/search?q=coffee+time", GifProvider::Klipy),
        Some("https://klipy.com/search/coffee-time".to_owned())
    );
    assert_eq!(
        rewrite_gif_search_url("https://klipy.com/gifs/cat-wave", GifProvider::Tenor),
        Some("https://tenor.com/search/cat-wave-gifs".to_owned())
    );
    assert_eq!(
        rewrite_gif_search_url("https://tenor.com/search/cats-gifs", GifProvider::Tenor),
        None
    );

    for untouched in [
        "https://example.com/search/cats",
        "https://tenor.com.evil.example/search/cats",
        "https://media.tenor.com/abc123/cat.gif",
        "https://i.giphy.com/media/abc/giphy.gif",
        "https://tenor.com/view/cat-wave-gif-123456",
        "https://cdn.discordapp.com/attachments/1/2/cat.gif",
        "https://user:pass@klipy.com/search/cats",
    ] {
        assert_eq!(
            rewrite_gif_search_url(untouched, GifProvider::Giphy),
            None,
            "should not rewrite {untouched}"
        );
    }

    assert_eq!(
        rewrite_gif_links_in_text("look https://klipy.com/search/doge!", GifProvider::Tenor),
        Some("look https://tenor.com/search/doge-gifs!".to_owned())
    );
}

#[test]
fn enforces_2000_char_limit_and_persists_provider_preference() {
    let mut h = TestHarnessV2::<GifProviderSwitcher>::new();
    h.enable().expect("enable should succeed");
    assert_eq!(h.plugin().active_provider(), GifProvider::Tenor);
    assert_eq!(
        h.host().v1.store.get(STORE_KEY_PROVIDER).map(String::as_str),
        Some("tenor")
    );
    assert!(h.host().panel_snapshots.contains_key(PANEL_ID));

    let incoming = r#"{"content":"check https://klipy.com/search/cats and https://example.com/foo","nonce":"42"}"#;
    match h.dispatch_incoming(incoming) {
        Verdict::Modified(json) => {
            let parsed: MsgContent = serde_json::from_str(&json).expect("valid json");
            assert_eq!(
                parsed.content,
                "check https://tenor.com/search/cats-gifs and https://example.com/foo"
            );
            assert_eq!(parsed.nonce.as_deref(), Some("42"));
        }
        other => panic!("expected Modified, got {other:?}"),
    }

    // Nested `content` field must stay untouched while top-level `content` rewrites.
    let nested = r#"{"meta":{"content":"https://klipy.com/search/inner"},"content":"https://klipy.com/search/outer"}"#;
    match h.dispatch_outgoing(nested) {
        Verdict::Modified(json) => {
            let parsed: NestedMsg = serde_json::from_str(&json).expect("valid json");
            assert_eq!(parsed.meta.content, "https://klipy.com/search/inner");
            assert_eq!(parsed.content, "https://tenor.com/search/outer-gifs");
        }
        other => panic!("expected Modified, got {other:?}"),
    }

    // Expanding URL past Discord's 2000-character limit must pass untouched.
    let prefix = "a".repeat(DISCORD_MAX_CONTENT_CHARS - "https://klipy.com/search/x".len());
    let at_limit = format!("{prefix}https://klipy.com/search/x");
    assert_eq!(at_limit.chars().count(), DISCORD_MAX_CONTENT_CHARS);
    assert_eq!(rewrite_gif_links_in_text(&at_limit, GifProvider::Tenor), None);

    h.set_setting("provider", SettingValue::String("giphy".to_owned()));
    assert_eq!(h.plugin().active_provider(), GifProvider::Giphy);
    assert_eq!(
        h.host().v1.store.get(STORE_KEY_PROVIDER).map(String::as_str),
        Some("giphy")
    );
    let out = r#"{"content":"https://tenor.com/search/party-gifs"}"#;
    match h.dispatch_outgoing(out) {
        Verdict::Modified(json) => {
            let parsed: MsgContent = serde_json::from_str(&json).expect("valid json");
            assert_eq!(parsed.content, "https://giphy.com/search/party");
        }
        other => panic!("expected Modified, got {other:?}"),
    }

    h.disable();
    assert!(!h.host().panel_snapshots.contains_key(PANEL_ID));
    assert_eq!(h.host().v1.css, None);
    assert_eq!(h.dispatch_outgoing(out), Verdict::Pass);
}
