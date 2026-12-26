//! Per-instance Wasmtime resource limits, fuel/epoch budgets, payload caps, and
//! rate limiters.

#![forbid(unsafe_code)]

use wasmtime::{
   StoreLimits,
   StoreLimitsBuilder,
};

/// Maximum linear memory allocated to a single WASM plugin (16 MiB).
pub const MAX_MEMORY_BYTES: usize = 16 * 1024 * 1024;
/// Maximum linear memory definitions per plugin store.
pub const MAX_MEMORIES: usize = 2;
/// Maximum tables per plugin store.
pub const MAX_TABLES: usize = 16;
/// Maximum elements per indirect table.
pub const MAX_TABLE_ELEMENTS: usize = 10_000;
/// Maximum component/core instances per plugin store.
pub const MAX_INSTANCES: usize = 8;
/// Maximum bytes lifted from guest to host per component hostcall (256 KiB
/// payload + 32 KiB framing headroom).
pub const HOSTCALL_FUEL_BYTES: usize = 288 * 1024;
/// Maximum live component-model handle-table slots permitted per plugin store.
pub const MAX_COMPONENT_HANDLES: usize = 256;
/// Maximum discovered `.wasm` plugins accepted from a single plugin directory.
pub const MAX_DISCOVERED_PLUGINS: usize = 256;
/// Maximum accepted size of a `Verdict::Modified` message returned by a guest
/// hook (256 KiB).
pub const MAX_MODIFIED_MESSAGE_BYTES: usize = 256 * 1024;
/// Maximum extra bytes a message hook may add on top of the input message
/// length (64 KiB).
pub const MAX_MESSAGE_GROWTH_BYTES: usize = 64 * 1024;

/// Largest JSON a call budget is sized for, and with it the largest `READY` or
/// `GUILD_CREATE` handed to plugins (4 MiB). An account in 50 servers gets a
/// `READY` of about 1 MB.
pub const MAX_READING_BYTES: usize = 4 * 1024 * 1024;

/// Fuel and wall-clock epoch budget for a single guest export invocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallBudget {
   pub fuel:        u64,
   pub epoch_ticks: u64,
}

impl CallBudget {
   /// Adds what a plugin needs to work through `bytes` of JSON. Reading it
   /// takes up to 110 fuel per byte, and betterSessions uses 290 in all.
   /// Nothing is added for the part above [`MAX_READING_BYTES`].
   #[must_use]
   pub const fn reading(self, bytes: usize) -> Self {
      let bytes = if bytes > MAX_READING_BYTES {
         MAX_READING_BYTES as u64
      } else {
         bytes as u64
      };
      Self {
         fuel:        self.fuel + bytes * 320,
         epoch_ticks: self.epoch_ticks + bytes / 2048,
      }
   }
}

/// Budget for reading `export manifest()`.
pub const BUDGET_MANIFEST: CallBudget = CallBudget {
   fuel:        1_000_000,
   epoch_ticks: 50,
};
/// Budget for `instantiate`, `enable`, `disable`, and `on-setting-changed`.
pub const BUDGET_LIFECYCLE: CallBudget = CallBudget {
   fuel:        5_000_000,
   epoch_ticks: 50,
};
/// Budget for gateway, message, UI action, and tick callbacks.
pub const BUDGET_EVENT: CallBudget = CallBudget {
   fuel:        2_000_000,
   epoch_ticks: 15,
};
/// Budget for hot voice/audio callbacks (`sound-play`, `voice-join`,
/// `voice-volume`).
pub const BUDGET_HOT_VOICE: CallBudget = CallBudget {
   fuel:        500_000,
   epoch_ticks: 5,
};

/// Maximum log message bytes forwarded to the host logger.
pub const MAX_LOG_BYTES: usize = 2 * 1024;
/// Maximum log calls allowed per [`LOG_WINDOW_MS`].
pub const MAX_LOGS_PER_WINDOW: u32 = 60;
/// Log rate-limit refill window in milliseconds.
pub const LOG_WINDOW_MS: u64 = 10_000;

/// Maximum permission-denial warnings emitted per [`DENIAL_WARN_WINDOW_MS`].
pub const MAX_DENIAL_WARNS_PER_WINDOW: u32 = 5;
/// Permission-denial warning window in milliseconds.
pub const DENIAL_WARN_WINDOW_MS: u64 = 10_000;

/// Maximum toasts allowed per [`TOAST_WINDOW_MS`].
pub const MAX_TOASTS_PER_WINDOW: u32 = 5;
/// Toast rate-limit refill window in milliseconds.
pub const TOAST_WINDOW_MS: u64 = 10_000;
/// Maximum local notices allowed per [`NOTICE_WINDOW_MS`].
pub const MAX_NOTICES_PER_WINDOW: u32 = 10;
/// Local notice rate-limit refill window in milliseconds.
pub const NOTICE_WINDOW_MS: u64 = 10_000;
/// Maximum narrator speak/stop calls allowed per [`NARRATOR_WINDOW_MS`].
pub const MAX_NARRATOR_OPS_PER_WINDOW: u32 = 20;
/// Narrator rate-limit refill window in milliseconds.
pub const NARRATOR_WINDOW_MS: u64 = 10_000;
/// Maximum streamer-mode toggle requests allowed per
/// [`STREAMER_MODE_WINDOW_MS`].
pub const MAX_STREAMER_MODE_OPS_PER_WINDOW: u32 = 10;
/// Streamer-mode rate-limit refill window in milliseconds.
pub const STREAMER_MODE_WINDOW_MS: u64 = 10_000;
/// Maximum UI/theme refresh requests allowed per [`REFRESH_WINDOW_MS`].
pub const MAX_REFRESHES_PER_WINDOW: u32 = 30;
/// UI/theme refresh rate-limit refill window in milliseconds.
pub const REFRESH_WINDOW_MS: u64 = 10_000;
/// Maximum KV store mutations (`set`, `remove`, `clear`) allowed per
/// [`STORE_MUTATION_WINDOW_MS`].
pub const MAX_STORE_MUTATIONS_PER_WINDOW: u32 = 60;
/// KV store mutation rate-limit refill window in milliseconds.
pub const STORE_MUTATION_WINDOW_MS: u64 = 10_000;

