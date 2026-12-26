use super::{
   super::skin,
   *,
};

const SIZE: [f64; 2] = [376.0, 164.0];

fn prompt(change: impl FnOnce(&mut WinRenderMode)) -> WinRenderMode {
   let mut mode = WinRenderMode::Prompt {
      tone:               PromptTone::Update,
      title:              "Phencord Update Available".to_owned(),
      header_meta:        PromptHeaderMeta::VersionTransition {
         current: "v0.3.8".to_owned(),
         target:  "v0.3.9 · Beta".to_owned(),
      },
      body:               "Download it and restart Discord.".to_owned(),
      primary_label:      "Update & Restart".to_owned(),
      secondary_label:    Some("Later".to_owned()),
      single_button:      false,
      show_close:         true,
      progress:           PromptProgress::Hidden,
      is_busy:            false,
      is_error:           false,
      is_complete:        false,
      hover:              PromptHit::None,
      displayed_progress: 0.0,
      shimmer_pos:        0.0,
      icon_bob_px:        0.0,
      medallion_pulse:    0.0,
   };
   change(&mut mode);
   mode
}

fn drawn(mode: &WinRenderMode, scale: f64) -> (Vec<u8>, Vec<Text>) {
   let [width, height] = SIZE.map(|side| (side * scale).round() as usize);
   let mut pixels = vec![0; width * height * 4];
   let texts = draw(
      &mut Canvas::new(&mut pixels, width, scale),
      &skin::plain(),
      mode,
      SIZE,
      false,
      &|text, font| text.chars().count() as f64 * font.size * 0.55,
   );
   (pixels, texts)
}

#[test]
fn every_text_stays_on_the_card() {
   let long = "v0.4.0-nightly.20270115.1234 with a very long name".to_owned();
   let modes = [
      WinRenderMode::Plain {
         title: "Friend online".to_owned(),
         body:  "Mia joined".to_owned(),
      },
      prompt(|_| {}),
      prompt(|mode| {
         let WinRenderMode::Prompt { header_meta, .. } = mode else {
            return;
         };
         *header_meta = PromptHeaderMeta::VersionTransition {
            current: long.clone(),
            target:  long.clone(),
         };
      }),
      prompt(|mode| {
         let WinRenderMode::Prompt {
            progress, is_busy, ..
         } = mode
         else {
            return;
         };
         *is_busy = true;
         *progress = PromptProgress::Determinate {
            fraction: 0.5,
            meta:     Some("50% · 3.2 / 6.5 MB".to_owned()),
         };
      }),
   ];
   for (mode, count) in modes.iter().zip([2, 7, 7, 8]) {
      let (_, texts) = drawn(mode, 1.0);
      let words: Vec<_> = texts.iter().map(|text| text.text.as_str()).collect();
      assert_eq!(texts.len(), count, "{words:?}");
      for text in &texts {
         let PromptRect {
            x,
            y,
            width,
            height,
         } = text.rect;
         assert!(
            x >= 0.0 && y >= 0.0 && x + width <= SIZE[0] && y + height <= SIZE[1],
            "{text:?} leaves the card"
         );
      }
      // Two texts in one line do not lie on each other.
      for pair in texts.windows(2) {
         if pair[0].rect.y == pair[1].rect.y {
            let end = pair[0].rect.x + pair[0].rect.width;
            assert!(end <= pair[1].rect.x, "{pair:?}");
         }
      }
   }
}

#[test]
fn what_the_mouse_is_on_changes_and_nothing_else_does() {
   let (before, _) = drawn(&prompt(|_| {}), 1.0);
   let layout = PromptLayout::STANDARD;
   for (at, place) in [
      (PromptHit::PrimaryButton, layout.primary_btn),
      (PromptHit::SecondaryButton, layout.secondary_btn),
      (PromptHit::CloseButton, layout.close_btn),
   ] {
      let (after, _) = drawn(
         &prompt(|mode| {
            let WinRenderMode::Prompt { hover, .. } = mode else {
               return;
            };
            *hover = at;
         }),
         1.0,
      );
      let mut changed = 0;
      for (i, (old, new)) in before.chunks(4).zip(after.chunks(4)).enumerate() {
         if old != new {
            let [x, y] = [(i % 376) as f64 + 0.5, (i / 376) as f64 + 0.5];
            assert!(place.contains(x, y), "{at:?} changed {x}, {y}");
            changed += 1;
         }
      }
      assert!(changed > 300, "{at:?} shows nothing: {changed}");
   }
}

#[test]
fn every_kind_of_card_has_its_own_icon() {
   let place = PromptLayout::STANDARD.medallion;
   let icon = |tone: PromptTone| {
      let (pixels, _) = drawn(
         &prompt(|mode| {
            let WinRenderMode::Prompt { tone: own, .. } = mode else {
               return;
            };
            *own = tone;
         }),
         2.0,
      );
      let rows = (place.y * 2.0) as usize..((place.y + place.height) * 2.0) as usize;
      rows
         .flat_map(|y| pixels[(y * 752 + place.x as usize * 2) * 4..][..272].to_vec())
         .collect::<Vec<_>>()
   };
   let icons = [
      PromptTone::Update,
      PromptTone::Warning,
      PromptTone::Success,
      PromptTone::Holiday,
   ]
   .map(icon);
   for (i, icon) in icons.iter().enumerate() {
      assert!(icons[i + 1..].iter().all(|other| other != icon), "{i}");
   }
}

#[test]
fn holiday_prompt_texts_stay_on_card_and_do_not_overlap() {
   let mode = prompt(|mode| {
      let WinRenderMode::Prompt {
         tone,
         title,
         header_meta,
         body,
         primary_label,
         secondary_label,
         ..
      } = mode
      else {
         return;
      };
      *tone = PromptTone::Holiday;
      *title = "Happy New Year!".to_owned();
      *header_meta = PromptHeaderMeta::StatusBadges {
         subject: "New Year theme".to_owned(),
         status:  "Put on for you".to_owned(),
      };
      *body = "Discord got a knitted sweater, and it is snowing. Your mouse sweeps the snow \
               away. Keep it on until January 25?"
         .to_owned();
      *primary_label = "Keep It On".to_owned();
      *secondary_label = Some("Take It Off".to_owned());
   });
   let (_, texts) = drawn(&mode, 1.0);
   assert!(texts.iter().any(|t| t.text == "Happy New Year!"));
   assert!(texts.iter().any(|t| t.text == "New Year theme"));
   assert!(texts.iter().any(|t| t.text == "Put on for you"));
   assert!(texts.iter().any(|t| t.text == "Keep It On"));
   assert!(texts.iter().any(|t| t.text == "Take It Off"));
   for text in &texts {
      let PromptRect {
         x,
         y,
         width,
         height,
      } = text.rect;
      assert!(
         x >= 0.0 && y >= 0.0 && x + width <= SIZE[0] && y + height <= SIZE[1],
         "{text:?} leaves the card"
      );
   }
   for pair in texts.windows(2) {
      if pair[0].rect.y == pair[1].rect.y {
         let end = pair[0].rect.x + pair[0].rect.width;
         assert!(end <= pair[1].rect.x, "{pair:?}");
      }
   }
}
