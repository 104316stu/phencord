//! The command `/greet [sticker_id] [message_id]`.

use crate::DEFAULT_WAVE_STICKER_ID;

/// Parsed `/greet` command invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GreetCommand {
   Send {
      sticker_id:           String,
      message_reference_id: Option<String>,
   },
   InvalidArg,
}

/// Validates a Discord numeric snowflake (`17..=22` ASCII digits, non-zero
/// `u64`).
pub fn is_valid_snowflake(id: &str) -> bool {
   (17..=22).contains(&id.len())
      && id.bytes().all(|b| b.is_ascii_digit())
      && id.parse::<u64>().is_ok_and(|n| n > 0)
}

/// Parses `/greet [sticker_id] [message_reference_id]` without matching
/// prefixes like `/greeting`.
pub fn parse_greet_command(content: &str, default_sticker: &str) -> Option<GreetCommand> {
   let trimmed = content.trim();
   let rest = if trimmed == "/greet" {
      ""
   } else {
      let after = trimmed.strip_prefix("/greet")?;
      let first_char = after.chars().next()?;
      if !first_char.is_whitespace() {
         return None;
      }
      after.trim()
   };

   let mut parts = rest.split_whitespace();
   let sticker_id = match parts.next() {
      Some(raw) if is_valid_snowflake(raw) => raw.to_owned(),
      Some(_) => return Some(GreetCommand::InvalidArg),
      None if is_valid_snowflake(default_sticker) => default_sticker.to_owned(),
      None => DEFAULT_WAVE_STICKER_ID.to_owned(),
   };
   let message_reference_id = match parts.next() {
      Some(raw) if is_valid_snowflake(raw) => Some(raw.to_owned()),
      Some(_) => return Some(GreetCommand::InvalidArg),
      None => None,
   };
   if parts.next().is_some() {
      return Some(GreetCommand::InvalidArg);
   }
   Some(GreetCommand::Send {
      sticker_id,
      message_reference_id,
   })
}
