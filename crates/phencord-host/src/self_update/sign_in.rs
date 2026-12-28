//! Hands Discord's sign-in over to the new Discord during an update on a Mac.
//!
//! Discord keeps the sign-in as a record in the keychain. Our signature does
//! not come from Apple, so macOS opens such a record only for the exact program
//! that wrote it, and every new Discord had to ask for the password of the Mac.
//! A longer list of trusted programs does not change that, but nobody is asked
//! when a program writes such a record itself. So the old Discord starts the
//! new one once before it quits and passes the sign-in on through a socket.
//! The new one makes the record its own and ends before Discord's `main`.
//!
//! The two can have different versions of Phencord inside. [`TAKE_OVER_ENV`],
//! the message (its length in 8 bytes, little endian, and the sign-in) and
//! [`TAKEN`] are all they know of each other, so these have to stay as they
//! are.

use std::{
   env,
   io::{
      self,
      Read,
      Write,
   },
   mem,
   net::Shutdown,
   os::{
      fd::{
         AsFd,
         OwnedFd,
      },
      unix::net::UnixStream,
   },
   panic,
   path::Path,
   process::{
      self,
      Command,
      Stdio,
   },
   time::{
      Duration,
      Instant,
   },
};

use anyhow::{
   Context,
   Result,
   ensure,
};
use phencord_sigscan::patcher;
use rustix::net::sockopt::set_socket_nosigpipe;
use security_framework::{
   item::{
      ItemClass,
      ItemSearchOptions,
      Reference,
      SearchResult,
   },
   os::macos::{
      keychain::{
         KeychainUserInteractionLock,
         SecKeychain,
      },
      keychain_item::SecKeychainItem,
   },
   passwords::{
      PasswordOptions,
      generic_password,
      set_generic_password_options,
   },
};

// The keychain needs Foundation from macOS 26 on. Linked like this it is ready
// before the constructor of Phencord runs, which takes over the sign-in.
#[link(name = "Foundation", kind = "framework")]
extern "C" {}

/// Marks a Discord that is started only to take over the sign-in.
const TAKE_OVER_ENV: &str = "PHENCORD_TAKE_OVER_SIGN_IN";
/// The answer of a new Discord that has the sign-in.
const TAKEN: &str = "taken";

/// The record of our copy. The regular Discord keeps its own under another
/// name.
const SERVICE: &str = "com.discord.libdiscord.storage.integrated";
const ACCOUNT: &str = "libdiscord:secrets";
/// What Discord writes beside it for whoever opens Keychain Access.
const LABEL: &str = "Discord sign-in";
const COMMENT: &str = "Keeps you signed in to Discord. Deleting it signs you out.";
/// `errSecItemNotFound` of macOS.
const NOT_FOUND: i32 = -25300;

const MAX_MESSAGE: u64 = 1024 * 1024;
const MAX_ANSWER: u64 = 4096;
/// How long either side may keep the other waiting. macOS looks at a new
/// program before its first start.
const PATIENCE: Duration = Duration::from_secs(15);

/// The record with the sign-in, as this program sees it. Tests have their own.
trait Record {
   fn read(&self) -> Result<Vec<u8>>;
   /// Writes into the present record, if there is one.
   fn change(&self, sign_in: &[u8]) -> Result<()>;
   /// Puts a new record in the place of the present one.
   fn renew(&self, sign_in: &[u8]) -> Result<()>;
}

/// Makes the record one of this program.
fn keep(record: &impl Record, sign_in: &[u8]) -> Result<()> {
   // The last writer owns it if both are signed with the same key. While the
   // keychain is locked this fails, and nothing is lost.
   record.change(sign_in)?;
   if record.read().is_err() {
      // With different keys nobody can open it any more.
      record.renew(sign_in)?;
   }
   ensure!(record.read()? == sign_in, "something else was kept");
   Ok(())
}

struct InKeychain;

impl InKeychain {
   /// New records go into the default keychain, and a copy in another one stays
   /// as it is.
   fn present(&self) -> Result<Option<SecKeychainItem>> {
      let found = ItemSearchOptions::new()
         .keychains(&[SecKeychain::default()?])
         .class(ItemClass::generic_password())
         .service(SERVICE)
         .account(ACCOUNT)
         .load_refs(true)
         .search();
      match found {
         Ok(found) => {
            Ok(found.into_iter().find_map(|found| {
               match found {
                  SearchResult::Ref(Reference::KeychainItem(record)) => Some(record),
                  _ => None,
               }
            }))
         },
         Err(e) if e.code() == NOT_FOUND => Ok(None),
         Err(e) => Err(e).context("cannot look for the record"),
      }
   }
}

impl Record for InKeychain {
   fn read(&self) -> Result<Vec<u8>> {
      generic_password(PasswordOptions::new_generic_password(SERVICE, ACCOUNT))
         .context("cannot open the record")
   }

   fn change(&self, sign_in: &[u8]) -> Result<()> {
      if let Some(mut record) = self.present()? {
         record
            .set_password(sign_in)
            .context("cannot write into the record")?;
      }
      Ok(())
   }

