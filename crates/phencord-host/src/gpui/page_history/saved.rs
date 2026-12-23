//! Keeps the profile pictures of the history on this PC, since Discord deletes
//! the old ones. Above [`LIMIT`] the oldest are deleted.
//!
//! Discord loads pictures by address only, so a server on this PC hands them
//! out: only on the loopback address, under a path that is new for every start.

use std::{
   collections::HashSet,
   fmt::Write as _,
   fs,
   hash::{
      BuildHasher,
      RandomState,
   },
   io::{
      Read,
      Write,
   },
   net::{
      Ipv4Addr,
      TcpListener,
      TcpStream,
   },
   path::{
      Path,
      PathBuf,
   },
   sync::{
      LazyLock,
      OnceLock,
      mpsc,
   },
   time::Duration,
};

use phencord_common::paths::PhencordPaths;
use sha2::{
   Digest,
   Sha256,
};

/// All pictures together, in bytes.
const LIMIT: u64 = 100 * 1024 * 1024;
/// Pictures of old changes are only fetched below this.
const ROOM: u64 = LIMIT / 10 * 9;
/// Largest picture that is saved.
const MAX_PICTURE: u64 = 4 * 1024 * 1024;
/// Between two downloads, so that a long list does not come at once.
const PAUSE: Duration = Duration::from_millis(250);

/// A picture to save.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Wanted {
   pub(super) user: String,
   pub(super) hash: String,
   /// Someone has it now; others are part of an old change.
   pub(super) now:  bool,
}

static ADDRESS: OnceLock<Option<String>> = OnceLock::new();
static QUEUE: LazyLock<Option<mpsc::Sender<Vec<Wanted>>>> = LazyLock::new(|| {
   let (send, queue) = mpsc::channel();
   std::thread::Builder::new()
      .name("phencord-history-pictures".to_owned())
      .spawn(move || worker(&queue))
      .ok()
      .map(|_| send)
});

fn folder() -> Option<PathBuf> {
   let paths = PhencordPaths::resolve().ok()?;
   Some(paths.root.join("plugin-data").join("history-pictures"))
}

/// The file name of a picture. `None` unless both parts look like Discord's, so
/// that a name never leaves the folder.
fn file_name(user: &str, hash: &str) -> Option<String> {
   let hex = hash.strip_prefix("a_").unwrap_or(hash);
   let valid = (1..=20).contains(&user.len())
      && user.bytes().all(|b| b.is_ascii_digit())
      && hex.len() == 32
      && hex
         .bytes()
         .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
   valid.then(|| format!("{user}_{hash}.webp"))
}

fn size(file: &Path) -> Option<u64> {
   fs::metadata(file).ok().map(|m| m.len())
}

/// What is known about a picture.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum State {
   /// The address it is handed out under.
   Saved(String),
   /// Discord had already deleted it.
   Gone,
   Unknown,
}

pub(super) fn state(user: &str, hash: &str) -> State {
   let found = file_name(user, hash).and_then(|name| {
      let size = size(&folder()?.join(&name))?;
      Some((name, size))
   });
   match found {
      None => State::Unknown,
      // An empty file marks a picture that could not be saved any more.
      Some((_, 0)) => State::Gone,
      Some((name, _)) => {
         ADDRESS
            .get_or_init(serve)
            .as_ref()
            .map_or(State::Unknown, |base| {
               State::Saved(format!("{base}/{name}?size=128"))
            })
      },
   }
}

/// The user and hash of an address from [`state`].
fn parts(url: &str) -> Option<(&str, &str)> {
   let rest = url.strip_prefix(ADDRESS.get()?.as_ref()?)?;
   let name = rest.strip_prefix('/')?.split('?').next()?;
   name.strip_suffix(".webp")?.split_once('_')
}

/// The file behind an address from [`state`].
pub(super) fn file_of(url: &str) -> Option<PathBuf> {
   let (user, hash) = parts(url)?;
   Some(folder()?.join(file_name(user, hash)?))
}

/// Discord's own address of a picture, for use outside of Discord.
pub(super) fn public(url: &str) -> Option<String> {
   let (user, hash) = parts(url)?;
   Some(format!(
      "https://cdn.discordapp.com/avatars/{user}/{hash}.png?size=1024"
   ))
}

/// Saves the pictures that are missing, in the background.
pub(super) fn keep(wanted: Vec<Wanted>) {
   if cfg!(test) {
      return;
   }
   if let Some(queue) = &*QUEUE {
      let _ = queue.send(wanted);
   }
}

