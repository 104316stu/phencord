//! Windows toast unit tests covering active update-prompt protection without
//! spawning a window.

use std::{
   sync::{
      Arc,
      Mutex,
   },
   time::Instant,
};

use super::{
   super::{
      PromptHeaderMeta,
      PromptTone,
      anim::ToastAnimState,
      layout::{
         PROMPT_HEIGHT,
         PROMPT_WIDTH,
         PromptHit,
         PromptStateMachine,
      },
   },
   WinContent,
   WinSession,
   session_lock,
   show_update_toast,
   try_replace_with_plain_toast,
};

static WIN_TOAST_TEST_LOCK: Mutex<()> = Mutex::new(());

fn sample_prompt_session() -> WinSession {
   WinSession {
      content:        WinContent::Prompt {
         tone:              PromptTone::Update,
         header_meta:       PromptHeaderMeta::VersionTransition {
            current: "v1.0.1".to_owned(),
            target:  "v0.1.0 · Beta".to_owned(),
         },
         secondary_label:   Some("Later".to_owned()),
         primary_dismisses: false,
         sm:                Box::new(PromptStateMachine::new(
            "Phencord Update Available".to_owned(),
            Some("Updating Phencord".to_owned()),
            Some("Update Ready".to_owned()),
            "Ready".to_owned(),
            "Update & Restart".to_owned(),
            Some("Updating...".to_owned()),
         )),
         on_update:         Arc::new(|| {}),
         on_dismiss:        Arc::new(|_| {}),
      },
      anim:           ToastAnimState::new_entering(Instant::now()),
      hover:          PromptHit::None,
      pressed:        PromptHit::None,
      tracking_mouse: false,
      resting_x:      0,
      resting_y:      0,
      width_px:       PROMPT_WIDTH as i32,
      height_px:      PROMPT_HEIGHT as i32,
      dpi:            96,
   }
}

#[test]
fn windows_show_update_toast_does_not_clobber_active_prompt_and_resumes_after_exit() {
   let _serial = WIN_TOAST_TEST_LOCK.lock().unwrap();

   // 1. Direct `show_update_toast` must return early without overwriting an
   //    active prompt (and without spawning the Win32 worker thread).
   *session_lock().lock().unwrap() = Some(sample_prompt_session());
   show_update_toast("Friend online", "Someone joined");
   {
      let guard = session_lock().lock().unwrap();
      let sess = guard.as_ref().expect("active prompt must remain installed");
      assert!(
         sess.is_interactive(),
         "transient show_update_toast must not clobber an active UpdatePrompt"
      );
   }

   // 2. Helper rejects plain toast while prompt is active, then accepts once
   //    prompt is exiting.
   let mut slot = Some(sample_prompt_session());
   assert!(
      !try_replace_with_plain_toast(&mut slot, "Alert", "Body"),
      "non-exiting prompt must block transient plain toast"
   );
   assert!(slot.as_ref().unwrap().is_interactive());

   assert!(slot.as_mut().unwrap().anim.start_exit(Instant::now()));
   assert!(
      try_replace_with_plain_toast(&mut slot, "Alert", "Body"),
      "exiting prompt must allow subsequent plain toast"
   );
   assert!(!slot.as_ref().unwrap().is_interactive());

   *session_lock().lock().unwrap() = None;
}

#[test]
fn windows_primary_dismisses_runs_primary_callback_and_exits_without_busy() {
   use std::sync::atomic::{
      AtomicUsize,
      Ordering,
   };

   use super::super::{
      DismissKind,
      layout::PromptLayout,
      windows_proc::handle_click_release,
   };

   let layout = PromptLayout::STANDARD;
   let primary_hits = Arc::new(AtomicUsize::new(0));
   let dismiss_hits = Arc::new(AtomicUsize::new(0));
   let make_session = |primary_dismisses: bool| {
      let ph = Arc::clone(&primary_hits);
      let dh = Arc::clone(&dismiss_hits);
      WinSession {
         content:        WinContent::Prompt {
            tone: PromptTone::Holiday,
            header_meta: PromptHeaderMeta::StatusBadges {
               subject: "New Year theme".to_owned(),
               status:  "Put on for you".to_owned(),
            },
            secondary_label: Some("Take It Off".to_owned()),
            primary_dismisses,
            sm: Box::new(PromptStateMachine::new(
               "Happy New Year!".to_owned(),
               None,
               None,
               "Keep it on?".to_owned(),
               "Keep It On".to_owned(),
               None,
            )),
            on_update: Arc::new(move || {
               ph.fetch_add(1, Ordering::SeqCst);
            }),
            on_dismiss: Arc::new(move |_| {
               dh.fetch_add(1, Ordering::SeqCst);
            }),
         },
         anim:           ToastAnimState::new_entering(Instant::now()),
         hover:          PromptHit::None,
         pressed:        PromptHit::None,
         tracking_mouse: false,
         resting_x:      0,
         resting_y:      0,
         width_px:       PROMPT_WIDTH as i32,
         height_px:      PROMPT_HEIGHT as i32,
         dpi:            96,
      }
   };

   // Clicking "Keep It On" (`primary_dismisses: true`) fires `on_update`, not
   // `on_dismiss`, starts exit fade, and does not enter busy state.
   let mut sess = make_session(true);
   sess.pressed = PromptHit::PrimaryButton;
   let rel = handle_click_release(
      &mut sess,
      layout.primary_btn.x + 10.0,
      layout.primary_btn.y + 10.0,
   );
   assert!(rel.start_exit);
   assert!(!rel.redraw_anim);
   assert!(rel.fire_dismiss.is_none());
   rel.fire_update.expect("primary callback must fire")();
   assert_eq!(primary_hits.load(Ordering::SeqCst), 1);
   assert_eq!(dismiss_hits.load(Ordering::SeqCst), 0);
   assert!(sess.anim.is_exiting());
   if let WinContent::Prompt { sm, .. } = &sess.content {
      assert!(!sm.is_busy());
   }

   // Clicking "Take It Off" fires `on_dismiss(Later)`.
   let mut sess = make_session(true);
   sess.pressed = PromptHit::SecondaryButton;
   let rel = handle_click_release(
      &mut sess,
      layout.secondary_btn.x + 10.0,
      layout.secondary_btn.y + 10.0,
   );
   assert!(rel.start_exit);
   assert!(rel.fire_update.is_none());
   let (cb, kind) = rel.fire_dismiss.expect("secondary callback must fire");
   assert_eq!(kind, DismissKind::Later);
   cb(kind);
   assert_eq!(dismiss_hits.load(Ordering::SeqCst), 1);

   // Clicking `×` fires `on_dismiss(Close)`.
   let mut sess = make_session(true);
   sess.pressed = PromptHit::CloseButton;
   let rel = handle_click_release(
      &mut sess,
      layout.close_btn.x + 10.0,
      layout.close_btn.y + 10.0,
   );
   assert!(rel.start_exit);
   assert!(rel.fire_update.is_none());
   let (cb, kind) = rel.fire_dismiss.expect("close callback must fire");
   assert_eq!(kind, DismissKind::Close);
   cb(kind);
   assert_eq!(dismiss_hits.load(Ordering::SeqCst), 2);
}
