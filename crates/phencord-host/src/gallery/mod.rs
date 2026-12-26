//! What hangs on the Themes page: Phencord's own themes, the user's theme files
//! and the pictures in the backgrounds folder that are no theme yet. A picture
//! becomes one as soon as somebody picks it.
//!
//! The cards are drawn once in the background and kept in `cache/theme-cards`.

pub(crate) mod board;
mod from_picture;
mod look;
#[cfg(test)] mod tests;

use std::{
   collections::{
      HashMap,
      HashSet,
   },
   fs,
   hash::{
      DefaultHasher,
      Hash,
      Hasher,
   },
   path::{
      Path,
      PathBuf,
   },
   sync::{
      Arc,
      LazyLock,
      Mutex,
      PoisonError,
      RwLock,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
};

use anyhow::{
   Context,
   Result,
   bail,
};
use phencord_backdrop::picture;
use phencord_common::{
   PhencordPaths,
   private_file::{
      is_symlink,
      read_private,
      write_private_atomic,
   },
};
use phencord_themes::{
   built_in::{
      BUILT_IN,
      BuiltInTheme,
      NEW_YEAR,
      built_in,
   },
   css::{
      ThemeMeta,
      ThemeMode,
      parse_theme_header,
      parse_theme_sheet,
   },
   shipped::{
      SHIPPED,
      Versions,
      is_older_version,
   },
};

/// Goes up when the cards are drawn in another way.
const CARD_VERSION: u32 = 1;
const CARDS_FOLDER: &str = "theme-cards";
/// The place for a picture that is still to come, among the [`card`]s.
pub(crate) const FREE_NAIL: &str = "+";
const THEME_ENDING: &str = ".theme.css";
const MAX_THEME_BYTES: u64 = 2 * 1024 * 1024;
/// No file of a built-in theme is longer.
const MAX_BUILT_IN_BYTES: u64 = 16 * 1024 * 1024;
/// More than anybody looks through, a folder with a whole photo library in it
/// must not keep a processor busy.
const MAX_FILES: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
   /// Phencord's themes with a wallpaper.
   Wallpapers,
   /// Phencord's themes that change colors only.
   Colors,
   Yours,
}

/// One card on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
   /// File name in the folder of its kind.
   pub(crate) file:  String,
   pub(crate) name:  String,
   pub(crate) group: Group,
   pub(crate) kind:  Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
   Theme,
   /// A picture in the backgrounds folder that no theme uses.
   Picture,
}

/// What was in the folders the last time somebody looked.
static LIST: RwLock<Option<Arc<Vec<Entry>>>> = RwLock::new(None);
/// The mode the list was made for, and whether something changed since.
static LISTED_FOR: Mutex<Option<ThemeMode>> = Mutex::new(None);
/// Drawn cards by [`Entry::file`].
static CARDS: LazyLock<RwLock<HashMap<String, PathBuf>>> = LazyLock::new(RwLock::default);
/// The newest drawing, an older one stops.
static DRAWING: AtomicU64 = AtomicU64::new(0);
/// One drawing at a time.
static AT_WORK: Mutex<()> = Mutex::new(());

pub(crate) fn card(file: &str) -> Option<PathBuf> {
   CARDS
      .read()
      .unwrap_or_else(PoisonError::into_inner)
      .get(file)
      .cloned()
}

