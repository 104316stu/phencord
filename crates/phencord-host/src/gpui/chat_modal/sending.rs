//! Auto translate: translates a message while Discord is about to send it, as
//! the original does. If that fails, the message goes out as it was written.

use std::{
   io::Read,
   sync::{
      LazyLock,
      atomic::{
         AtomicBool,
         AtomicU64,
         Ordering,
      },
      mpsc,
   },
   time::{
      Duration,
      Instant,
   },
};

use phencord_common::{
   PhencordPaths,
   config::PhencordConfig,
};
use serde_json::{
   Value,
   json,
};

use super::{
   AUTO_TRANSLATE,
   TRANSLATE,
   cached_config,
   languages::DETECT,
};
use crate::plugins::api::actions::ToastKind;

const SHOW_BUBBLE: &str = "showAutoTranslateTooltip";
/// The original's address and its public key.
const GOOGLE: &str = "https://translate-pa.googleapis.com/v1/translate";
const GOOGLE_KEY: &str = "AIzaSyDLEeFI5OtFBwYBIoK_jj5m32rZK5CkCXA";
/// Longest that a message waits. Discord stands still if it sends from the
/// thread that draws, so it waits less there.
const WAIT: Duration = Duration::from_secs(8);
const WAIT_DRAWING: Duration = Duration::from_secs(3);
const MAX_ANSWER: u64 = 256 * 1024;
/// What Discord takes from everyone.
const MAX_MESSAGE: usize = 2000;

const FAILED: &str = "Could not translate your message, so it was sent as you wrote it";

/// How long the bubble over the button stays.
const BUBBLE_MS: u64 = 2000;
/// When it goes, in milliseconds since [`now_ms`] was first asked; 0 for none.
static BUBBLE_UNTIL: AtomicU64 = AtomicU64::new(0);

/// One for all messages: the open connection makes the next one faster.
static AGENT: LazyLock<ureq::Agent> =
   LazyLock::new(|| crate::gpui::net_backup::hardened_http_agent_with_timeout(WAIT));

#[derive(Clone, Debug, PartialEq, Eq)]
struct Job {
   service: String,
   key:     String,
   from:    String,
   to:      String,
   text:    String,
}

impl Job {
   /// `None` when nothing is to be translated.
   fn of(config: &PhencordConfig, message: &Value) -> Option<Self> {
      if config.safe_mode
         || !config.plugins.get(TRANSLATE).copied().unwrap_or(false)
         || !config.plugin_setting_bool(TRANSLATE, AUTO_TRANSLATE, false)
      {
         return None;
      }
      let text = message.get("content")?.as_str()?;
      if text.trim().is_empty() {
         return None;
      }
      let get = |key, default| {
         let value = config.plugin_setting_str(TRANSLATE, key, default).trim();
         if value.is_empty() { default } else { value }.to_owned()
      };
      let service = get("service", "google");
      Some(Self {
         key: get(
            if service == "kagi" {
               "kagiSession"
            } else {
               "deeplApiKey"
            },
            "",
         ),
         service,
         from: get("sentInput", DETECT),
         to: get("sentOutput", "en"),
         text: text.to_owned(),
      })
   }

   fn run(&self) -> Result<String, String> {
      match self.service.as_str() {
         "deepl" | "deepl-pro" => self.deepl(),
         "kagi" => self.kagi(),
         _ => self.google(&self.from, &self.to),
      }
   }

   fn google(&self, from: &str, to: &str) -> Result<String, String> {
      let answer = AGENT
         .get(GOOGLE)
         .query("params.client", "gtx")
         .query("dataTypes", "TRANSLATION")
         .query("key", GOOGLE_KEY)
         .query("query.sourceLanguage", from)
         .query("query.targetLanguage", to)
         .query("query.text", &self.text)
         .call();
      text_at(&read(answer)?, "/translation")
   }

   fn deepl(&self) -> Result<String, String> {
      let instead = |why: &str| {
         toast(why);
         self.google(google_code(&self.from), google_code(&self.to))
      };
      if self.key.is_empty() {
         return instead("DeepL API key is not set. Using Google Translate");
      }
      let host = if self.service == "deepl-pro" {
         "api"
      } else {
         "api-free"
      };
      let mut body = json!({ "text": [self.text], "target_lang": self.to });
      if self.from != DETECT {
         body["source_lang"] = self.from.split('-').next().into();
      }
      let answer = AGENT
         .post(&format!("https://{host}.deepl.com/v2/translate"))
         .set("Content-Type", "application/json")
         .set("Authorization", &format!("DeepL-Auth-Key {}", self.key))
         .send_string(&body.to_string());
      if let Err(ureq::Error::Status(456, _)) = answer {
         return instead("DeepL API quota exceeded. Using Google Translate");
      }
      text_at(&read(answer)?, "/translations/0/text")
   }

