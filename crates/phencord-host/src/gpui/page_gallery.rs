//! The wall on the Themes page. Every theme is a picture that hangs on a nail,
//! one click puts it on and another one takes it off. The first one is
//! Discord's own look.

use phencord_backdrop::card::{
   CARD_HEIGHT,
   CARD_WIDTH,
   FRAME,
   Frame,
};
use phencord_common::{
   PhencordConfig,
   PhencordPaths,
   config::{
      BackdropConfig,
      BackdropFit,
   },
};
use phencord_themes::ThemeEngine;

use super::{
   actions::Action,
   builder::Builder,
   builder_page::ROW_GAP,
   raw_div::RawDiv,
   state::OpenSelect,
   style::{
      ALIGN_CENTER,
      BtnSize,
      BtnVariant,
      CURSOR_POINTER,
      FLEX_WRAP,
      JUSTIFY_CENTER,
      POSITION_ABSOLUTE,
      POSITION_RELATIVE,
      gpui_px,
   },
};
use crate::{
   gallery::{
      self,
      Entry,
      FREE_NAIL,
      Group,
      Kind,
   },
   native_input,
};

/// Three cards stand beside each other on a page as wide as Discord's own.
const SHOWN: f32 = 11.0 / 12.0;
const WIDTH: f32 = CARD_WIDTH * SHOWN;
const HEIGHT: f32 = CARD_HEIGHT * SHOWN;
/// The framed picture on a card.
const PICTURE: Frame = Frame {
   x:      FRAME.x * SHOWN,
   y:      FRAME.y * SHOWN,
   width:  FRAME.width * SHOWN,
   height: FRAME.height * SHOWN,
   radius: FRAME.radius * SHOWN,
};

/// Ring around the picture that is on, the same as Discord's own Appearance
/// page has around a color.
const RING: f32 = 3.0;
const RING_GAP: f32 = 2.0;
const CHECK_SIZE: f32 = 24.0;

const GROUPS: [(Group, &str, &str); 3] = [
   (
      Group::Wallpapers,
      "With a wallpaper",
      "Click a picture to put it on. Default brings back Discord's own look.",
   ),
   (Group::Colors, "Colors only", ""),
   (
      Group::Yours,
      "Yours",
      "Hang up any picture. It becomes a theme with colors to match.",
   ),
];

pub(super) struct GallerySection<'a> {
   pub(super) title:         &'static str,
   pub(super) note:          &'static str,
   pub(super) entries:       Vec<&'a Entry>,
   pub(super) show_add_card: bool,
}

pub(super) struct GalleryPlan<'a> {
   pub(super) sections:       Vec<GallerySection<'a>>,
   pub(super) show_wallpaper: bool,
}

pub(super) fn gallery_plan<'a>(
   entries: &'a [Entry],
   supports_wallpaper: bool,
   has_shown_wallpaper: bool,
) -> GalleryPlan<'a> {
   if !supports_wallpaper {
      let mut sections = vec![GallerySection {
         title:         "Colors only",
         note:          "Default brings back Discord's own look.",
         entries:       entries
            .iter()
            .filter(|e| matches!(e.group, Group::Wallpapers | Group::Colors))
            .collect(),
         show_add_card: false,
      }];
      let yours: Vec<&'a Entry> = entries
         .iter()
         .filter(|e| e.group == Group::Yours && e.kind == Kind::Theme)
         .collect();
      if !yours.is_empty() {
         sections.push(GallerySection {
            title:         "Yours",
            note:          "",
            entries:       yours,
            show_add_card: false,
         });
      }
      return GalleryPlan {
         sections,
         show_wallpaper: false,
      };
   }

   let sections = GROUPS
      .into_iter()
      .map(|(group, title, note)| {
         GallerySection {
            title,
            note,
            entries: entries
               .iter()
               .filter(|entry| entry.group == group)
               .collect(),
            show_add_card: group == Group::Yours,
         }
      })
      .collect();
   GalleryPlan {
      sections,
      show_wallpaper: has_shown_wallpaper,
   }
}

