//! Which Discord Phencord works in.

/// The one release channel of Discord that Phencord supports. A copy of
/// Discord Development from before v0.3.13 moves here with its next update.
pub const DISCORD_CHANNEL: &str = "stable";

/// What Phencord's own copy of Discord is called wherever a person sees it.
/// Discord calls the stable app just "Discord", the same as the regular one,
/// and that one is never touched.
pub const DISCORD_COPY_NAME: &str = "Discord Phoenix";

/// What Discord calls its release channel `channel`.
pub fn channel_name(channel: &str) -> &str {
   match channel {
      "stable" => "Stable",
      "ptb" => "PTB",
      "canary" => "Canary",
      "development" => "Development",
      other => other,
   }
}