   fn renew(&self, sign_in: &[u8]) -> Result<()> {
      // `SecItemDelete` refuses the record of another program, this does not.
      if let Some(record) = self.present()? {
         record.delete();
      }
      ensure!(self.present()?.is_none(), "cannot delete the old record");
      let mut options = PasswordOptions::new_generic_password(SERVICE, ACCOUNT);
      options.set_label(LABEL);
      options.set_description(LABEL);
      options.set_comment(COMMENT);
      set_generic_password_options(sign_in, options).context("cannot write a new record")
   }
}

/// The sign-in that the new Discord has now.
pub(super) struct HandedOver {
   sign_in: Vec<u8>,
   quiet:   KeychainUserInteractionLock,
}

/// Lets the new Discord in `app` take over the sign-in. When there is none, or
/// something goes wrong, the record stays with this Discord and macOS asks the
/// new one for the password.
pub(super) fn hand_over(app: &Path) -> Option<HandedOver> {
   let started = Instant::now();
   // Where macOS would ask, it refuses instead.
   let found = SecKeychain::disable_user_interaction()
      .map_err(anyhow::Error::from)
      .and_then(|quiet| Ok((quiet, InKeychain.read()?)));
   let (quiet, sign_in) = match found {
      Ok(found) => found,
      Err(e) => {
         log::info!("sign-in: nothing to hand over: {e:#}");
         return None;
      },
   };
   let taken =
      patcher::resolve_executable(app).and_then(|new| start_and_pass(&new, &sign_in, PATIENCE));
   match taken {
      Ok(()) => {
         log::info!(
            "sign-in: the new Discord has it after {} ms",
            started.elapsed().as_millis()
         );
         Some(HandedOver { sign_in, quiet })
      },
      Err(e) => {
         log::warn!("sign-in: not handed over: {e:#}");
         take_back(&InKeychain, &sign_in);
         None
      },
   }
}

impl HandedOver {
   /// Says whether the new Discord really takes the place of this one.
   pub(super) fn finish(self, comes: bool) {
      if comes {
         // The record is not ours any more, and nobody shall be asked for it
         // while this Discord quits.
         mem::forget(self.quiet);
      } else {
         take_back(&InKeychain, &self.sign_in);
      }
   }
}

/// Makes sure that this Discord can still open the sign-in. One that it can
/// open is as new as `sign_in` or newer.
fn take_back(record: &impl Record, sign_in: &[u8]) {
   if record.read().is_ok() {
      return;
   }
   if let Err(e) = keep(record, sign_in) {
      log::error!("sign-in: could not be taken back: {e:#}");
   }
}

/// Starts the new Discord and ends it again when it has the sign-in, or has
/// said nothing for too long.
fn start_and_pass(new: &Path, sign_in: &[u8], patience: Duration) -> Result<()> {
   let (ours, theirs) = connection(patience)?;
   let mut new = Command::new(new)
      .env(TAKE_OVER_ENV, "1")
      .stdin(OwnedFd::from(theirs))
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .spawn()
      .context("the new Discord does not start")?;
   let taken = pass(&ours, sign_in);
   let _ = new.kill();
   let _ = new.wait();
   taken
}

/// The ends for the old and for the new Discord.
fn connection(patience: Duration) -> Result<(UnixStream, UnixStream)> {
   let (ours, theirs) = UnixStream::pair()?;
   // Writing to a program that has ended must not end this one.
   set_socket_nosigpipe(&ours, true)?;
   ours.set_read_timeout(Some(patience))?;
   ours.set_write_timeout(Some(patience))?;
   Ok((ours, theirs))
}

fn pass(mut new: &UnixStream, sign_in: &[u8]) -> Result<()> {
   new.write_all(&(sign_in.len() as u64).to_le_bytes())?;
   new.write_all(sign_in)?;
   new.shutdown(Shutdown::Write)?;
   let mut answer = String::new();
   new.take(MAX_ANSWER).read_to_string(&mut answer)?;
   ensure!(answer == TAKEN, "the new Discord answered {answer:?}");
   Ok(())
}

/// Takes over the sign-in and ends the process if the old Discord has started
/// it for that. Comes before everything else of Phencord.
pub(crate) fn take_over_sign_in_if_asked() {
   if env::var_os(TAKE_OVER_ENV).is_none() {
      return;
   }
   // Whatever happens, no second Discord may open.
   let _ = panic::catch_unwind(|| -> Result<()> {
      let old = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
      let taken = SecKeychain::disable_user_interaction()
         .context("cannot switch the questions of macOS off")
         .and_then(|_quiet| take_over(&old, &InKeychain));
      answer(&old, taken)
   });
   process::exit(0);
}

fn answer(mut old: &UnixStream, taken: Result<()>) -> Result<()> {
   let answer = match taken {
      Ok(()) => TAKEN.to_owned(),
      Err(e) => format!("{e:#}"),
   };
   old.write_all(answer.as_bytes())?;
   // Programs that the old one starts at the same moment hold this end as well.
   Ok(old.shutdown(Shutdown::Write)?)
}

fn take_over(old: &UnixStream, record: &impl Record) -> Result<()> {
   let mut message = Vec::new();
   old.take(MAX_MESSAGE).read_to_end(&mut message)?;
   // A Discord that ends while it is writing must not cost the sign-in.
   let (length, sign_in) = message.split_first_chunk().context("nothing came")?;
   ensure!(
      u64::from_le_bytes(*length) == sign_in.len() as u64,
      "a part is missing"
   );
   keep(record, sign_in)
}

#[cfg(test)]
#[path = "sign_in_tests.rs"]
mod tests;
