//! Cross-platform GUI installer for Phencord: a phoenix strung on a board with
//! one cord, and one main button for what is needed next.
#![forbid(unsafe_code)]
#![cfg_attr(
   all(target_os = "windows", not(debug_assertions)),
   windows_subsystem = "windows"
)]

mod actions;
mod calm;
mod holiday;
#[cfg(target_os = "macos")] mod menu;
mod model;
mod picture;
mod screens;
mod sheet;
#[cfg(test)] mod tests;
mod view;
mod window;
mod winter;
mod words;
mod work;

use anyhow::{
   Error,
   anyhow,
};
use futures::channel::mpsc::{
   UnboundedReceiver,
   unbounded,
};
use gpui::{
   App,
   AppContext,
   Bounds,
   Entity,
   Pixels,
   QuitMode,
   Size,
   TitlebarOptions,
   Window,
   WindowBounds,
   WindowOptions,
   px,
   size,
};
use window::Installer;
use work::{
   Command,
   News,
};

pub(crate) const TITLE: &str = "Phencord Installer";

/// The drawing has this size, a larger window makes it larger.
const WINDOW_SIZE: Size<Pixels> = size(px(860.0), px(620.0));
const MIN_WINDOW_SIZE: Size<Pixels> = size(px(700.0), px(505.0));
/// The highest one there is, and some air around the window.
const TITLE_BAR: Pixels = px(48.0);

/// The place of a new window in the free space of the screen. A notebook with
/// 1366x768 pixels at 125 percent has not enough height for the whole drawing.
fn opening_bounds(free: Bounds<Pixels>) -> Bounds<Pixels> {
   let height = (free.size.height - TITLE_BAR).max(px(1.0));
   let share = (free.size.width / WINDOW_SIZE.width)
      .min(height / WINDOW_SIZE.height)
      .min(1.0);
   let fitting = size(
      (WINDOW_SIZE.width * share)
         .round()
         .max(MIN_WINDOW_SIZE.width),
      (WINDOW_SIZE.height * share)
         .round()
         .max(MIN_WINDOW_SIZE.height),
   );
   let mut bounds = Bounds::centered_at(free.center(), fitting);
   // The title bar stays in sight on a screen that is too small.
   bounds.origin.x = bounds.origin.x.max(free.origin.x);
   bounds.origin.y = bounds.origin.y.max(free.origin.y + TITLE_BAR);
   bounds
}

/// Puts everything into the window. `run` does the commands, and `news` tells
/// how it goes.
fn fill(
   window: &mut Window,
   run: impl Fn(Command) + 'static,
   news: UnboundedReceiver<News>,
   cx: &mut App,
) -> Entity<Installer> {
   fill_with_festive(window, run, news, holiday::is_festive_today(), cx)
}

fn fill_with_festive(
   window: &mut Window,
   run: impl Fn(Command) + 'static,
   news: UnboundedReceiver<News>,
   is_festive: bool,
   cx: &mut App,
) -> Entity<Installer> {
   run(Command::Look(None));
   run(Command::CheckUpdate);
   let installer = cx.new(|cx| {
      Installer::listen(news, cx);
      Installer::with_festive(run, is_festive, window, cx)
   });
   let asked = installer.clone();
   window.on_window_should_close(cx, move |_, cx| {
      asked.update(cx, |installer, cx| installer.may_leave(cx))
   });
   installer
}

fn open(cx: &mut App) {
   // GPUI goes on without a desktop, with a window that nobody can see.
   if cx.compositor_name() == "headless" {
      give_up(&anyhow!("this session has no desktop"));
   }
   cx.set_reduce_motion(calm::is_wanted());
   cx.set_quit_mode(QuitMode::LastWindowClosed);
   let free = cx.primary_display().map(|display| display.visible_bounds());
   let options = WindowOptions {
      window_bounds: free.map(|free| WindowBounds::Windowed(opening_bounds(free))),
      window_min_size: Some(MIN_WINDOW_SIZE),
      titlebar: Some(TitlebarOptions {
         title: Some(TITLE.into()),
         ..TitlebarOptions::default()
      }),
      app_id: Some("dev.phencord.installer".to_owned()),
      ..WindowOptions::default()
   };
   let window = cx.open_window(options, |window, cx| {
      let (sender, news) = unbounded();
      let run = move |command| work::start(command, sender.clone());
      let installer = fill(window, run, news, cx);
      #[cfg(target_os = "macos")]
      menu::install(
         {
            let installer = installer.downgrade();
            move |cx| {
               let _ = installer.update(cx, |installer, cx| {
                  if installer.may_leave(cx) {
                     cx.quit();
                  }
               });
            }
         },
         cx,
      );
      installer
   });
   cx.spawn(async move |_| {
      if let Err(error) = window.await {
         give_up(&error);
      }
   })
   .detach();
   cx.activate(true);
}

/// Says what to do on a computer that cannot show the window, and ends.
fn give_up(error: &Error) -> ! {
   let advice = if cfg!(target_os = "linux") {
      "It needs a desktop and a graphics driver with Vulkan, for example the package \
       mesa-vulkan-drivers.\nWithout a window the command `phencord` from the .tar.gz does the \
       same: `phencord download-phoenix`, then `phencord install`."
   } else {
      "The command `phencord` from the archive of the release does the same."
   };
   eprintln!("The window of the installer cannot be opened: {error:#}\n{advice}");
   std::process::exit(1);
}

fn main() {
   actions::cleanup_old_installer_backup();
   gpui_platform::application().run(open);
}
