//! Writes what is kept into the folder of Discord's clips.

use std::{
   fs,
   io::{
      self,
      BufWriter,
      Write as _,
   },
   path::{
      Path,
      PathBuf,
   },
   sync::{
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use windows::Win32::{
   System::{
      Com::CoTaskMemFree,
      SystemInformation::GetLocalTime,
   },
   UI::Shell::{
      FOLDERID_Videos,
      KF_FLAG_DEFAULT,
      SHGetKnownFolderPath,
   },
};

use super::{
   details,
   encoder::SIZE,
   mp4::{
      self,
      Picture,
   },
   preview,
   streams,
};
use crate::plugins::api::actions::ToastKind;

/// Where Discord keeps clips unless told otherwise.
const FOLDER: &str = "Discord Clips";
/// Another place for clips, for tests.
const FOLDER_VARIABLE: &str = "PHENCORD_CLIPS_DIR";

static SAVES: AtomicBool = AtomicBool::new(false);

struct Clip {
   who:      Option<String>,
   user:     u64,
   pictures: Vec<Picture>,
   last:     Option<Vec<u8>>,
}

/// Saves every stream that is recorded, on a thread of its own.
pub(super) fn save_all() {
   if SAVES.swap(true, Ordering::AcqRel) {
      return;
   }
   let made = std::thread::Builder::new()
      .name("phencord-stream-clips-save".to_owned())
      .spawn(|| {
         let clips = streams::each(|who, user, recorder| {
            Clip {
               who: who.map(str::to_owned),
               user,
               pictures: recorder
                  .kept()
                  .lock()
                  .unwrap_or_else(PoisonError::into_inner)
                  .all(),
               last: recorder.last_picture().ok(),
            }
         });
         for clip in clips {
            tell(save(&clip));
         }
         SAVES.store(false, Ordering::Release);
      });
   if made.is_err() {
      SAVES.store(false, Ordering::Release);
   }
}

fn tell(saved: io::Result<(PathBuf, String)>) {
   match saved {
      Ok((_, what)) => {
         log::info!("streamClips: saved a clip");
         crate::actions::toast(&what, ToastKind::Success);
      },
      Err(error) => {
         log::warn!("streamClips: the clip was not saved: {error}");
         crate::actions::toast(
            &format!("The clip couldn't be saved: {error}"),
            ToastKind::Error,
         );
      },
   }
}

fn folder() -> io::Result<PathBuf> {
   if let Some(folder) = std::env::var_os(FOLDER_VARIABLE).filter(|folder| !folder.is_empty()) {
      return Ok(folder.into());
   }
   // SAFETY: The path is ours until it is given back.
   let videos = unsafe {
      let path =
         SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None).map_err(io::Error::from)?;
      let text = path.to_string();
      CoTaskMemFree(Some(path.0.cast_const().cast()));
      text.map_err(io::Error::other)?
   };
   Ok(Path::new(&videos).join(FOLDER))
}

/// The local time as a file name can have it.
fn now() -> String {
   // SAFETY: A plain call.
   let time = unsafe { GetLocalTime() };
   format!(
      "{:04}-{:02}-{:02} {:02}-{:02}-{:02}",
      time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute, time.wSecond
   )
}

/// `1:05`
fn spoken(milliseconds: u64) -> String {
   let seconds = milliseconds.div_ceil(1000);
   format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Returns the file and what to tell the user.
fn save(clip: &Clip) -> io::Result<(PathBuf, String)> {
   let (Some(first), Some(last)) = (clip.pictures.first(), clip.pictures.last()) else {
      return Err(io::Error::other("nothing is recorded yet"));
   };
   let length = (last.time - first.time).max(0) as u64 / 10_000;
   let name = clip.who.as_ref().map_or_else(
      || "Screen share".to_owned(),
      |who| format!("{who}'s screen share"),
   );
   let preview = clip
      .last
      .as_ref()
      .and_then(|picture| preview::jpeg(picture, SIZE))
      .unwrap_or_default();
   let details = details::clip_box(&name, Some(clip.user), length, &preview);

   let folder = folder()?;
   fs::create_dir_all(&folder)?;
   let file = format!("{} {}", details::file_name(&name), now());
   let (path, part) = (
      folder.join(format!("{file}.mp4")),
      folder.join(format!("{file}.part")),
   );
   let written = fs::File::create(&part).and_then(|part| {
      let mut out = BufWriter::with_capacity(1 << 20, part);
      mp4::write(&mut out, &clip.pictures, SIZE, &details)?;
      out.flush()
   });
   // Discord must not find a file that is still being written.
   if let Err(error) = written.and_then(|()| fs::rename(&part, &path)) {
      let _ = fs::remove_file(&part);
      return Err(error);
   }
   Ok((
      path,
      format!("Clip saved: the last {} of {name}", spoken(length)),
   ))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn lengths_read_like_a_clock() {
      assert_eq!(spoken(0), "0:00");
      assert_eq!(spoken(64_100), "1:05");
      assert_eq!(spoken(300_000), "5:00");
   }

   #[test]
   fn nothing_recorded_is_not_a_file() {
      let clip = Clip {
         who:      None,
         user:     1,
         pictures: Vec::new(),
         last:     None,
      };
      assert!(save(&clip).is_err());
   }
}
