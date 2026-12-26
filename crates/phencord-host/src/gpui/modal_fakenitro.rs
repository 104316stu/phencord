//! FakeNitro plugin settings modal (floating popup card and inline fallback).

use std::sync::PoisonError;

use phencord_common::PhencordConfig;

use super::{
   actions::Action,
   builder::Builder,
   builder_page::ROW_GAP,
   modal_plugin::is_favorite_id,
   modal_window::Head,
   raw_div::RawDiv,
   state::{
      OPEN_SELECT,
      OpenSelect,
   },
};
use crate::native_input::InputField;

fn settings(b: &Builder, cfg: &PhencordConfig) -> RawDiv {
   let mut body = b.v_stack(ROW_GAP);
   let open_sel = *OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner);
   let fn_cfg = &cfg.fake_nitro;
   // 1. Enable Emoji Bypass
   body = b.push_div(
      body,
      b.switch_row(
         "pc-fn-emoji",
         "Enable Emoji Bypass",
         "Send emoji that need Nitro, even where custom emoji are not allowed",
         fn_cfg.enable_emoji_bypass,
         Action::ToggleFakeNitroEmoji,
      ),
   );

   // 2. Emoji Size native Discord Mana::Select dropdown (all 11 Vencord
   //    mediaSizes: 16..=1024)
   {
      let native_opts: Vec<(String, String)> = crate::fakenitro::MEDIA_SIZES
         .iter()
         .map(|&sz| (sz.to_string(), format!("{sz}px")))
         .collect();
      let sel_el = b
         .native_select(
            "pc-fn-sel-esz",
            "Select emoji size",
            &fn_cfg.emoji_size.to_string(),
            &native_opts,
            Action::SelectFakeNitroEmojiSize,
         )
         .unwrap_or_else(|| {
            let opts = crate::fakenitro::MEDIA_SIZES
               .iter()
               .map(|&sz| {
                  (
                     format!("{sz}px"),
                     fn_cfg.emoji_size == sz,
                     Action::SetFakeNitroEmojiSize(sz),
                  )
               })
               .collect();
            b.select_dropdown(
               "pc-fn-sel-esz",
               1,
               open_sel == OpenSelect::EmojiSize,
               &format!("{}px", fn_cfg.emoji_size),
               opts,
            )
         });
      body = b.push_div(
         body,
         b.setting(
            "Emoji Size",
            "How large the emoji you send are",
            Some(sel_el),
         ),
      );
   }

   // 3. Transform Emojis
   body = b.push_div(
      body,
      b.switch_row(
         "pc-fn-tr-emoji",
         "Transform Emojis",
         "Show emoji sent this way like real ones, only on your screen",
         fn_cfg.transform_emojis,
         Action::ToggleFakeNitroTransformEmojis,
      ),
   );

   // 4. Enable Sticker Bypass
   body = b.push_div(
      body,
      b.switch_row(
         "pc-fn-sticker",
         "Enable Sticker Bypass",
         "Send stickers that need Nitro as pictures, where the channel allows them. Some of Discord's own stay locked.",
         fn_cfg.enable_sticker_bypass,
         Action::ToggleFakeNitroSticker,
      ),
   );

   // 5. Sticker Size native Discord Mana::Select dropdown (all 11 Vencord
   //    mediaSizes: 16..=1024)
   {
      let native_opts: Vec<(String, String)> = crate::fakenitro::MEDIA_SIZES
         .iter()
         .map(|&sz| (sz.to_string(), format!("{sz}px")))
         .collect();
      let sel_el = b
         .native_select(
            "pc-fn-sel-ssz",
            "Select sticker size",
            &fn_cfg.sticker_size.to_string(),
            &native_opts,
            Action::SelectFakeNitroStickerSize,
         )
         .unwrap_or_else(|| {
            let opts = crate::fakenitro::MEDIA_SIZES
               .iter()
               .map(|&sz| {
                  (
                     format!("{sz}px"),
                     fn_cfg.sticker_size == sz,
                     Action::SetFakeNitroStickerSize(sz),
                  )
               })
               .collect();
            b.select_dropdown(
               "pc-fn-sel-ssz",
               2,
               open_sel == OpenSelect::StickerSize,
               &format!("{}px", fn_cfg.sticker_size),
               opts,
            )
         });
      body = b.push_div(
         body,
         b.setting(
            "Sticker Size",
            "How large the stickers you send are",
            Some(sel_el),
         ),
      );
   }

   // 6. Transform Stickers
   body = b.push_div(
      body,
      b.switch_row(
         "pc-fn-tr-sticker",
         "Transform Stickers",
         "Show stickers sent this way like real ones, only on your screen",
         fn_cfg.transform_stickers,
         Action::ToggleFakeNitroTransformStickers,
      ),
   );

   // 7. Transform Compound Sentence
   body = b.push_div(
      body,
      b.switch_row(
         "pc-fn-compound",
         "Transform Compound Sentence",
         "Show emoji and stickers sent this way like real ones in messages with other text too",
         fn_cfg.transform_compound_sentence,
         Action::ToggleFakeNitroCompound,
      ),
   );

   // 8. Enable Stream Quality Bypass
   body = b.push_div(
      body,
      b.switch_row(
         "pc-fn-stream",
         "Enable Stream Quality Bypass",
         "Share your screen in the quality that needs Nitro",
         fn_cfg.enable_stream_quality_bypass,
         Action::ToggleFakeNitroStream,
      ),
   );

   // 9. Use Hyper Links
   body = b.push_div(
      body,
      b.switch_row(
         "pc-fn-hyper",
         "Use Hyper Links",
         "Hide the long address of the picture behind a short text",
         fn_cfg.use_hyperlinks,
         Action::ToggleFakeNitroHyperlinks,
      ),
   );

   // 10. Hyper Link Text — 100% native in-Discord text input (click to
   //     type/paste directly!)
   {
      let input = b.text_input(
         InputField::FakeNitroHyperlinkText,
         &fn_cfg.hyperlink_text,
         "{{NAME}}",
      );
      body = b.push_div(
         body,
         b.setting(
            "Hyper Link Text",
            "The short text for Use Hyper Links. {{NAME}} becomes the name of the emoji, or the word sticker.",
            Some(input),
         ),
      );
   }

   // 11. Disable Embed Permission Check
   body = b.push_div(
      body,
      b.switch_row(
         "pc-fn-embed-chk",
         "Disable Embed Permission Check",
         "Skip the warning you get in channels that show links without a picture",
         fn_cfg.disable_embed_permission_check,
         Action::ToggleFakeNitroDisableEmbedCheck,
      ),
   );

   // 12. Enable Client Themes
   body = b.push_div(
      body,
      b.switch_row(
         "pc-fn-themes",
         "Enable Client Themes",
         "Unlock Nitro themes, only on your computer",
         fn_cfg.enable_client_themes,
         Action::ToggleFakeNitroThemes,
      ),
   );

   b.push_div(
      body,
      b.reset_button("pc-fn-reset", Action::ResetFakeNitroDefaults),
   )
}

pub(super) fn build_fakenitro_popup_card(b: &Builder, cfg: &PhencordConfig) -> RawDiv {
   let spec = &crate::plugins::FAKENITRO_SPEC;
   let tags = ["Emotes", "Appearance", "Customisation", "Chat"];
   let head = Head {
      title: "FakeNitro",
      note:  spec.description,
      icons: b.modal_header_actions("fakenitro", is_favorite_id(cfg, "fakenitro")),
      pills: tags.iter().map(|tag| b.tag_pill(tag)).collect(),
   };
   let mut sections = Vec::new();
   sections.extend(b.plugin_modal_notice(spec.id));
   sections.push(b.page_section("Settings", "", settings(b, cfg)));
   let about = b.facts([("Made by", "aerosstube")]);
   sections.push(b.page_section("About", "", about));
   b.window("pc-fn-modal-scroll", head, sections)
}

pub(super) fn render_fakenitro_modal_inline(
   b: &Builder,
   root: RawDiv,
   cfg: &PhencordConfig,
) -> RawDiv {
   b.push_div(root, build_fakenitro_popup_card(b, cfg))
}
