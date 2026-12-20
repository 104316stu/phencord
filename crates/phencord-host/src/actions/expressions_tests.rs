//! Security, validation, and `actions::rest` dispatch tests for guild emoji and
//! sticker REST helpers.

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   Mutex,
};

use serde_json::json;

use super::{
   expressions::{
      ExpressionError,
      ExpressionRequest,
      MAX_EMOJI_BASE64_BYTES,
      create_guild_emoji,
      delete_guild_emoji,
      delete_guild_sticker,
      list_guild_emojis,
      list_guild_stickers,
      rename_guild_emoji,
      rename_guild_sticker,
      send_expression_request,
   },
   jobs,
   rest::MAX_REST_REQUEST_BODY_BYTES,
   store_addrs::{
      ResolvedStoreActions,
      set_store_addrs_for_tests,
   },
   tests_store::StoreActionsTestGuard,
};
use crate::plugins::api::actions::{
   Method,
   RestResponse,
};

const GUILD_ID: &str = "123456789012345678";
const EMOJI_ID: &str = "234567890123456789";
const STICKER_ID: &str = "345678901234567890";
const PNG_DATA_URI: &str = "data:image/png;base64,iVBORw0KGgo=";

#[test]
fn valid_emoji_and_sticker_requests_match_expected_routes_and_bodies() {
   let list_e = list_guild_emojis(GUILD_ID).expect("valid list emojis");
   assert_eq!(list_e, ExpressionRequest {
      method: Method::Get,
      path:   format!("/guilds/{GUILD_ID}/emojis"),
      body:   None,
   });

   let create_e =
      create_guild_emoji(GUILD_ID, "Cool_Pepe_1", PNG_DATA_URI).expect("valid create emoji");
   assert_eq!(create_e, ExpressionRequest {
      method: Method::Post,
      path:   format!("/guilds/{GUILD_ID}/emojis"),
      body:   Some(json!({
         "name": "Cool_Pepe_1",
         "image": PNG_DATA_URI,
      })),
   });

   let rename_e = rename_guild_emoji(GUILD_ID, EMOJI_ID, "New_Name").expect("valid rename emoji");
   assert_eq!(rename_e, ExpressionRequest {
      method: Method::Patch,
      path:   format!("/guilds/{GUILD_ID}/emojis/{EMOJI_ID}"),
      body:   Some(json!({ "name": "New_Name" })),
   });

   let delete_e = delete_guild_emoji(GUILD_ID, EMOJI_ID).expect("valid delete emoji");
   assert_eq!(delete_e, ExpressionRequest {
      method: Method::Delete,
      path:   format!("/guilds/{GUILD_ID}/emojis/{EMOJI_ID}"),
      body:   None,
   });

   let list_s = list_guild_stickers(GUILD_ID).expect("valid list stickers");
   assert_eq!(list_s, ExpressionRequest {
      method: Method::Get,
      path:   format!("/guilds/{GUILD_ID}/stickers"),
      body:   None,
   });

   let rename_s =
      rename_guild_sticker(GUILD_ID, STICKER_ID, "Wave Hello", "🎉").expect("valid rename sticker");
   assert_eq!(rename_s, ExpressionRequest {
      method: Method::Patch,
      path:   format!("/guilds/{GUILD_ID}/stickers/{STICKER_ID}"),
      body:   Some(json!({
         "name": "Wave Hello",
         "tags": "🎉",
      })),
   });

   let delete_s = delete_guild_sticker(GUILD_ID, STICKER_ID).expect("valid delete sticker");
   assert_eq!(delete_s, ExpressionRequest {
      method: Method::Delete,
      path:   format!("/guilds/{GUILD_ID}/stickers/{STICKER_ID}"),
      body:   None,
   });
}

