//! Settings schema, event types, Latin filtering, and single-pass template
//! formatting for `VcNarrator`.

use phencord_sdk::{
   NarratorUtterance,
   Settings,
   normalize_whitespace,
};

/// All 12 configurable settings for `VcNarrator`, matching the native plugin
/// keys and bounds.
#[derive(Clone, Debug, PartialEq, Settings)]
pub struct VcNarratorSettings {
   #[setting(
      key = "voice",
      label = "Voice",
      description = "ID of a Mac voice like com.apple.voice.compact.en-US.Samantha, empty for the standard one. Windows ignores this.",
      default = "",
      placeholder = "System default voice"
   )]
   pub voice:            String,
   #[setting(
      key = "volume",
      label = "Volume",
      description = "How loud the voice is, from 0 for silent to 1 for the loudest",
      default = 1.0,
      min = 0.0,
      max = 1.0,
      step = 0.05,
      unit = ""
   )]
   pub volume:           f64,
   #[setting(
      key = "rate",
      label = "Rate",
      description = "How fast the voice speaks, 1 is its normal speed",
      default = 1.0,
      min = 0.1,
      max = 2.0,
      step = 0.1,
      unit = "x"
   )]
   pub rate:             f64,
   #[setting(
      key = "sayOwnName",
      label = "Say Own Name",
      description = "Say your own name when you join, leave or mute yourself",
      default = false
   )]
   pub say_own_name:     bool,
   #[setting(
      key = "latinOnly",
      label = "Latin Only",
      description = "Leave letters that are not Latin out of the names of people and channels",
      default = false
   )]
   pub latin_only:       bool,
   #[setting(
      key = "joinMessage",
      label = "Join Message",
      description = "What the voice says when somebody joins your channel. Their username goes where {{USER}} stands.",
      default = "{{USER}} joined",
      placeholder = "{{USER}} joined"
   )]
   pub join_message:     String,
   #[setting(
      key = "leaveMessage",
      label = "Leave Message",
      description = "What the voice says when somebody leaves your channel. Their username goes where {{USER}} stands.",
      default = "{{USER}} left",
      placeholder = "{{USER}} left"
   )]
   pub leave_message:    String,
   #[setting(
      key = "moveMessage",
      label = "Move Message",
      description = "What the voice says when you go to another channel. Its name goes where {{CHANNEL}} stands.",
      default = "{{USER}} moved to {{CHANNEL}}",
      placeholder = "{{USER}} moved to {{CHANNEL}}"
   )]
   pub move_message:     String,
   #[setting(
      key = "muteMessage",
      label = "Mute Message",
      description = "What the voice says when you mute yourself",
      default = "{{USER}} muted",
      placeholder = "{{USER}} muted"
   )]
   pub mute_message:     String,
   #[setting(
      key = "unmuteMessage",
      label = "Unmute Message",
      description = "What the voice says when you unmute yourself",
      default = "{{USER}} unmuted",
      placeholder = "{{USER}} unmuted"
   )]
   pub unmute_message:   String,
   #[setting(
      key = "deafenMessage",
      label = "Deafen Message",
      description = "What the voice says when you deafen yourself",
      default = "{{USER}} deafened",
      placeholder = "{{USER}} deafened"
   )]
   pub deafen_message:   String,
   #[setting(
      key = "undeafenMessage",
      label = "Undeafen Message",
      description = "What the voice says when you undeafen yourself",
      default = "{{USER}} undeafened",
      placeholder = "{{USER}} undeafened"
   )]
   pub undeafen_message: String,
}

impl VcNarratorSettings {
   pub fn trimmed_voice(&self) -> Option<String> {
      let trimmed = self.voice.trim();
      (!trimmed.is_empty()).then(|| trimmed.to_owned())
   }

   pub fn template_for(&self, event: NarratorEvent) -> &str {
      match event {
         NarratorEvent::Join => &self.join_message,
         NarratorEvent::Leave => &self.leave_message,
         NarratorEvent::Move => &self.move_message,
         NarratorEvent::Mute => &self.mute_message,
         NarratorEvent::Unmute => &self.unmute_message,
         NarratorEvent::Deafen => &self.deafen_message,
         NarratorEvent::Undeafen => &self.undeafen_message,
      }
   }
}

/// Voice state event kinds announced by `VcNarrator`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NarratorEvent {
   Join,
   Leave,
   Move,
   Mute,
   Unmute,
   Deafen,
   Undeafen,
}