pub(super) fn render_gallery(
   b: &Builder,
   mut root: RawDiv,
   paths: &PhencordPaths,
   cfg: &PhencordConfig,
) -> RawDiv {
   let mode = ThemeEngine::global().active_mode();
   let entries = gallery::entries(paths, mode, native_input::schedule_ui_refresh);
   let supports_wallpaper = phencord_backdrop::supports_wallpaper();
   let shown = crate::wallpaper::shown().filter(|_| supports_wallpaper);
   let own_backdrop = ThemeEngine::global().active_backdrop();
   let theme_snows = own_backdrop.is_some_and(|own| own.snow == Some(true));
   let falling = shown.as_ref().filter(|_| theme_snows);
   let lying = should_show_lying_snow_row().then(|| crate::wallpaper::effective_lying_snow(cfg));
   if let Some(snow) = snow(b, falling.map(|backdrop| backdrop.snow), lying) {
      root = b.push_div(root, snow);
   }
   let plan = gallery_plan(&entries, supports_wallpaper, shown.is_some());
   for section in plan.sections {
      let mut wall = b.style_div(b.flex(b.raw_div()), |s| {
         s.flex_wrap(FLEX_WRAP);
         s.gap(4.0, 12.0);
         // The frames line up with the text, the shadows stick out.
         s.margin(0.0, 0.0, 0.0, -PICTURE.x);
      });
      for entry in section.entries {
         let is_on = is_on(entry, cfg, shown.as_ref());
         wall = b.push_div(wall, picture(b, entry, is_on));
      }
      if section.show_add_card {
         wall = b.push_div(wall, free_nail(b));
      }
      root = b.push_div(root, b.page_section(section.title, section.note, wall));
   }
   if plan.show_wallpaper {
      if let Some(backdrop) = shown {
         root = b.push_div(root, wallpaper(b, &backdrop, theme_snows));
      }
   }
   b.push_div(root, files(b))
}

/// Whether Discord looks like the card. A picture that was chosen for all
/// themes also hangs there without one, and that is not Discord's own look.
fn is_on(entry: &Entry, cfg: &PhencordConfig, wallpaper: Option<&BackdropConfig>) -> bool {
   match entry.kind {
      Kind::Default => cfg.active_theme.is_none() && !wallpaper.is_some_and(|own| own.enabled),
      Kind::Theme => cfg.active_theme.as_deref() == Some(entry.file.as_str()),
      Kind::Picture => false,
   }
}

/// Whether the theme in use lays snow on parts of the window.
pub(super) fn should_show_lying_snow_row() -> bool {
   ThemeEngine::global()
      .active_element_rules()
      .is_some_and(|rules| rules.has_snow_effect())
}

fn click_on(entry: &Entry) -> Action {
   match entry.kind {
      Kind::Default => Action::WearDefault,
      Kind::Theme => Action::WearTheme(entry.file.clone()),
      Kind::Picture => Action::WearPicture(entry.file.clone()),
   }
}

fn picture(b: &Builder, entry: &Entry, is_on: bool) -> RawDiv {
   let mut frame = hanging(b, &entry.file, click_on(entry));
   if is_on {
      frame = b.push_div(frame, ring(b));
      frame = b.push_div(frame, check(b));
   }
   let color = if is_on {
      b.pal.text_strong
   } else {
      b.pal.text_primary
   };
   let weight = if is_on { 600.0 } else { 500.0 };
   let mut label = b.style_div(b.h_row_auto(2.0, false), |s| {
      s.justify_content(JUSTIFY_CENTER);
      s.align_items(ALIGN_CENTER);
      s.min_height(gpui_px(24.0));
   });
   label = b.push_div(label, b.text_line(&entry.name, 14.0, Some(weight), color));
   if entry.group == Group::Yours && entry.kind == Kind::Theme {
      let icon = b.sym.icons.as_ref().map(|icons| icons.info);
      let info = b.icon_button_styled(
         &format!("pc-th-info-{}", entry.file),
         icon,
         "ⓘ",
         "Theme info",
         22.0,
         None,
         Some(b.icon_colors()),
         Action::OpenThemeInfo(entry.file.clone()),
      );
      label = b.push_button(label, b.with_custom_icon_size(info, 18.0));
   }
   under_the_nail(b, frame, label)
}