#[test]
fn invalid_snowflakes_and_injection_attempts_are_rejected_everywhere() {
   let bad_ids = [
      "",
      "00000000000000000",
      "12345",
      "12345678901234567890123",
      "99999999999999999999",
      "../users/@me",
      "123456789012345678/../../auth/sessions",
      "123456789012345678\r\nX-Inject: 1",
      "123456789012345678\n",
      "123456789012345678?limit=1",
      "123456789012345678#frag",
      "123456789012345678%2f..",
      " 123456789012345678",
      "123456789012345678 ",
      "12345678901234567a",
   ];
   for bad in bad_ids {
      assert_eq!(
         list_guild_emojis(bad),
         Err(ExpressionError::InvalidSnowflake)
      );
      assert_eq!(
         create_guild_emoji(bad, "ok_name", PNG_DATA_URI),
         Err(ExpressionError::InvalidSnowflake)
      );
      assert_eq!(
         rename_guild_emoji(bad, EMOJI_ID, "ok_name"),
         Err(ExpressionError::InvalidSnowflake)
      );
      assert_eq!(
         rename_guild_emoji(GUILD_ID, bad, "ok_name"),
         Err(ExpressionError::InvalidSnowflake)
      );
      assert_eq!(
         delete_guild_emoji(bad, EMOJI_ID),
         Err(ExpressionError::InvalidSnowflake)
      );
      assert_eq!(
         delete_guild_emoji(GUILD_ID, bad),
         Err(ExpressionError::InvalidSnowflake)
      );
      assert_eq!(
         list_guild_stickers(bad),
         Err(ExpressionError::InvalidSnowflake)
      );
      assert_eq!(
         rename_guild_sticker(bad, STICKER_ID, "Wave", "smile"),
         Err(ExpressionError::InvalidSnowflake)
      );
      assert_eq!(
         rename_guild_sticker(GUILD_ID, bad, "Wave", "smile"),
         Err(ExpressionError::InvalidSnowflake)
      );
      assert_eq!(
         delete_guild_sticker(bad, STICKER_ID),
         Err(ExpressionError::InvalidSnowflake)
      );
      assert_eq!(
         delete_guild_sticker(GUILD_ID, bad),
         Err(ExpressionError::InvalidSnowflake)
      );
   }
}

#[test]
fn emoji_name_validation_enforces_strict_ascii_pattern_and_bounds() {
   assert!(rename_guild_emoji(GUILD_ID, EMOJI_ID, "ab").is_ok());
   let max_name = "a".repeat(32);
   assert!(create_guild_emoji(GUILD_ID, &max_name, PNG_DATA_URI).is_ok());

   let too_long = "a".repeat(33);
   let bad_names = [
      "",
      "a",
      too_long.as_str(),
      "has space",
      "has-dash",
      ":colon:",
      "pepe\r\n",
      "pepe/evil",
      "pepe\"quote",
      "pepe\0nul",
      "смайл",
      "🔥",
   ];
   for bad in bad_names {
      assert_eq!(
         create_guild_emoji(GUILD_ID, bad, PNG_DATA_URI),
         Err(ExpressionError::InvalidEmojiName),
         "create should reject {bad:?}"
      );
      assert_eq!(
         rename_guild_emoji(GUILD_ID, EMOJI_ID, bad),
         Err(ExpressionError::InvalidEmojiName),
         "rename should reject {bad:?}"
      );
   }
}