fn worker(queue: &mpsc::Receiver<Vec<Wanted>>) {
   let Some(dir) = folder().filter(|dir| fs::create_dir_all(dir).is_ok()) else {
      log::warn!("history: no folder for pictures");
      return;
   };
   let agent = crate::gpui::net_backup::hardened_http_agent_with_timeout(Duration::from_secs(15));
   let cache = std::env::var_os("LOCALAPPDATA").map(|dir| {
      PathBuf::from(dir)
         .join("Discord")
         .join("phoenix")
         .join("media")
         .join("public")
   });
   let mut tried = HashSet::new();
   let mut total: u64 = pictures(&dir).iter().map(|p| p.size).sum();
   while let Ok(wanted) = queue.recv() {
      let mut new = 0;
      for w in wanted {
         let Some(name) = file_name(&w.user, &w.hash) else {
            continue;
         };
         let file = dir.join(&name);
         let known = size(&file);
         if (!w.now && total > ROOM) || known.is_some_and(|n| n > 0) || !tried.insert(name.clone())
         {
            continue;
         }
         // Discord did not have it at an earlier start; its cache may by now.
         if known.is_some() {
            if let Some(bytes) = cache.as_deref().and_then(|dir| cached(dir, &w)) {
               if store(&file, &bytes) {
                  total += bytes.len() as u64;
                  new += 1;
               }
            }
            continue;
         }
         let answer = download(&agent, &w).map(|bytes| {
            if bytes.is_empty() {
               cache
                  .as_deref()
                  .and_then(|dir| cached(dir, &w))
                  .unwrap_or_default()
            } else {
               bytes
            }
         });
         match answer {
            Ok(bytes) => {
               if store(&file, &bytes) {
                  total += bytes.len() as u64;
                  new += u32::from(!bytes.is_empty());
               }
            },
            Err(Failure::Later(error)) => {
               // The next list brings it again, and the ones after it.
               log::debug!("history: pictures are saved later: {error}");
               let _ = tried.remove(&name);
               break;
            },
            Err(Failure::Never(error)) => {
               log::debug!("history: a picture was not saved: {error}");
            },
         }
         if total > LIMIT {
            total = make_room(&dir, LIMIT);
         }
         std::thread::sleep(PAUSE);
      }
      if new > 0 {
         log::info!("history: saved {new} pictures, {} KB in all", total / 1024);
      }
   }
}

#[derive(Debug, PartialEq, Eq)]
enum Failure {
   /// No picture could be loaded now.
   Later(String),
   Never(String),
}

/// What an answer other than a picture means: some are about how busy Discord
/// is, and not about the picture.
fn failure(code: u16) -> Failure {
   let text = format!("HTTP {code}");
   if code == 429 || code >= 500 {
      Failure::Later(text)
   } else {
      Failure::Never(text)
   }
}

/// A picture, or nothing when Discord does not have it any more.
fn download(agent: &ureq::Agent, w: &Wanted) -> Result<Vec<u8>, Failure> {
   let url = format!(
      "https://cdn.discordapp.com/avatars/{}/{}.webp?size=512",
      w.user, w.hash
   );
   let answer = match agent.get(&url).call() {
      Ok(answer) => answer,
      Err(ureq::Error::Status(404 | 410, _)) => return Ok(Vec::new()),
      Err(ureq::Error::Status(code, _)) => return Err(failure(code)),
      Err(ureq::Error::Transport(_)) => {
         return Err(Failure::Later("no connection".to_owned()));
      },
   };
   let mut bytes = Vec::new();
   answer
      .into_reader()
      .take(MAX_PICTURE + 1)
      .read_to_end(&mut bytes)
      .map_err(|e| Failure::Later(e.to_string()))?;
   if bytes.len() as u64 > MAX_PICTURE || !bytes.starts_with(b"RIFF") {
      return Err(Failure::Never("not a picture".to_owned()));
   }
   Ok(bytes)
}

/// The addresses Discord itself loads a picture from, the largest first.
const CACHED: [&str; 14] = [
   "webp?size=1024",
   "png?size=1024",
   "png?size=512",
   "webp?size=256&quality=lossless",
   "png",
   "webp?size=128",
   "png?size=128",
   "webp?size=80",
   "webp?size=80&animated=true",
   "png?size=64",
   "webp?size=32",
   "webp?size=24",
   "webp?size=20",
   "webp?size=16",
];

/// The largest copy of a picture in the cache of Discord, which names its files
/// after the hash of their address.
fn cached(dir: &Path, w: &Wanted) -> Option<Vec<u8>> {
   CACHED.iter().find_map(|end| {
      let url = format!(
         "https://cdn.discordapp.com/avatars/{}/{}.{end}",
         w.user, w.hash
      );
      let name = cache_name(&url);
      ["large", "small"].iter().find_map(|kind| {
         let file = dir.join(kind).join(&name);
         size(&file).filter(|n| *n <= MAX_PICTURE)?;
         body(&fs::read(file).ok()?).map(<[u8]>::to_vec)
      })
   })
}

