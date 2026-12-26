use super::*;

fn look() -> CardLook {
   CardLook {
      window:  [7, 13, 24],
      chat:    [11, 20, 34],
      message: [17, 29, 47],
      strong:  [240, 245, 252],
      text:    [204, 216, 232],
      muted:   [143, 162, 187],
      accent:  [255, 178, 122],
      link:    [141, 195, 255],
      cover:   0.5,
      dim:     0.05,
   }
}

#[test]
#[ignore = "writes a picture to look at"]
fn picture_to_look_at() {
   let dir = std::path::PathBuf::from(std::env::var("CARD_DIR").unwrap());
   let picture = crate::picture::load_picture(&dir.join("blue-hour.webp")).unwrap();
   std::fs::write(
      dir.join("card.png"),
      draw_card(&look(), Some(&picture)).unwrap(),
   )
   .unwrap();
   std::fs::write(
      dir.join("card-plain.png"),
      draw_card(&look(), None).unwrap(),
   )
   .unwrap();
}

fn solid_image(width: u32, height: u32, rgb: [u8; 3]) -> DecodedImage {
   let mut rgba = Vec::with_capacity((width * height * 4) as usize);
   for _ in 0..(width * height) {
      rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
   }
   DecodedImage {
      width,
      height,
      rgba,
   }
}

fn pixel_at(img: &DecodedImage, x: u32, y: u32) -> [u8; 4] {
   let at = ((y * img.width + x) * 4) as usize;
   [
      img.rgba[at],
      img.rgba[at + 1],
      img.rgba[at + 2],
      img.rgba[at + 3],
   ]
}

#[test]
fn card_and_free_nail_have_expected_size_and_transparent_corners() {
   let want_w = (CARD_WIDTH * SCALE) as u32;
   let want_h = (CARD_HEIGHT * SCALE) as u32;

   let wall = solid_image(64, 64, [200, 80, 40]);
   for png in [
      draw_card(&look(), None).unwrap(),
      draw_card(&look(), Some(&wall)).unwrap(),
      draw_free_nail([160, 170, 180]).unwrap(),
   ] {
      let decoded = crate::picture::decode_picture_bytes(&png).unwrap();
      assert_eq!((decoded.width, decoded.height), (want_w, want_h));
      // Top-left and top-right corners outside the hanging frame are fully
      // transparent.
      assert_eq!(pixel_at(&decoded, 0, 0)[3], 0);
      assert_eq!(pixel_at(&decoded, want_w - 1, 0)[3], 0);
   }
}

#[test]
fn card_middle_reflects_wallpaper_when_present_and_theme_colors_without_one() {
   // Open chat area inside the frame (x_rel=215, y_rel=45 -> card x=221, y=75
   // -> pixel (442, 150)), clear of avatars, message bars, and buttons.
   let chat_px = (442, 150);
   // Open left window strip inside the frame (x_rel=25, y_rel=120 -> card
   // x=31, y=150 -> pixel (62, 300)), clear of servers and channel bars.
   let win_px = (62, 300);

   let mut base_look = look();
   base_look.window = [20, 40, 60];
   base_look.chat = [30, 80, 130];
   base_look.cover = 0.25;
   base_look.dim = 0.0;

   // Without wallpaper, the frame paints opaque theme colors (window + chat).
   let plain = crate::picture::decode_picture_bytes(&draw_card(&base_look, None).unwrap()).unwrap();
   let plain_chat = pixel_at(&plain, chat_px.0, chat_px.1);
   let plain_win = pixel_at(&plain, win_px.0, win_px.1);
   assert_eq!(plain_chat, [30, 80, 130, 255]);
   assert_eq!(plain_win, [20, 40, 60, 255]);

   // With a bright red wallpaper, the open middle of the frame shifts strongly
   // toward red; with a bright blue wallpaper, it shifts strongly toward blue.
   let red_wall = solid_image(64, 64, [245, 30, 30]);
   let blue_wall = solid_image(64, 64, [30, 30, 245]);
   let red_card =
      crate::picture::decode_picture_bytes(&draw_card(&base_look, Some(&red_wall)).unwrap())
         .unwrap();
   let blue_card =
      crate::picture::decode_picture_bytes(&draw_card(&base_look, Some(&blue_wall)).unwrap())
         .unwrap();

   let red_mid = pixel_at(&red_card, chat_px.0, chat_px.1);
   let blue_mid = pixel_at(&blue_card, chat_px.0, chat_px.1);
   assert_eq!(red_mid[3], 255);
   assert!(
      red_mid[0] > red_mid[1].saturating_add(80) && red_mid[0] > red_mid[2].saturating_add(80),
      "red wallpaper middle pixel should look red, got {red_mid:?}"
   );
   assert!(
      blue_mid[2] > blue_mid[0].saturating_add(80) && blue_mid[2] > blue_mid[1].saturating_add(80),
      "blue wallpaper middle pixel should look blue, got {blue_mid:?}"
   );

   // Higher `dim` darkens the wallpaper visible through the frame.
   let mut dimmed_look = base_look;
   dimmed_look.dim = 0.7;
   let dimmed_card =
      crate::picture::decode_picture_bytes(&draw_card(&dimmed_look, Some(&red_wall)).unwrap())
         .unwrap();
   let dimmed_mid = pixel_at(&dimmed_card, chat_px.0, chat_px.1);
   assert!(
      dimmed_mid[0] + 40 < red_mid[0],
      "dim should darken wallpaper: normal={red_mid:?}, dimmed={dimmed_mid:?}"
   );
}

#[test]
fn a_picture_without_points_leaves_the_card_plain() {
   let plain = draw_card(&look(), None).unwrap();
   for [width, height] in [[0, 0], [0, 40], [40, 0]] {
      let nothing = DecodedImage {
         width,
         height,
         rgba: Vec::new(),
      };
      assert!(
         draw_card(&look(), Some(&nothing)).unwrap() == plain,
         "{width} x {height}"
      );
   }
   let picture = solid_image(40, 30, [200, 40, 40]);
   let strange = CardLook {
      dim: f32::NAN,
      cover: f32::INFINITY,
      ..look()
   };
   let clear = CardLook {
      dim: 0.0,
      cover: 0.0,
      ..look()
   };
   assert!(
      draw_card(&strange, Some(&picture)).unwrap() == draw_card(&clear, Some(&picture)).unwrap()
   );
}