#[test]
fn image_data_uri_enforces_mime_allowlist_base64_grammar_and_size_cap() {
   let allowed = [
      "data:image/png;base64,YQ==",
      "data:image/jpeg;base64,YWI=",
      "data:image/gif;base64,YWJj",
      "data:image/webp;base64,YWJjZA==",
   ];
   for uri in allowed {
      assert!(
         create_guild_emoji(GUILD_ID, "valid_name", uri).is_ok(),
         "should accept {uri}"
      );
   }

   const {
      assert!(MAX_EMOJI_BASE64_BYTES + 128 <= MAX_REST_REQUEST_BODY_BYTES);
   }
   let max_payload = "A".repeat(MAX_EMOJI_BASE64_BYTES);
   let max_uri = format!("data:image/png;base64,{max_payload}");
   assert!(create_guild_emoji(GUILD_ID, "max_ok", &max_uri).is_ok());

   let oversized = format!(
      "data:image/png;base64,{}AAAA",
      "A".repeat(MAX_EMOJI_BASE64_BYTES)
   );
   assert_eq!(
      create_guild_emoji(GUILD_ID, "too_big", &oversized),
      Err(ExpressionError::ImageTooLarge)
   );
   let oversized_garbage = format!(
      "data:image/png;base64,{}!",
      "!".repeat(MAX_EMOJI_BASE64_BYTES)
   );
   assert_eq!(
      create_guild_emoji(GUILD_ID, "too_big_junk", &oversized_garbage),
      Err(ExpressionError::ImageTooLarge)
   );

   let rejected = [
      "",
      "https://cdn.discordapp.com/emojis/1.png",
      "javascript:alert(1)",
      "data:image/svg+xml;base64,PHN2Zz4=",
      "data:text/html;base64,PGh0bWw+",
      "data:image/jpg;base64,AAAA",
      "data:image/png;charset=utf-8;base64,AAAA",
      "data:image/png,AAAA",
      "DATA:image/png;base64,AAAA",
      "data:image/png;base64,",
      "data:image/png;base64,AAA",
      "data:image/png;base64,====",
      "data:image/png;base64,A===",
      "data:image/png;base64,AB=C",
      "data:image/png;base64,AA-A",
      "data:image/png;base64,AA_A",
      "data:image/png;base64,AA A",
      "data:image/png;base64,AA\r\n",
      "data:image/png;base64,AAAA ",
   ];
   for uri in rejected {
      assert_eq!(
         create_guild_emoji(GUILD_ID, "valid_name", uri),
         Err(ExpressionError::InvalidImageDataUri),
         "should reject {uri:?}"
      );
   }
}

#[test]
fn sticker_name_and_tags_enforce_bounds_and_control_char_hygiene() {
   assert!(rename_guild_sticker(GUILD_ID, STICKER_ID, "ab", "x").is_ok());
   let max_name = "я".repeat(30);
   let max_tags = "🎉".repeat(200);
   assert!(rename_guild_sticker(GUILD_ID, STICKER_ID, &max_name, &max_tags).is_ok());

   let name_31 = "a".repeat(31);
   let bad_names = [
      "",
      "a",
      "   ",
      " lead",
      "trail ",
      "line\nbreak",
      "crlf\r\n",
      "bidi\u{202E}name",
      "c1\u{0085}name",
      name_31.as_str(),
   ];
   for bad in bad_names {
      assert_eq!(
         rename_guild_sticker(GUILD_ID, STICKER_ID, bad, "smile"),
         Err(ExpressionError::InvalidStickerName),
         "should reject sticker name {bad:?}"
      );
   }

   let tags_201 = "t".repeat(201);
   let bad_tags = [
      "",
      "   ",
      " lead",
      "trail ",
      "tag\r\n",
      "tag\x00",
      "bidi\u{2066}tag",
      tags_201.as_str(),
   ];
   for bad in bad_tags {
      assert_eq!(
         rename_guild_sticker(GUILD_ID, STICKER_ID, "Wave", bad),
         Err(ExpressionError::InvalidStickerTags),
         "should reject sticker tags {bad:?}"
      );
   }
}