/// Maximum finite `SoundDecision.volume` multiplier forwarded to the host
/// mixer.
pub const MAX_SOUND_DECISION_VOLUME: f32 = 2.0;
/// Maximum finite `VoiceDecision::Volume` percentage forwarded to the host
/// mixer (5x boost cap).
pub const MAX_VOICE_DECISION_VOLUME: f32 = 1000.0;
/// Maximum finite `NarratorUtterance.volume` forwarded to OS speech
/// synthesizers.
pub const MAX_NARRATOR_VOLUME: f64 = 1.0;
/// Minimum finite `NarratorUtterance.rate` forwarded to OS speech synthesizers.
pub const MIN_NARRATOR_RATE: f64 = 0.1;
/// Maximum finite `NarratorUtterance.rate` forwarded to OS speech synthesizers.
pub const MAX_NARRATOR_RATE: f64 = 2.0;

/// Maximum dynamic CSS payload per plugin (64 KiB).
pub const MAX_CSS_BYTES: usize = 64 * 1024;
/// Maximum semantic theme tokens per plugin.
pub const MAX_THEME_TOKENS: usize = 64;
/// Maximum UI badges owned by a single plugin.
pub const MAX_BADGES: usize = 256;
/// Maximum UI panel items owned by a single plugin.
/// Longer than other addresses may be: a translator gets the whole message in
/// it, with each letter of some languages as six.
pub const MAX_HTTP_URL_BYTES: usize = 24 * 1024;
pub const MAX_PANEL_ITEMS: usize = 16;
/// Maximum UI menu items owned by a single plugin.
pub const MAX_MENU_ITEMS: usize = 32;

/// Maximum KV keys in a plugin's persistent store.
pub const MAX_STORE_KEYS: usize = 128;
/// Maximum KV key length in bytes.
pub const MAX_STORE_KEY_BYTES: usize = 128;
/// Maximum KV value length in bytes (64 KiB).
pub const MAX_STORE_VALUE_BYTES: usize = 64 * 1024;
/// Maximum combined KV store footprint in bytes (512 KiB).
pub const MAX_STORE_TOTAL_BYTES: usize = 512 * 1024;

/// Maximum local notice body length in bytes.
pub const MAX_NOTICE_BYTES: usize = 4 * 1024;
/// Maximum identifier length for UI items and theme tokens.
pub const MAX_ID_BYTES: usize = 128;
/// Maximum text length for narrator utterances and toast fields.
pub const MAX_TEXT_BYTES: usize = 2 * 1024;

/// Builds the Wasmtime [`StoreLimits`] applied to every plugin store.
pub fn build_store_limits() -> StoreLimits {
   StoreLimitsBuilder::new()
      .memory_size(MAX_MEMORY_BYTES)
      .memories(MAX_MEMORIES)
      .tables(MAX_TABLES)
      .table_elements(MAX_TABLE_ELEMENTS)
      .instances(MAX_INSTANCES)
      .trap_on_grow_failure(true)
      .build()
}

/// Exact integer token-bucket rate limiter driven by host-supplied millisecond
/// timestamps.
#[derive(Clone, Debug)]
pub struct TokenBucket {
   capacity:    u32,
   window_ms:   u64,
   max_balance: u64,
   balance:     u64,
   last_ms:     Option<u64>,
}

impl TokenBucket {
   /// Creates a full bucket allowing up to `capacity` events per `window_ms`.
   pub fn new(capacity: u32, window_ms: u64) -> Self {
      let cap = capacity.max(1);
      let win = window_ms.max(1);
      let max_balance = u64::from(cap).saturating_mul(win);
      Self {
         capacity: cap,
         window_ms: win,
         max_balance,
         balance: max_balance,
         last_ms: None,
      }
   }

   /// Consumes one token if available at `now_ms`, returning `false` when
   /// rate-limited.
   pub fn try_acquire(&mut self, now_ms: u64) -> bool {
      if let Some(prev) = self.last_ms {
         if now_ms > prev {
            let elapsed = now_ms - prev;
            let refill = elapsed.saturating_mul(u64::from(self.capacity));
            self.balance = self.balance.saturating_add(refill).min(self.max_balance);
            self.last_ms = Some(now_ms);
         }
      } else {
         self.last_ms = Some(now_ms);
      }

      if self.balance >= self.window_ms {
         self.balance -= self.window_ms;
         true
      } else {
         false
      }
   }
}

/// Truncates `text` to at most `max_bytes` without splitting a UTF-8 scalar
/// value.
pub fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
   if text.len() <= max_bytes {
      return text;
   }
   let mut end = max_bytes;
   while end > 0 && !text.is_char_boundary(end) {
      end -= 1;
   }
   &text[..end]
}