/// User and channel identity fields available to `VcNarrator` message
/// templates.
#[derive(Clone, Copy, Debug)]
pub struct NarratorIdentity<'a> {
   pub username:     &'a str,
   pub display_name: Option<&'a str>,
   pub nickname:     Option<&'a str>,
   pub channel_name: &'a str,
   pub is_self:      bool,
}

/// Returns `true` for Latin script letters (Basic Latin, Latin-1 Supplement,
/// Latin Extended A/B/Additional), ASCII digits, common name punctuation, and
/// ASCII whitespace.
fn is_latin_narrator_char(c: char) -> bool {
   if c.is_ascii_alphanumeric() || c.is_ascii_whitespace() {
      return true;
   }
   if matches!(c, '-' | '_' | '\'' | '.' | ',' | '!' | '?' | '(' | ')') {
      return true;
   }
   matches!(
       c as u32,
       0x00C0..=0x00D6
           | 0x00D8..=0x00F6
           | 0x00F8..=0x00FF
           | 0x0100..=0x017F
           | 0x0180..=0x024F
           | 0x1E00..=0x1EFF
   )
}

/// Strips non-Latin characters from a spoken display/channel name and
/// normalizes whitespace.
pub fn strip_non_latin(input: &str) -> String {
   let filtered: String = input
      .chars()
      .filter(|&c| is_latin_narrator_char(c))
      .collect();
   normalize_whitespace(&filtered)
}

/// Expands `VcNarrator` template placeholders (`{{USER}}`, `{{DISPLAY_NAME}}`,
/// `{{NICKNAME}}`, `{{CHANNEL}}`) in a single pass so substituted names cannot
/// trigger recursive expansion.
fn expand_narrator_template(
   template: &str,
   user: &str,
   display_name: &str,
   nickname: &str,
   channel: &str,
) -> String {
   let mut out = String::with_capacity(template.len() + 32);
   let mut rest = template;

   while let Some(open) = rest.find("{{") {
      out.push_str(&rest[..open]);
      let after_open = &rest[open + 2..];
      if let Some(close) = after_open.find("}}") {
         let key = &after_open[..close];
         match key {
            "USER" => out.push_str(user),
            "DISPLAY_NAME" => out.push_str(display_name),
            "NICKNAME" => out.push_str(nickname),
            "CHANNEL" => out.push_str(channel),
            _ => {
               out.push_str("{{");
               out.push_str(key);
               out.push_str("}}");
            },
         }
         rest = &after_open[close + 2..];
      } else {
         out.push_str("{{");
         rest = after_open;
         break;
      }
   }
   out.push_str(rest);
   normalize_whitespace(&out)
}

/// Formats a `VcNarrator` announcement utterance honoring all 12 settings.
/// Returns `None` when the template is blank, the resulting text is empty, or
/// `volume <= 0.0`.
pub fn format_narrator_announcement(
   settings: &VcNarratorSettings,
   event: NarratorEvent,
   identity: NarratorIdentity<'_>,
) -> Option<NarratorUtterance> {
   if settings.volume <= 0.0 {
      return None;
   }
   let template = settings.template_for(event);
   if template.trim().is_empty() {
      return None;
   }

   let clean = |raw: &str| -> String {
      if settings.latin_only {
         strip_non_latin(raw)
      } else {
         normalize_whitespace(raw)
      }
   };

   let (user, display_name, nickname) = if identity.is_self && !settings.say_own_name {
      (String::new(), String::new(), String::new())
   } else {
      // Fall back to the next name that still has characters after cleaning so
      // `latinOnly` keeps the login instead of dropping non-Latin display names
      // or nicknames entirely.
      let first = |names: &[Option<&str>]| {
         names
            .iter()
            .flatten()
            .map(|raw| clean(raw))
            .find(|name| !name.is_empty())
            .unwrap_or_default()
      };
      let base_user = clean(identity.username);
      let base_display = first(&[identity.display_name, Some(identity.username)]);
      let base_nick = first(&[
         identity.nickname,
         identity.display_name,
         Some(identity.username),
      ]);
      (base_user, base_display, base_nick)
   };
   let channel = clean(identity.channel_name);

   let text = expand_narrator_template(template, &user, &display_name, &nickname, &channel);
   if text.is_empty() {
      return None;
   }

   Some(NarratorUtterance {
      text,
      voice: settings.trimmed_voice(),
      volume: settings.volume,
      rate: settings.rate,
   })
}