fn cache_name(url: &str) -> String {
   let mut name = String::new();
   for byte in Sha256::digest(url.as_bytes()) {
      let _ = write!(name, "{byte:02x}");
   }
   name + "-0" + &"-0000000000000000".repeat(5)
}

/// The picture in a file of the cache: a mark, the length of the headers, the
/// headers, the picture.
fn body(file: &[u8]) -> Option<&[u8]> {
   let rest = file.strip_prefix(b"LDHTTP1\n")?;
   let (length, rest) = rest.split_first_chunk::<4>()?;
   let picture = rest.get(usize::try_from(u32::from_le_bytes(*length)).ok()?..)?;
   kind(picture).map(|_| picture)
}

/// The type of a picture, `None` when it is something else.
fn kind(picture: &[u8]) -> Option<&'static str> {
   if picture.starts_with(b"RIFF") {
      Some("image/webp")
   } else if picture.starts_with(b"\x89PNG") {
      Some("image/png")
   } else {
      None
   }
}

/// Writes a file that is either complete or not there.
fn store(file: &Path, bytes: &[u8]) -> bool {
   let part = file.with_extension("part");
   let done = fs::write(&part, bytes).and_then(|()| fs::rename(&part, file));
   if let Err(error) = &done {
      log::warn!("history: could not save a picture: {error}");
      let _ = fs::remove_file(&part);
   }
   done.is_ok()
}

struct Picture {
   file:  PathBuf,
   size:  u64,
   saved: std::time::SystemTime,
}

fn pictures(dir: &Path) -> Vec<Picture> {
   fs::read_dir(dir)
      .into_iter()
      .flatten()
      .flatten()
      .filter(|entry| entry.path().extension().is_some_and(|e| e == "webp"))
      .filter_map(|entry| {
         let meta = entry.metadata().ok().filter(|m| m.is_file())?;
         Some(Picture {
            file:  entry.path(),
            size:  meta.len(),
            saved: meta.modified().ok()?,
         })
      })
      .collect()
}

/// Deletes the pictures saved first until `limit` holds. Returns what is left.
fn make_room(dir: &Path, limit: u64) -> u64 {
   let mut all = pictures(dir);
   all.retain(|p| p.size > 0);
   all.sort_by_key(|p| p.saved);
   let mut total: u64 = all.iter().map(|p| p.size).sum();
   let mut deleted = 0;
   for p in all {
      if total <= limit {
         break;
      }
      if fs::remove_file(&p.file).is_ok() {
         total -= p.size;
         deleted += 1;
      }
   }
   log::info!("history: deleted the {deleted} oldest pictures");
   total
}

/// Starts the server. Returns the start of its addresses.
fn serve() -> Option<String> {
   let dir = folder()?;
   let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
   let port = listener.local_addr().ok()?.port();
   // Other programs and web pages cannot guess it.
   let secret: String = (0..2)
      .map(|i| format!("{:016x}", RandomState::new().hash_one(i)))
      .collect();
   let path = format!("/{secret}/");
   std::thread::Builder::new()
      .name("phencord-history-server".to_owned())
      .spawn(move || {
         for stream in listener.incoming().flatten() {
            let (dir, path) = (dir.clone(), path.clone());
            let _ = std::thread::Builder::new().spawn(move || answer(stream, &dir, &path));
         }
      })
      .ok()?;
   Some(format!("http://127.0.0.1:{port}/{secret}"))
}

/// The saved picture that a request asks for.
fn requested(request: &str, path: &str) -> Option<String> {
   let target = request.strip_prefix("GET ")?.split(' ').next()?;
   let name = target.strip_prefix(path)?.split('?').next()?;
   let (user, hash) = name.strip_suffix(".webp")?.split_once('_')?;
   file_name(user, hash)
}

fn answer(mut stream: TcpStream, dir: &Path, path: &str) {
   let wait = Some(Duration::from_secs(3));
   if stream.set_read_timeout(wait).is_err() || stream.set_write_timeout(wait).is_err() {
      return;
   }
   let mut request = Vec::new();
   let mut part = [0; 1024];
   while request.len() < 16 * 1024 && !request.windows(4).any(|w| w == b"\r\n\r\n") {
      match stream.read(&mut part) {
         Ok(n) if n > 0 => request.extend_from_slice(&part[..n]),
         _ => return,
      }
   }
   let bytes = requested(&String::from_utf8_lossy(&request), path)
      .and_then(|name| fs::read(dir.join(name)).ok())
      .filter(|bytes| !bytes.is_empty());
   let (status, bytes) = bytes.map_or(("404 Not Found", Vec::new()), |b| ("200 OK", b));
   let head = format!(
      "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
      kind(&bytes).unwrap_or("text/plain"),
      bytes.len()
   );
   let _ = stream
      .write_all(head.as_bytes())
      .and_then(|()| stream.write_all(&bytes));
}