   fn kagi(&self) -> Result<String, String> {
      let body =
         json!({ "text": self.text, "from": self.from, "to": self.to, "model": "standard" });
      let answer = AGENT
         .post("https://translate.kagi.com/api/translate")
         .set("Content-Type", "application/json")
         .set("Cookie", &format!("kagi_session={}", self.key))
         .send_string(&body.to_string());
      text_at(&read(answer)?, "/translation")
   }
}

/// DeepL's name of a language as Google calls it.
fn google_code(deepl: &str) -> &str {
   match deepl {
      "" => DETECT,
      "nb" => "no",
      "zh-hans" => "zh-CN",
      "zh-hant" => "zh-TW",
      "en-us" | "en-gb" => "en",
      "pt-br" | "pt-pt" => "pt",
      other => other,
   }
}

/// The answer as JSON. Errors never hold the address, which has the message.
fn read(answer: Result<ureq::Response, ureq::Error>) -> Result<Value, String> {
   let answer = answer.map_err(|error| {
      match error {
         ureq::Error::Status(code, _) => format!("HTTP {code}"),
         ureq::Error::Transport(error) => error.kind().to_string(),
      }
   })?;
   serde_json::from_reader(answer.into_reader().take(MAX_ANSWER))
      .map_err(|_| "not an answer".to_owned())
}

fn text_at(answer: &Value, place: &str) -> Result<String, String> {
   answer
      .pointer(place)
      .and_then(Value::as_str)
      .filter(|text| !text.trim().is_empty())
      .map(str::to_owned)
      .ok_or_else(|| "no translation".to_owned())
}

fn toast(text: &str) {
   let _ = crate::actions::toast(text, ToastKind::Error);
}

/// Puts the translation into `message`, whose other parts stay as they are.
fn replace(mut message: Value, text: &str, translated: String) -> Result<Vec<u8>, String> {
   let length = translated.encode_utf16().count();
   if length > MAX_MESSAGE && length > text.encode_utf16().count() {
      return Err("the translation is too long".to_owned());
   }
   message["content"] = translated.into();
   serde_json::to_vec(&message).map_err(|error| error.to_string())
}

/// Runs `work` elsewhere, and waits for it at most `wait`.
fn within<T: Send + 'static>(
   wait: Duration,
   work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
   let (send, result) = mpsc::channel();
   std::thread::Builder::new()
      .name("phencord-translate".to_owned())
      .spawn(move || send.send(work()))
      .map_err(|error| error.to_string())?;
   result
      .recv_timeout(wait)
      .unwrap_or_else(|_| Err("took too long".to_owned()))
}