/// The place for the next picture.
fn free_nail(b: &Builder) -> RawDiv {
   let frame = hanging(b, FREE_NAIL, Action::AddPicture);
   let label = b.style_div(b.h_row_auto(0.0, false), |s| {
      s.justify_content(JUSTIFY_CENTER);
      s.min_height(gpui_px(24.0));
   });
   let label = b.push_div(
      label,
      b.text_line("Add a picture", 14.0, Some(500.0), b.pal.text_primary),
   );
   under_the_nail(b, frame, label)
}

fn under_the_nail(b: &Builder, frame: RawDiv, label: RawDiv) -> RawDiv {
   let mut column = b.style_div(b.flex_col(b.flex(b.raw_div())), |s| {
      s.width(gpui_px(WIDTH));
      s.flex_shrink(0.0);
   });
   column = b.push_div(column, frame);
   b.push_div(column, label)
}

/// A card with the click on it. The card is drawn on another thread, until then
/// its place stays empty.
fn hanging(b: &Builder, card: &str, action: Action) -> RawDiv {
   let mut frame = b.style_div(b.raw_div(), |s| {
      s.position(POSITION_RELATIVE);
      s.size(gpui_px(WIDTH), gpui_px(HEIGHT));
      s.cursor(CURSOR_POINTER);
   });
   if let Some(path) = gallery::card(card) {
      let size = [WIDTH, HEIGHT];
      match b.file_img("phencord-theme-card", &path.to_string_lossy(), size) {
         Some(img) => frame = b.push_div(frame, img),
         None => frame = b.push_div(frame, plain_frame(b)),
      }
   }
   b.on_mouse_down_action(frame, action)
}

/// Where this build of Discord cannot show files, a card is an empty frame.
fn plain_frame(b: &Builder) -> RawDiv {
   b.style_div(over_the_frame(b, 0.0), |s| {
      s.border_widths(1.0, 1.0, 1.0, 1.0);
      s.border_color(b.pal.card_border);
      s.bg(b.pal.card_bg);
   })
}

/// A box over the picture that is `around` points larger on every side.
fn over_the_frame(b: &Builder, around: f32) -> RawDiv {
   let radius = PICTURE.radius + around;
   b.style_div(b.raw_div(), |s| {
      s.position(POSITION_ABSOLUTE);
      s.inset(
         PICTURE.y - around,
         WIDTH - PICTURE.x - PICTURE.width - around,
         HEIGHT - PICTURE.y - PICTURE.height - around,
         PICTURE.x - around,
      );
      s.corner_radii(radius, radius, radius, radius);
   })
}

fn ring(b: &Builder) -> RawDiv {
   b.style_div(over_the_frame(b, RING + RING_GAP), |s| {
      s.border_widths(RING, RING, RING, RING);
      s.border_color(b.pal.accent);
   })
}

fn check(b: &Builder) -> RawDiv {
   let half = CHECK_SIZE / 2.0;
   let badge = b.style_div(b.flex(b.raw_div()), |s| {
      s.position(POSITION_ABSOLUTE);
      s.inset(
         PICTURE.y - half + 2.0,
         WIDTH - PICTURE.x - PICTURE.width - half + 5.0,
         HEIGHT - PICTURE.y - half - 2.0,
         PICTURE.x + PICTURE.width - half - 5.0,
      );
      s.corner_radii(half, half, half, half);
      s.bg(b.pal.accent);
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
      s.text_color(b.pal.on_accent);
   });
   let mark = b.text_line("✓", 14.0, Some(800.0), b.pal.on_accent);
   b.push_div(badge, mark)
}