#[test]
fn send_expression_request_rejects_disallowed_paths_and_dispatches_via_actions_rest() {
   let g = StoreActionsTestGuard::new();
   g.set_full_addrs();
   g.enable_rest_intercept();

   let bad_paths = [
      format!("/api/v9/guilds/{GUILD_ID}/emojis"),
      format!("/guilds/{GUILD_ID}/../users/@me"),
      format!("/guilds/{GUILD_ID}/emojis\r\nX-Inject: 1"),
      format!("/guilds/{GUILD_ID}/tokens"),
      "/users/@me/invites".to_owned(),
      "/auth/sessions".to_owned(),
   ];
   for path in bad_paths {
      let req = ExpressionRequest {
         method: Method::Get,
         path,
         body: None,
      };
      assert_eq!(
         send_expression_request(req, |_| panic!("must not dispatch")),
         Err(ExpressionError::DisallowedPath)
      );
   }
   jobs::on_ui_thread();
   assert!(g.take_rest_calls().is_empty());

   let reqs = [
      list_guild_emojis(GUILD_ID).unwrap(),
      create_guild_emoji(GUILD_ID, "pepe_hi", PNG_DATA_URI).unwrap(),
      rename_guild_emoji(GUILD_ID, EMOJI_ID, "pepe_bye").unwrap(),
      delete_guild_emoji(GUILD_ID, EMOJI_ID).unwrap(),
      list_guild_stickers(GUILD_ID).unwrap(),
      rename_guild_sticker(GUILD_ID, STICKER_ID, "Hi", "wave").unwrap(),
      delete_guild_sticker(GUILD_ID, STICKER_ID).unwrap(),
   ];
   let got = Arc::new(Mutex::new(Vec::new()));
   for req in reqs {
      let got_c = Arc::clone(&got);
      assert_eq!(
         send_expression_request(req, move |res| {
            got_c.lock().unwrap().push(res.ok().map(|r| r.status));
         }),
         Ok(true)
      );
   }
   jobs::on_ui_thread();

   let calls = g.take_rest_calls();
   assert_eq!(calls.len(), 7);
   assert_eq!(calls[0].method, Method::Get);
   assert_eq!(calls[0].path, format!("/guilds/{GUILD_ID}/emojis"));
   assert_eq!(calls[0].body, None);
   assert_eq!(calls[1].method, Method::Post);
   assert_eq!(calls[1].path, format!("/guilds/{GUILD_ID}/emojis"));
   assert_eq!(
      calls[1]
         .body
         .as_deref()
         .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok()),
      Some(json!({ "name": "pepe_hi", "image": PNG_DATA_URI }))
   );
   assert_eq!(calls[2].method, Method::Patch);
   assert_eq!(
      calls[2].path,
      format!("/guilds/{GUILD_ID}/emojis/{EMOJI_ID}")
   );
   assert_eq!(
      calls[2]
         .body
         .as_deref()
         .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok()),
      Some(json!({ "name": "pepe_bye" }))
   );
   assert_eq!(calls[3].method, Method::Delete);
   assert_eq!(
      calls[3].path,
      format!("/guilds/{GUILD_ID}/emojis/{EMOJI_ID}")
   );
   assert_eq!(calls[3].body, None);
   assert_eq!(calls[4].method, Method::Get);
   assert_eq!(calls[4].path, format!("/guilds/{GUILD_ID}/stickers"));
   assert_eq!(calls[5].method, Method::Patch);
   assert_eq!(
      calls[5].path,
      format!("/guilds/{GUILD_ID}/stickers/{STICKER_ID}")
   );
   assert_eq!(
      calls[5]
         .body
         .as_deref()
         .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok()),
      Some(json!({ "name": "Hi", "tags": "wave" }))
   );
   assert_eq!(calls[6].method, Method::Delete);
   assert_eq!(
      calls[6].path,
      format!("/guilds/{GUILD_ID}/stickers/{STICKER_ID}")
   );

   for call in calls {
      g.deliver_rest(
         call.slot_id,
         Ok(RestResponse {
            status: 200,
            body:   b"{}".to_vec(),
         }),
      );
   }
   g.drain();
   assert_eq!(*got.lock().unwrap(), vec![Some(200); 7]);

   set_store_addrs_for_tests(Some(ResolvedStoreActions::default()));
   assert_eq!(
      send_expression_request(list_guild_emojis(GUILD_ID).unwrap(), |_| {
         panic!("must not run")
      }),
      Ok(false)
   );
}