fn now_ms() -> u64 {
   static START: LazyLock<Instant> = LazyLock::new(Instant::now);
   u64::try_from(START.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Whether the button says that a message is translated.
pub(super) fn bubble_is_shown() -> bool {
   BUBBLE_UNTIL.load(Ordering::Acquire) > now_ms()
}

fn show_bubble() {
   BUBBLE_UNTIL.store(now_ms() + BUBBLE_MS, Ordering::Release);
   crate::ui_tap::request_refresh();
   let _ = std::thread::Builder::new()
      .name("phencord-bubble".to_owned())
      .spawn(|| {
         std::thread::sleep(Duration::from_millis(BUBBLE_MS + 20));
         crate::ui_tap::request_refresh();
      });
}

/// A message that Discord is about to send, translated. `None` leaves it as it
/// is.
pub(crate) fn translate_sent(raw: &[u8]) -> Option<Vec<u8>> {
   static TOLD: AtomicBool = AtomicBool::new(false);
   let config = cached_config(&PhencordPaths::resolve().ok()?);
   if !config.plugin_setting_bool(TRANSLATE, AUTO_TRANSLATE, false) {
      return None;
   }
   let message = serde_json::from_slice::<Value>(raw).ok()?;
   let job = Job::of(&config, &message)?;
   if config.plugin_setting_bool(TRANSLATE, SHOW_BUBBLE, true) {
      show_bubble();
   }
   let text = job.text.clone();
   let drawing = crate::native_input::on_window_thread();
   let start = Instant::now();
   let done = within(if drawing { WAIT_DRAWING } else { WAIT }, move || job.run())
      .and_then(|translated| replace(message, &text, translated));
   if !TOLD.swap(true, Ordering::Relaxed) {
      let ms = start.elapsed().as_millis();
      log::info!("translate: first message took {ms} ms, window thread: {drawing}");
   }
   match done {
      Ok(message) => Some(message),
      Err(error) => {
         log::warn!("translate: a message was sent as it was written: {error}");
         toast(FAILED);
         None
      },
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn config(settings: &[(&str, Value)]) -> PhencordConfig {
      let mut config = PhencordConfig::default();
      config.plugins.insert(TRANSLATE.to_owned(), true);
      for (key, value) in settings {
         config.set_plugin_setting(TRANSLATE, key, value.clone());
      }
      config
   }

   #[test]
   fn only_text_is_translated_and_only_while_it_is_on() {
      let on = config(&[(AUTO_TRANSLATE, true.into()), ("sentOutput", "es".into())]);
      let job = Job::of(&on, &json!({ "content": "good morning" })).unwrap();
      assert_eq!(
         (job.service.as_str(), job.from.as_str(), job.to.as_str()),
         ("google", "auto", "es")
      );
      assert_eq!(Job::of(&on, &json!({ "content": " " })), None);
      assert_eq!(Job::of(&on, &json!({ "sticker_ids": ["1"] })), None);
      let message = json!({ "content": "good morning" });
      assert_eq!(Job::of(&config(&[]), &message), None);
      let mut off = on;
      off.plugins.insert(TRANSLATE.to_owned(), false);
      assert_eq!(Job::of(&off, &message), None);
   }

   #[test]
   fn everything_but_the_text_stays() {
      let message = json!({
         "content": "good morning",
         "nonce": "5",
         "flags": 4,
         "attachments": [{ "id": "0", "filename": "a.png" }],
         "message_reference": { "message_id": "7" },
      });
      let sent = replace(message.clone(), "good morning", "buenos días".to_owned()).unwrap();
      let mut expected = message.clone();
      expected["content"] = "buenos días".into();
      assert_eq!(serde_json::from_slice::<Value>(&sent).unwrap(), expected);
      assert!(replace(message, "good morning", "a".repeat(2001)).is_err());
   }

   #[test]
   fn answers_without_a_text_are_errors() {
      let google = json!({ "translation": "hello", "sourceLanguage": "nl" });
      assert_eq!(text_at(&google, "/translation").unwrap(), "hello");
      let deepl = json!({ "translations": [{ "text": "hello" }] });
      assert_eq!(text_at(&deepl, "/translations/0/text").unwrap(), "hello");
      for bad in [json!({}), json!({ "translation": "" }), json!([])] {
         assert!(text_at(&bad, "/translation").is_err());
      }
   }

   #[test]
   fn a_message_never_waits_longer_than_allowed() {
      let start = Instant::now();
      let slow = within(Duration::from_millis(50), || {
         std::thread::sleep(Duration::from_secs(5));
         Ok(())
      });
      assert!(slow.is_err() && start.elapsed() < Duration::from_secs(2));
      assert_eq!(within(WAIT, || Ok(1)), Ok(1));
      let broken: Result<(), _> = within(WAIT, || panic!("expected"));
      assert!(broken.is_err());
   }

   /// Asks Google: `cargo test -- --ignored translates_with_google`.
   #[test]
   #[ignore = "needs the internet"]
   fn translates_with_google() {
      let on = config(&[(AUTO_TRANSLATE, true.into())]);
      let text = "hallo wereld <@123456789012345678> <:pepe:123456789012345678>";
      let job = Job::of(&on, &json!({ "content": text })).unwrap();
      let answer = job.run().unwrap();
      assert!(answer.to_lowercase().contains("hello world"), "{answer}");
      assert!(answer.contains("<@123456789012345678> <:pepe:123456789012345678>"));

      let long = "привет мир, как дела? ".repeat(90);
      let job = Job::of(&on, &json!({ "content": long })).unwrap();
      let answer = job.run().unwrap();
      assert!(answer.len() > 1500 && answer.is_ascii(), "{answer}");
   }
}