#[cfg(test)]
mod tests {
   use super::*;

   const HASH: &str = "0123456789abcdef0123456789abcdef";

   struct Folder(PathBuf);

   impl Folder {
      fn new(name: &str) -> Self {
         let name = format!("phencord-history-{name}-{}", std::process::id());
         let dir = std::env::temp_dir().join(name);
         fs::create_dir_all(&dir).unwrap();
         Self(dir)
      }
   }

   impl Drop for Folder {
      fn drop(&mut self) {
         let _ = fs::remove_dir_all(&self.0);
      }
   }

   #[test]
   fn only_hands_out_pictures() {
      let ask = |target: &str| requested(&format!("GET {target} HTTP/1.1\r\n\r\n"), "/key/");
      let name = format!("12_a_{HASH}.webp");
      assert_eq!(ask(&format!("/key/{name}?size=128")), Some(name.clone()));
      assert_eq!(ask(&format!("/other/{name}")), None);
      assert_eq!(ask("/key/../../config.json"), None);
      assert_eq!(ask(&format!("/key/..\\12_{HASH}.webp")), None);
      assert_eq!(
         requested(&format!("POST /key/{name} HTTP/1.1"), "/key/"),
         None
      );
   }

   #[test]
   fn takes_the_largest_copy_from_the_cache() {
      let dir = Folder::new("cache");
      let small = dir.0.join("small");
      fs::create_dir_all(&small).unwrap();
      let w = Wanted {
         user: "12".to_owned(),
         hash: HASH.to_owned(),
         now:  false,
      };
      assert_eq!(cached(&dir.0, &w), None);
      for (end, picture) in [("webp?size=32", "RIFF32"), ("webp?size=80", "RIFF80")] {
         let name = cache_name(&format!(
            "https://cdn.discordapp.com/avatars/12/{HASH}.{end}"
         ));
         let file = [b"LDHTTP1\n\x02\0\0\0{}", picture.as_bytes()].concat();
         fs::write(small.join(name), file).unwrap();
      }
      assert_eq!(cached(&dir.0, &w), Some(b"RIFF80".to_vec()));
      assert_eq!(body(b"LDHTTP1\n\xff\xff\0\0{}RIFF"), None, "cut off");
      assert_eq!(body(b"LDHTTP1\n\x02\0\0\0{}<html>"), None);
   }

   #[test]
   fn tries_again_only_what_can_still_work() {
      let later = |code| matches!(failure(code), Failure::Later(_));
      assert!(later(429) && later(503));
      assert!(!later(403) && !later(400));
   }

   #[test]
   fn deletes_the_oldest_above_the_limit() {
      let dir = Folder::new("limit");
      let start = std::time::SystemTime::now() - Duration::from_secs(1_000);
      for (i, bytes) in [40, 0, 40, 40].into_iter().enumerate() {
         let file = dir.0.join(format!("{i}_{HASH}.webp"));
         fs::write(&file, vec![1; bytes]).unwrap();
         fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(start + Duration::from_secs(i as u64))
            .unwrap();
      }
      assert_eq!(make_room(&dir.0, 90), 80);
      let mut left: Vec<_> = pictures(&dir.0)
         .into_iter()
         .map(|p| p.file.file_name().unwrap().to_string_lossy()[..1].to_owned())
         .collect();
      left.sort();
      assert_eq!(left, ["1", "2", "3"], "the mark of a gone one stays");
   }

   #[test]
   fn serves_a_file_over_the_loopback() {
      let dir = Folder::new("server");
      let name = file_name("12", HASH).unwrap();
      assert!(store(&dir.0.join(&name), b"RIFFdata"));
      let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
      let to = listener.local_addr().unwrap();
      let folder = dir.0.clone();
      let server = std::thread::spawn(move || {
         answer(listener.accept().unwrap().0, &folder, "/key/");
      });
      let mut client = TcpStream::connect(to).unwrap();
      write!(client, "GET /key/{name} HTTP/1.1\r\n\r\n").unwrap();
      let mut got = String::new();
      client.read_to_string(&mut got).unwrap();
      server.join().unwrap();
      assert!(got.starts_with("HTTP/1.1 200 OK") && got.ends_with("RIFFdata"));
   }
}