/// Themes or settings changed, the next [`entries`] looks at the folders again.
pub(crate) fn forget() {
   *LISTED_FOR.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Everything on the page. Never waits for the disk: a thread looks at the
/// folders and calls `refresh` when there is something new.
pub(crate) fn entries(paths: &PhencordPaths, mode: ThemeMode, refresh: fn()) -> Arc<Vec<Entry>> {
   let supports_wallpaper = phencord_backdrop::supports_wallpaper();
   let listed = LISTED_FOR
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .replace(mode);
   if listed != Some(mode) {
      look_again(paths, mode, supports_wallpaper, refresh);
   }
   LIST
      .read()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()
      .unwrap_or_else(|| Arc::new(own_themes(supports_wallpaper, crate::holiday::is_now())))
}

fn own_themes(supports_wallpaper: bool, holidays: bool) -> Vec<Entry> {
   let mut themes: Vec<Entry> = BUILT_IN
      .iter()
      .map(|theme| {
         Entry {
            file:  theme.file.to_owned(),
            name:  title(theme.file, &parse_theme_header(theme.css).0),
            group: if supports_wallpaper && theme.wallpaper.is_some() {
               Group::Wallpapers
            } else {
               Group::Colors
            },
            kind:  Kind::Theme,
         }
      })
      .collect();
   // Around New Year everybody looks for this one.
   if holidays {
      themes.sort_by_key(|theme| theme.file != NEW_YEAR);
   }
   themes
}

pub(crate) fn list_for(paths: &PhencordPaths, supports_wallpaper: bool) -> Vec<Entry> {
   let mut list = own_themes(supports_wallpaper, crate::holiday::is_now());
   let mut used: HashSet<String> = BUILT_IN
      .iter()
      .flat_map(|theme| {
         theme
            .wallpaper
            .into_iter()
            .chain(theme.decorations.iter().copied())
      })
      .map(|asset| asset.path.to_owned())
      .collect();
   for file in files_in(&paths.themes_dir, |name| name.ends_with(THEME_ENDING)) {
      let Some(css) = read_theme(paths, &file) else {
         continue;
      };
      let sheet = parse_theme_sheet(&css, &file, None, &Default::default());
      for mode in [ThemeMode::Dark, ThemeMode::Light] {
         used.extend(sheet.backdrop_for(mode).image.clone());
         let rules = &sheet.for_mode(mode).elements.rules;
         used.extend(rules.iter().flat_map(|r| {
            let picks = r.style.content_picks.iter();
            r.style.content_image.iter().chain(picks).cloned()
         }));
      }
      if built_in(&file).is_none() {
         list.push(Entry {
            name: title(&file, &sheet.meta),
            file,
            group: Group::Yours,
            kind: Kind::Theme,
         });
      }
   }
   if supports_wallpaper {
      list.extend(
         files_in(&paths.backgrounds_dir, from_picture::is_picture)
            .into_iter()
            .filter(|file| {
               !used.contains(&format!("backgrounds/{file}"))
                  && !has_copy(&paths.backgrounds_dir, &used, file)
            })
            .map(|file| {
               Entry {
                  name: from_picture::name_of(&file),
                  file,
                  group: Group::Yours,
                  kind: Kind::Picture,
               }
            }),
      );
   }
   list
}

/// Whether a picture lies there a second time under the name that
/// [`add_picture`] gave its copy. The user's own file stays as it is, but one
/// card for both is enough.
fn has_copy(folder: &Path, used: &HashSet<String>, file: &str) -> bool {
   let clean = from_picture::clean_file_name(file);
   if clean == file {
      return false;
   }
   let own = folder.join(file);
   let real = fs::canonicalize(&own).ok();
   (1..)
      .map(|n| numbered(&clean, n))
      .map(|name| (folder.join(&name), name))
      .take_while(|(copy, _)| copy.exists())
      .any(|(copy, name)| {
         // `a.JPG` and `a.jpg` are one file on most systems.
         let is_other_file = fs::canonicalize(&copy).ok() != real;
         (is_other_file || used.contains(&format!("backgrounds/{name}"))) && same_bytes(&own, &copy)
      })
}

fn title(file: &str, meta: &ThemeMeta) -> String {
   if meta.name.is_empty() {
      file.trim_end_matches(THEME_ENDING).to_owned()
   } else {
      meta.name.clone()
   }
}

/// What the Themes page calls the theme in `file`. Does not look at the disk.
pub(crate) fn name_of_theme(file: &str) -> String {
   let list = LIST.read().unwrap_or_else(PoisonError::into_inner);
   let listed = list
      .iter()
      .flat_map(|list| list.iter())
      .find(|entry| entry.kind == Kind::Theme && entry.file == file);
   if let Some(entry) = listed {
      return entry.name.clone();
   }
   let meta = built_in(file).map(|theme| parse_theme_header(theme.css).0);
   title(file, &meta.unwrap_or_default())
}

fn files_in(folder: &Path, wanted: impl Fn(&str) -> bool) -> Vec<String> {
   let Ok(folder) = fs::read_dir(folder) else {
      return Vec::new();
   };
   let mut files: Vec<String> = folder
      .flatten()
      .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
      .filter_map(|entry| entry.file_name().into_string().ok())
      .filter(|name| wanted(name))
      .collect();
   files.sort();
   files.truncate(MAX_FILES);
   files
}

/// Text of a theme, from the user's folder or from the library.
fn read_theme(paths: &PhencordPaths, file: &str) -> Option<String> {
   let path = paths.resolve_contained(&format!("themes/{file}"))?;
   match fs::metadata(&path) {
      Ok(meta) if meta.is_file() && meta.len() <= MAX_THEME_BYTES => fs::read_to_string(path).ok(),
      Ok(_) => None,
      Err(_) => built_in(file).map(|theme| theme.css.to_owned()),
   }
}

/// Lists the folders and draws the cards that are missing, on a thread of its
/// own.
fn look_again(paths: &PhencordPaths, mode: ThemeMode, supports_wallpaper: bool, refresh: fn()) {
   let turn = DRAWING.fetch_add(1, Ordering::AcqRel) + 1;
   let paths = paths.clone();
   let work = move || {
      let _one = AT_WORK.lock().unwrap_or_else(PoisonError::into_inner);
      let is_current = || DRAWING.load(Ordering::Acquire) == turn;
      if !is_current() {
         return;
      }
      let new = Arc::new(list_for(&paths, supports_wallpaper));
      if !is_current() {
         return;
      }
      let old = LIST
         .write()
         .unwrap_or_else(PoisonError::into_inner)
         .replace(Arc::clone(&new));
      if old.is_none_or(|old| old != new) {
         refresh();
      }
      if let Err(e) = draw_all_for(&paths, &new, mode, supports_wallpaper, &is_current, refresh) {
         log::warn!("theme cards: {e:#}");
      }
   };
   if let Err(e) = std::thread::Builder::new()
      .name("phencord-theme-cards".to_owned())
      .spawn(work)
   {
      log::warn!("theme cards: {e}");
   }
}

fn draw_all_for(
   paths: &PhencordPaths,
   entries: &[Entry],
   mode: ThemeMode,
   supports_wallpaper: bool,
   is_current: &dyn Fn() -> bool,
   refresh: fn(),
) -> Result<()> {
   if !is_current() {
      return Ok(());
   }
   let folder = paths
      .contained_cache_path(CARDS_FOLDER)
      .context("the cache folder is somewhere else")?;
   fs::create_dir_all(&folder)?;
   let free_nail =
      supports_wallpaper.then(|| folder.join(format!("free-nail-{CARD_VERSION}-{mode:?}.png")));
   if let Some(ref nail_path) = free_nail {
      if fs::metadata(nail_path).is_err() {
         let png = phencord_backdrop::card::draw_free_nail(look::of_picture(mode).muted)?;
         write_private_atomic(nail_path, &png)?;
      }
   }
   let planned: Vec<_> = entries
      .iter()
      .filter_map(|entry| Some((entry, plan_for(paths, entry, mode, supports_wallpaper)?)))
      .map(|(entry, plan)| (entry, folder.join(format!("{:016x}.png", plan.key)), plan))
      .collect();
   let ready = |path: &Path| fs::metadata(path).is_ok_and(|meta| meta.len() > 0);
   let drawn: HashMap<String, PathBuf> = planned
      .iter()
      .filter(|(_, path, _)| ready(path))
      .map(|(entry, path, _)| (entry.file.clone(), path.clone()))
      .chain(
         free_nail
            .as_ref()
            .map(|path| (FREE_NAIL.to_owned(), path.clone())),
      )
      .collect();
   {
      if !is_current() {
         return Ok(());
      }
      let mut cards = CARDS.write().unwrap_or_else(PoisonError::into_inner);
      if *cards != drawn {
         *cards = drawn;
         drop(cards);
         refresh();
      }
   }
   for (entry, path, plan) in &planned {
      if !is_current() {
         return Ok(());
      }
      if ready(path) {
         continue;
      }
      match plan.draw().and_then(|png| write_private_atomic(path, &png)) {
         Ok(()) => {
            if !is_current() {
               return Ok(());
            }
            CARDS
               .write()
               .unwrap_or_else(PoisonError::into_inner)
               .insert(entry.file.clone(), path.clone());
            refresh();
         },
         Err(e) => log::warn!("theme cards: {} has no card: {e:#}", entry.file),
      }
   }
   // Cards of changed themes and of the other mode.
   let keep: HashSet<_> = planned
      .iter()
      .map(|(_, path, _)| path.as_path())
      .chain(free_nail.as_deref())
      .collect();
   for old in fs::read_dir(&folder)?.flatten().map(|entry| entry.path()) {
      if is_current() && !keep.contains(old.as_path()) {
         let _ = fs::remove_file(old);
      }
   }
   Ok(())
}

/// All that a card shows.
struct Plan {
   /// Changes with everything that changes the card.
   key:       u64,
   look:      phencord_backdrop::card::CardLook,
   wallpaper: Option<Wallpaper>,
}

enum Wallpaper {
   File(PathBuf),
   BuiltIn(&'static [u8]),
}

impl Plan {
   fn draw(&self) -> Result<Vec<u8>> {
      let picture = match &self.wallpaper {
         Some(Wallpaper::File(path)) => Some(picture::load_picture(path)?),
         Some(Wallpaper::BuiltIn(bytes)) => Some(picture::decode_picture_bytes(bytes)?),
         None => None,
      };
      phencord_backdrop::card::draw_card(&self.look, picture.as_ref())
   }
}

fn plan_for(
   paths: &PhencordPaths,
   entry: &Entry,
   mode: ThemeMode,
   supports_wallpaper: bool,
) -> Option<Plan> {
   let mut key = DefaultHasher::new();
   (CARD_VERSION, mode == ThemeMode::Light, supports_wallpaper).hash(&mut key);
   let (look, wallpaper) = match entry.kind {
      Kind::Theme => {
         let css = read_theme(paths, &entry.file)?;
         css.hash(&mut key);
         let sheet = parse_theme_sheet(&css, &entry.file, None, &Default::default());
         let sheet = sheet.for_mode(mode);
         let image = sheet.backdrop.image.as_deref().map(str::trim);
         let wallpaper = if supports_wallpaper {
            image
               .filter(|image| !image.is_empty())
               .and_then(|image| wallpaper(paths, built_in(&entry.file), image))
         } else {
            None
         };
         (look::of_sheet(sheet, mode), wallpaper)
      },
      Kind::Picture => {
         if !supports_wallpaper {
            return None;
         }
         let path = paths.resolve_contained(&format!("backgrounds/{}", entry.file))?;
         (look::of_picture(mode), Some(Wallpaper::File(path)))
      },
   };
   match &wallpaper {
      Some(Wallpaper::File(path)) => {
         let meta = fs::metadata(path).ok()?;
         (path, meta.len(), meta.modified().ok()).hash(&mut key);
      },
      Some(Wallpaper::BuiltIn(bytes)) => bytes.len().hash(&mut key),
      None => {},
   }
   Some(Plan {
      key: key.finish(),
      look,
      wallpaper,
   })
}

fn wallpaper(
   paths: &PhencordPaths,
   theme: Option<&BuiltInTheme>,
   image: &str,
) -> Option<Wallpaper> {
   let path = paths.resolve_contained(image)?;
   if path.is_file() {
      return Some(Wallpaper::File(path));
   }
   // The one for the light mode lies among the decorations.
   let theme = theme?;
   let own = theme
      .wallpaper
      .iter()
      .chain(theme.decorations)
      .find(|own| own.path == image)?;
   Some(Wallpaper::BuiltIn(own.bytes))
}

/// Whether the theme brings a wallpaper along, in one of the modes at least.
pub(crate) fn has_wallpaper(paths: &PhencordPaths, file: &str) -> bool {
   read_theme(paths, file).is_some_and(|css| {
      let sheet = parse_theme_sheet(&css, file, None, &Default::default());
      [ThemeMode::Dark, ThemeMode::Light].into_iter().any(|mode| {
         sheet
            .backdrop_for(mode)
            .image
            .as_deref()
            .is_some_and(|image| !image.trim().is_empty())
      })
   })
}

/// Writes the files of a built-in theme that are not in the user's folders yet,
/// and replaces those from an older Phencord that nobody has edited. Other
/// themes are there already.
pub(crate) fn unpack(paths: &PhencordPaths, file: &str) -> Result<()> {
   let Some(theme) = built_in(file) else {
      return Ok(());
   };
   unpack_theme(paths, theme, SHIPPED)
}

fn unpack_theme(paths: &PhencordPaths, theme: &BuiltInTheme, shipped: Versions<'_>) -> Result<()> {
   for (path, bytes) in theme.files() {
      let full = paths
         .resolve_contained(&path)
         .with_context(|| format!("{path} leads out of Phencord's folder"))?;
      if full.exists() {
         // What lies behind a link of the user's is not Phencord's.
         let replace = !is_behind_link(&paths.root, &path)
            && read_private(&full, MAX_BUILT_IN_BYTES)
               .is_some_and(|old| is_older_version(shipped, &path, &old, bytes));
         if !replace {
            continue;
         }
         log::info!("themes: {path} gets its new version");
      } else if let Some(folder) = full.parent() {
         fs::create_dir_all(folder)?;
      }
      write_private_atomic(&full, bytes)?;
   }
   Ok(())
}

/// Whether the file at `path` or one of its folders inside of `root` is a link.
fn is_behind_link(root: &Path, path: &str) -> bool {
   let mut place = root.to_path_buf();
   Path::new(path).iter().any(|part| {
      place.push(part);
      is_symlink(&place)
   })
}

/// Copies a picture from anywhere into the backgrounds folder and makes a theme
/// of it. Returns the theme's file.
pub(crate) fn add_picture(paths: &PhencordPaths, from: &Path) -> Result<String> {
   let picture = picture::load_picture(from)?;
   let name = from
      .file_name()
      .map(|name| name.to_string_lossy().into_owned())
      .unwrap_or_default();
   let name = from_picture::clean_file_name(&name);
   fs::create_dir_all(&paths.backgrounds_dir)?;
   let to = paths.backgrounds_dir.join(&name);
   let is_same = fs::canonicalize(from).ok().zip(fs::canonicalize(&to).ok());
   let (name, to) = if is_same.is_some_and(|(from, to)| from == to) || same_bytes(from, &to) {
      (name, to)
   } else {
      let name = free_name(&paths.backgrounds_dir, &name);
      let to = paths.backgrounds_dir.join(&name);
      fs::copy(from, &to).with_context(|| format!("could not copy the picture to {name}"))?;
      (name, to)
   };
   debug_assert!(to.exists());
   theme_of(paths, &name, &picture)
}

/// Makes a theme of a picture that lies in the backgrounds folder.
pub(crate) fn wear_picture(paths: &PhencordPaths, file: &str) -> Result<String> {
   let Some(path) = paths.resolve_contained(&format!("backgrounds/{file}")) else {
      bail!("{file} is not in the backgrounds folder");
   };
   if from_picture::clean_file_name(file) != file {
      return add_picture(paths, &path);
   }
   theme_of(paths, file, &picture::load_picture(&path)?)
}

fn theme_of(
   paths: &PhencordPaths,
   file: &str,
   picture: &phencord_backdrop::DecodedImage,
) -> Result<String> {
   fs::create_dir_all(&paths.themes_dir)?;
   let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
   let theme = free_name(&paths.themes_dir, &format!("{stem}{THEME_ENDING}"));
   let css = from_picture::theme(file, picture);
   write_private_atomic(&paths.themes_dir.join(&theme), css.as_bytes())?;
   Ok(theme)
}

fn same_bytes(a: &Path, b: &Path) -> bool {
   let size = |path: &Path| fs::metadata(path).ok().map(|meta| meta.len());
   size(a).is_some_and(|len| Some(len) == size(b))
      && fs::read(a)
         .ok()
         .is_some_and(|bytes| fs::read(b).is_ok_and(|other| other == bytes))
}

/// `name`, then `name-2`, `name-3` and so on.
fn numbered(name: &str, n: u32) -> String {
   match name.split_once('.') {
      _ if n == 1 => name.to_owned(),
      Some((stem, ending)) => format!("{stem}-{n}.{ending}"),
      None => format!("{name}-{n}"),
   }
}

/// The first [`numbered`] name that no file has.
fn free_name(folder: &Path, name: &str) -> String {
   (1..u32::MAX)
      .map(|n| numbered(name, n))
      .find(|name| {
         !folder.join(name).exists()
            && (folder.ends_with("backgrounds") || built_in(name).is_none())
      })
      .unwrap_or_else(|| name.to_owned())
}