/// The snow of a theme that brings some, above all pictures: whoever was given
/// the New Year's look finds it at once. `falling` and `lying` are whether it
/// falls and lies, `None` where it cannot.
fn snow(b: &Builder, falling: Option<bool>, lying: Option<bool>) -> Option<RawDiv> {
   if falling.is_none() && lying.is_none() {
      return None;
   }
   let mut body = b.v_stack(ROW_GAP);
   if let Some(is_on) = falling {
      body = b.push_div(body, falling_snow(b, is_on));
   }
   if let Some(is_on) = lying {
      body = b.push_div(body, lying_snow(b, is_on));
   }
   Some(b.page_section("Snow", "", body))
}

fn falling_snow(b: &Builder, is_on: bool) -> RawDiv {
   b.switch_row(
      "pc-th-snow",
      "Falling snow",
      "It falls behind the messages while Discord is in front",
      is_on,
      Action::ToggleSnow,
   )
}

fn lying_snow(b: &Builder, is_on: bool) -> RawDiv {
   b.switch_row(
      "pc-th-lying-snow",
      "Lying snow",
      "It piles up on the edges until you sweep it off with the mouse",
      is_on,
      Action::ToggleLyingSnow,
   )
}

/// Settings of the wallpaper that is on.
fn wallpaper(b: &Builder, backdrop: &BackdropConfig, theme_snows: bool) -> RawDiv {
   let mut body = b.v_stack(16.0);
   body = b.push_div(
      body,
      b.switch_row(
         "pc-th-backdrop",
         "Show the wallpaper",
         "Without it only the colors of the theme stay",
         backdrop.enabled,
         Action::ToggleBackdrop,
      ),
   );
   if !theme_snows {
      body = b.push_div(body, falling_snow(b, backdrop.snow));
   }
   let percent = |share: f32| (share * 100.0).round() as u16;
   let numbers = [
      Number {
         id:     "pc-wp-op",
         title:  "How much the window hides",
         unit:   "%",
         value:  percent(backdrop.surface_opacity),
         steps:  &[30, 45, 60, 70, 80, 90, 100],
         open:   (5, OpenSelect::WallpaperOpacity),
         select: Action::SelectWallpaperOpacity,
         set:    Action::SetWallpaperOpacity,
      },
      Number {
         id:     "pc-wp-dim",
         title:  "Shade on the picture",
         unit:   "%",
         value:  percent(backdrop.dim),
         steps:  &[0, 10, 20, 35, 50, 65, 80],
         open:   (4, OpenSelect::WallpaperDim),
         select: Action::SelectWallpaperDim,
         set:    Action::SetWallpaperDim,
      },
      Number {
         id:     "pc-wp-blur",
         title:  "Blur",
         unit:   "px",
         value:  backdrop.blur.round() as u16,
         steps:  &[0, 4, 8, 12, 18, 24],
         open:   (3, OpenSelect::WallpaperBlur),
         select: Action::SelectWallpaperBlur,
         set:    Action::SetWallpaperBlur,
      },
   ];
   let mut fields: Vec<RawDiv> = numbers.into_iter().map(|number| number.field(b)).collect();
   fields.push(fit(b, backdrop.fit));
   body = b.push_div(body, b.two_col_grid(fields, None));
   let mut buttons = b.h_row(10.0, false, true);
   for (id, label, action) in [
      (
         "pc-wp-choose",
         "Use another picture...",
         Action::ChooseWallpaperImage,
      ),
      (
         "pc-wp-dir",
         "Open Backgrounds Folder",
         Action::OpenBackgroundsDir,
      ),
   ] {
      buttons = b.push_button(
         buttons,
         b.button(id, label, BtnVariant::Secondary, BtnSize::Sm, action),
      );
   }
   body = b.push_div(body, buttons);
   b.page_section("Wallpaper", "", body)
}

struct Number {
   id:     &'static str,
   title:  &'static str,
   unit:   &'static str,
   value:  u16,
   steps:  &'static [u16],
   open:   (u8, OpenSelect),
   select: Action,
   set:    fn(u16) -> Action,
}

