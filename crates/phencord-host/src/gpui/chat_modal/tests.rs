use super::*;

const CLOCK: Clock = Clock {
   now:    1_777_629_727, // 2026-05-01 10:02:07 UTC
   offset: |_| 3 * 3600,
};

fn press(open: &mut Option<Window>, pressed: Control) -> Effect {
   control(open, pressed, CLOCK)
}

fn picker(open: &Option<Window>) -> Picker {
   match open {
      Some(Window::Timestamps(picker)) => *picker,
      other => panic!("no timestamp picker: {other:?}"),
   }
}

#[test]
fn clicks_do_what_vencord_does() {
   let translate = |shift| Click::of("translate", "translate.chatbar", shift);
   assert_eq!(translate(false), Some(Click::OpenTranslate));
   assert_eq!(translate(true), Some(Click::ToggleAutoTranslate));
   for shift in [false, true] {
      assert_eq!(
         Click::of("sendTimestamps", "sendTimestamps.open", shift),
         Some(Click::OpenTimestamps)
      );
      assert_eq!(
         Click::of("silentTyping", "silentTyping.toggle", shift),
         Some(Click::ToggleSilentTyping)
      );
   }
   // Another plugin cannot use them, and other buttons stay with the plugin.
   assert_eq!(Click::of("other", "translate.chatbar", false), None);
   assert_eq!(Click::of("translate", "translate.dismiss", false), None);
}

#[test]
fn turning_auto_translate_on_tells_until_dismissed() {
   assert_eq!(after_toggle(true, false), Some(Window::AutoTranslateOn));
   assert_eq!(after_toggle(true, true), None);
   assert_eq!(after_toggle(false, false), None);

   let mut open = Some(Window::AutoTranslateOn);
   assert_eq!(
      press(&mut open, Control::DisableAutoTranslate),
      Effect::Set("translate", "autoTranslate", false)
   );
   assert_eq!(open, None);
}

#[test]
fn inserting_closes_and_copying_does_not() {
   let mut open = Some(Window::Timestamps(Picker::default()));
   let text = "<t:1777629727:f>";
   assert_eq!(
      press(&mut open, Control::Copy),
      Effect::Copy(text.to_owned())
   );
   assert!(open.is_some());
   assert_eq!(
      press(&mut open, Control::Insert),
      Effect::Insert(format!("{text} "))
   );
   assert_eq!(open, None);
   assert_eq!(press(&mut open, Control::Insert), Effect::None);
}

#[test]
fn a_chosen_time_is_in_the_local_zone() {
   let mut open = Some(Window::Timestamps(Picker::default()));
   assert_eq!(picker(&open).label('t', CLOCK), "1:02 PM");
   assert_eq!(picker(&open).label('R', CLOCK), "now");

   press(&mut open, Control::Calendar);
   press(&mut open, Control::CalendarDay(2));
   assert_eq!(picker(&open).label('f', CLOCK), "May 2, 2026 at 1:02 PM");
   assert_eq!(picker(&open).label('R', CLOCK), "in 23 hours");
   press(&mut open, Control::Style(0));
   // To the minute, as the input has no seconds.
   let unix = CLOCK.now - 7 + 86_400;
   assert_eq!(
      press(&mut open, Control::Copy),
      Effect::Copy(format!("<t:{unix}:R>"))
   );

   press(&mut open, Control::CalendarMonth(true));
   press(&mut open, Control::CalendarDay(31));
   assert_eq!(picker(&open).label('d', CLOCK), "5/2/2026", "no June 31");
   press(&mut open, Control::Calendar);
   assert_eq!(picker(&open).calendar, None);
}

#[test]
fn every_window_closes() {
   for window in [
      Window::Translate,
      Window::AutoTranslateOn,
      Window::Timestamps(Picker::default()),
   ] {
      let mut open = Some(window);
      assert_eq!(press(&mut open, Control::Close), Effect::None);
      assert_eq!(open, None);
   }
}