impl Number {
   fn field(self, b: &Builder) -> RawDiv {
      // A theme can have a value of its own that is no step.
      let mut steps = self.steps.to_vec();
      if let Err(at) = steps.binary_search(&self.value) {
         steps.insert(at, self.value);
      }
      let choices = steps.into_iter().map(|step| {
         let label = format!("{step}{}", self.unit);
         (step.to_string(), label, (self.set)(step))
      });
      let value = self.value.to_string();
      let select = b.select_of(self.id, self.title, self.open, &value, choices, self.select);
      b.field(self.title, select)
   }
}

fn fit(b: &Builder, fit: BackdropFit) -> RawDiv {
   let kinds = [
      (BackdropFit::Cover, "cover", "Fill the window"),
      (BackdropFit::Contain, "contain", "Show all of it"),
      (BackdropFit::Stretch, "stretch", "Stretch"),
   ];
   let value = kinds
      .iter()
      .find(|kind| kind.0 == fit)
      .map_or("cover", |kind| kind.1);
   let choices = kinds.iter().zip(0..).map(|(&(_, value, label), i)| {
      (
         value.to_owned(),
         label.to_owned(),
         Action::SetWallpaperFit(i),
      )
   });
   let title = "Size";
   let select = b.select_of(
      "pc-wp-fit",
      title,
      (6, OpenSelect::WallpaperFit),
      value,
      choices,
      Action::SelectWallpaperFit,
   );
   b.field(title, select)
}

/// For people who have theme files of their own.
fn files(b: &Builder) -> RawDiv {
   let icons = b.sym.icons.as_ref();
   let mut body = b.v_stack(12.0);
   let mut buttons = b.h_row(10.0, false, true);
   for (id, label, icon, action) in [
      (
         "pc-th-open",
         "Open Themes Folder",
         icons.map(|i| i.folder),
         Action::OpenThemesDir,
      ),
      (
         "pc-th-load",
         "Load missing Themes",
         icons.map(|i| i.retry),
         Action::ReloadAll,
      ),
      (
         "pc-th-qcss",
         "Edit QuickCSS",
         icons.map(|i| i.pencil_sparkle),
         Action::EditQuickCss,
      ),
   ] {
      buttons = b.push_button(
         buttons,
         b.button_with_icon(id, label, icon, BtnVariant::Secondary, BtnSize::Md, action),
      );
   }
   body = b.push_div(body, buttons);
   let mut more = b.h_row_auto(6.0, true);
   more = b.push_div(more, b.note("More themes are in the"));
   for (label, url, after) in [
      (
         "BetterDiscord list",
         "https://betterdiscord.app/themes",
         "and on",
      ),
      (
         "GitHub",
         "https://github.com/topics/betterdiscord-theme",
         "",
      ),
   ] {
      let link = b.style_div(
         b.text_line(label, 14.0, Some(500.0), b.pal.text_link),
         |s| {
            s.cursor(CURSOR_POINTER);
         },
      );
      more = b.push_div(
         more,
         b.on_mouse_down_action(link, Action::OpenExternalUrl(url)),
      );
      if !after.is_empty() {
         more = b.push_div(more, b.note(after));
      }
   }
   body = b.push_div(body, more);
   b.page_section(
      "Theme files",
      "Put a .theme.css file into the themes folder and it shows up under Yours.",
      body,
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   fn sample_entries(include_user_theme: bool) -> Vec<Entry> {
      let mut entries = vec![
         Entry {
            file:  "default".to_owned(),
            name:  "Default".to_owned(),
            group: Group::Wallpapers,
            kind:  Kind::Default,
         },
         Entry {
            file:  "new-year.theme.css".to_owned(),
            name:  "New Year".to_owned(),
            group: Group::Wallpapers,
            kind:  Kind::Theme,
         },
         Entry {
            file:  "midnight.theme.css".to_owned(),
            name:  "Midnight".to_owned(),
            group: Group::Colors,
            kind:  Kind::Theme,
         },
         Entry {
            file:  "sunset.png".to_owned(),
            name:  "Sunset".to_owned(),
            group: Group::Yours,
            kind:  Kind::Picture,
         },
      ];
      if include_user_theme {
         entries.push(Entry {
            file:  "custom.theme.css".to_owned(),
            name:  "Custom".to_owned(),
            group: Group::Yours,
            kind:  Kind::Theme,
         });
      }
      entries
   }

   #[test]
   fn gallery_plan_hides_wallpaper_sections_and_add_picture_when_unsupported() {
      let no_user = sample_entries(false);
      let plan = gallery_plan(&no_user, false, true);
      assert!(!plan.show_wallpaper);
      assert_eq!(plan.sections.len(), 1);
      assert_eq!(plan.sections[0].title, "Colors only");
      assert!(plan.sections[0].note.starts_with("Default "));
      assert!(!plan.sections[0].show_add_card);
      assert_eq!(plan.sections[0].entries.len(), 3);
      assert_eq!(plan.sections[0].entries[0].kind, Kind::Default);
      assert!(
         plan
            .sections
            .iter()
            .all(|s| !s.title.contains("wallpaper") && !s.note.contains("picture"))
      );

      // With a user `.theme.css`, Yours appears without picture copy or Add a
      // picture, and Kind::Picture is still excluded.
      let with_user = sample_entries(true);
      let plan_u = gallery_plan(&with_user, false, true);
      assert!(!plan_u.show_wallpaper);
      assert_eq!(plan_u.sections.len(), 2);
      assert_eq!(plan_u.sections[1].title, "Yours");
      assert_eq!(plan_u.sections[1].note, "");
      assert!(!plan_u.sections[1].show_add_card);
      assert_eq!(plan_u.sections[1].entries.len(), 1);
      assert_eq!(plan_u.sections[1].entries[0].file, "custom.theme.css");

      // When wallpapers ARE supported, all 3 sections, Add a picture, and
      // Wallpaper section work normally.
      let supported = gallery_plan(&with_user, true, true);
      assert!(supported.show_wallpaper);
      assert_eq!(supported.sections.len(), 3);
      assert_eq!(supported.sections[0].title, "With a wallpaper");
      assert_eq!(supported.sections[0].entries[0].kind, Kind::Default);
      assert!(supported.sections[2].show_add_card);
      assert!(!gallery_plan(&with_user, true, false).show_wallpaper);
   }

   /// The files that are marked as on.
   fn on<'a>(
      entries: &'a [Entry],
      theme: Option<&str>,
      wallpaper: Option<&BackdropConfig>,
   ) -> Vec<&'a str> {
      let cfg = PhencordConfig {
         active_theme: theme.map(str::to_owned),
         ..Default::default()
      };
      entries
         .iter()
         .filter(|entry| is_on(entry, &cfg, wallpaper))
         .map(|entry| entry.file.as_str())
         .collect()
   }

   #[test]
   fn a_click_does_what_the_kind_of_the_card_asks_for() {
      let clicks: Vec<Action> = sample_entries(false).iter().map(click_on).collect();
      assert_eq!(clicks, [
         Action::WearDefault,
         Action::WearTheme("new-year.theme.css".to_owned()),
         Action::WearTheme("midnight.theme.css".to_owned()),
         Action::WearPicture("sunset.png".to_owned()),
      ]);
   }

   #[test]
   fn default_is_on_only_without_a_theme_and_a_wallpaper() {
      let entries = sample_entries(true);
      let picture = |enabled| {
         BackdropConfig {
            enabled,
            image: Some("backgrounds/cat.png".to_owned()),
            ..Default::default()
         }
      };
      let (hangs, hidden) = (picture(true), picture(false));
      assert_eq!(on(&entries, None, None), ["default"]);
      assert_eq!(on(&entries, None, Some(&hidden)), ["default"]);
      // Discord's own colors on somebody's picture are not its own look.
      assert!(on(&entries, None, Some(&hangs)).is_empty());
      for wallpaper in [None, Some(&hangs), Some(&hidden)] {
         assert_eq!(on(&entries, Some("midnight.theme.css"), wallpaper), [
            "midnight.theme.css"
         ]);
      }
      // A picture is no theme yet, and the theme that was on is gone.
      assert!(on(&entries, Some("sunset.png"), None).is_empty());
      assert!(on(&entries, Some("gone.theme.css"), None).is_empty());
   }
}
