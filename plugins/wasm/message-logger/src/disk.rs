//! A log in the local storage of a plugin that outlives a restart. Also used by
//! `keepDeleted`.
//!
//! One line per message, in blocks of a few KiB: only the block that changed is
//! written, and reading them one by one stays within the time a call may take.
//! The host writes the file on a thread of its own.

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashMap,
};

use phencord_sdk::StoreHandle;

/// Blocks have the names `log.0` to `log.95`, used in turn.
const SLOTS: u32 = 96;
/// A block that is this long gets no more lines. With one more of at most 48
/// KiB it stays below the 64 KiB a value may have.
const BLOCK_BYTES: usize = 8 * 1024;
/// The host allows a plugin 512 KiB, and twice that for the file.
pub const MAX_LOG_BYTES: usize = 440 * 1024;
/// Blocks written by one call.
const WRITES_PER_CALL: usize = 4;
/// So long a trace of a line stays, in seconds.
const TRACE_SECS: u64 = 7 * 24 * 3_600;

/// What is kept over a restart.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
   /// Unix time in seconds; older lines are dropped.
   pub oldest:    u64,
   pub max_lines: usize,
   /// What to keep of an older line for a while.
   pub trace:     Option<fn(&str) -> Option<String>>,
}

impl Limits {
   pub fn new(now: u64, hours: f64, max_lines: f64) -> Self {
      Self {
         oldest:    now.saturating_sub((hours * 3_600.0) as u64),
         max_lines: max_lines as usize,
         trace:     None,
      }
   }

   /// The text of a line logged at `logged`, or what is left of it.
   fn apply(self, logged: u64, text: &str) -> Option<String> {
      if logged >= self.oldest {
         return Some(text.to_owned());
      }
      let trace = self.trace.filter(|_| logged + TRACE_SECS >= self.oldest)?;
      trace(text)
   }
}

#[derive(Debug)]
struct Line {
   /// Unix time in seconds.
   logged: u64,
   text:   String,
   /// None until all of the log was read.
   block:  Option<u32>,
}

impl Line {
   /// Upper limit of what it takes in a block: id, time, text.
   fn bytes(&self) -> usize {
      self.text.len() + 42
   }
}

#[derive(Debug, Default)]
struct Block {
   ids:   Vec<u64>,
   bytes: usize,
   dirty: bool,
}

#[derive(Debug, Default)]
pub struct DiskLog {
   lines:  HashMap<u64, Line>,
   /// By number; the slot is the number modulo [`SLOTS`].
   blocks: BTreeMap<u32, Block>,
   /// Slots that hold nothing any more.
   free:   BTreeSet<u32>,
   bytes:  usize,
   /// Slots read so far.
   read:   u32,
   ready:  bool,
}

fn key(slot: u32) -> String {
   format!("log.{slot}")
}

impl DiskLog {
   /// Whether all of it was read.
   pub fn is_ready(&self) -> bool {
      self.ready
   }

   pub fn get(&self, id: u64) -> Option<&str> {
      self.lines.get(&id).map(|line| line.text.as_str())
   }

   #[allow(dead_code, reason = "keepDeleted does without")]
   pub fn ids(&self) -> impl Iterator<Item = u64> + '_ {
      self.lines.keys().copied()
   }

   /// Reads blocks until `bytes` are read or nothing is left, and returns the
   /// messages in them. The last call drops what is too much.
   pub fn read(&mut self, store: &mut StoreHandle<'_>, bytes: usize, limits: Limits) -> Vec<u64> {
      let mut found = Vec::new();
      let mut done = 0;
      while done < bytes && self.read < SLOTS {
         let slot = self.read;
         self.read += 1;
         if let Ok(Some(text)) = store.get(&key(slot)) {
            done += text.len();
            self.take_block(slot, &text, limits, &mut found);
         }
      }
      if self.read == SLOTS && !self.ready {
         self.ready = true;
         self.settle(limits.max_lines);
      }
      found
   }

   fn take_block(&mut self, slot: u32, text: &str, limits: Limits, found: &mut Vec<u64>) {
      let mut lines = text.split('\n');
      let number = lines.next().and_then(|n| n.parse::<u32>().ok());
      let Some(number) = number.filter(|n| n % SLOTS == slot) else {
         self.free.insert(slot);
         return;
      };
      let mut block = Block::default();
      for line in lines {
         let mut parts = line.splitn(3, '\t');
         let mut number_in = || parts.next().and_then(|p| p.parse::<u64>().ok());
         let (Some(id), Some(logged)) = (number_in(), number_in()) else {
            continue;
         };
         let text = parts.next().unwrap_or_default();
         let Some(kept) = limits.apply(logged, text) else {
            block.dirty = true;
            continue;
         };
         block.dirty |= kept != text;
         // The newer one of two counts.
         if let Some(known) = self.lines.get_mut(&id) {
            known.logged = known.logged.min(logged);
            if known.block.is_none_or(|b| b > number) {
               block.dirty = true;
               continue;
            }
            self.take_out(id);
         }
         let line = Line {
            logged,
            text: kept,
            block: Some(number),
         };
         found.push(id);
         block.ids.push(id);
         block.bytes += line.bytes();
         self.bytes += line.bytes();
         self.lines.insert(id, line);
      }
      self.blocks.insert(number, block);
   }

   /// Gives the lines from before all was read a place, and drops the oldest
   /// ones above the limit.
   fn settle(&mut self, max_lines: usize) {
      let early: Vec<u64> = self
         .lines
         .iter()
         .filter(|(_, line)| line.block.is_none())
         .map(|(&id, _)| id)
         .collect();
      for id in early {
         self.place(id);
      }
      let mut extra = self.lines.len().saturating_sub(max_lines);
      while extra > 0 {
         let Some(mut first) = self.blocks.first_entry() else {
            return;
         };
         let block = first.get_mut();
         let count = extra.min(block.ids.len());
         for id in block.ids.drain(..count) {
            let bytes = self.lines.remove(&id).map_or(0, |line| line.bytes());
            block.bytes = block.bytes.saturating_sub(bytes);
            self.bytes = self.bytes.saturating_sub(bytes);
         }
         block.dirty = true;
         extra -= count;
         if block.ids.is_empty() {
            let (number, _) = first.remove_entry();
            self.free_slot(number);
         }
      }
      self.shrink();
   }

   /// Saves a message; the time it was first logged stays.
   pub fn put(&mut self, id: u64, now: u64, text: String) {
      let logged = self.lines.get(&id).map_or(now, |line| line.logged);
      self.take_out(id);
      self.lines.insert(id, Line {
         logged,
         text,
         block: None,
      });
      if self.ready {
         self.place(id);
         self.shrink();
      }
   }

   /// Takes a line out of its block.
   fn take_out(&mut self, id: u64) {
      let Some(line) = self.lines.get_mut(&id) else {
         return;
      };
      let bytes = line.bytes();
      let Some(number) = line.block.take() else {
         return;
      };
      if let Some(block) = self.blocks.get_mut(&number) {
         block.ids.retain(|&i| i != id);
         block.bytes = block.bytes.saturating_sub(bytes);
         block.dirty = true;
         self.bytes = self.bytes.saturating_sub(bytes);
      }
   }

   /// Puts a line into the newest block.
   fn place(&mut self, id: u64) {
      let Some(line) = self.lines.get_mut(&id) else {
         return;
      };
      let bytes = line.bytes();
      let last = self.blocks.last_key_value().map(|(&n, b)| (n, b.bytes));
      let number = match last {
         Some((number, used)) if used < BLOCK_BYTES => number,
         Some((number, _)) => number + 1,
         None => 0,
      };
      line.block = Some(number);
      self.free.remove(&(number % SLOTS));
      let block = self.blocks.entry(number).or_default();
      block.ids.push(id);
      block.bytes += bytes;
      block.dirty = true;
      self.bytes += bytes;
   }

   /// Drops the oldest blocks while there is too much.
   fn shrink(&mut self) {
      while let (Some((&first, _)), Some((&last, _))) =
         (self.blocks.first_key_value(), self.blocks.last_key_value())
      {
         if self.blocks.len() == 1 || (self.bytes <= MAX_LOG_BYTES && last - first < SLOTS) {
            return;
         }
         if let Some(block) = self.blocks.remove(&first) {
            for id in &block.ids {
               self.lines.remove(id);
            }
            self.bytes = self.bytes.saturating_sub(block.bytes);
            self.free_slot(first);
         }
      }
   }

   fn free_slot(&mut self, number: u32) {
      let slot = number % SLOTS;
      if !self.blocks.keys().any(|n| n % SLOTS == slot) {
         self.free.insert(slot);
      }
   }

   /// Writes some of what changed. False if more is left: the host takes only
   /// so many changes in a while.
   pub fn write(&mut self, store: &mut StoreHandle<'_>) -> bool {
      if !self.ready {
         return false;
      }
      let empty: Vec<u32> = self
         .blocks
         .iter()
         .filter(|(_, block)| block.ids.is_empty())
         .map(|(&number, _)| number)
         .collect();
      for number in empty {
         self.blocks.remove(&number);
         self.free_slot(number);
      }
      let mut writes = 0;
      while let Some(&slot) = self.free.first() {
         if writes == WRITES_PER_CALL || store.remove(&key(slot)).is_err() {
            return false;
         }
         self.free.remove(&slot);
         writes += 1;
      }
      // The newest first: it has what just happened.
      for (&number, block) in self.blocks.iter_mut().rev().filter(|(_, b)| b.dirty) {
         let mut text = String::with_capacity(block.bytes + 16);
         text.push_str(&number.to_string());
         for id in &block.ids {
            if let Some(line) = self.lines.get(id) {
               text.push_str(&format!("\n{id}\t{}\t{}", line.logged, line.text));
            }
         }
         if writes == WRITES_PER_CALL || store.set(&key(number % SLOTS), &text).is_err() {
            return false;
         }
         block.dirty = false;
         writes += 1;
      }
      true
   }
}

/// Appends `field` to a line of a log, whatever characters it has.
#[allow(dead_code, reason = "keepDeleted does without")]
pub fn push_field(line: &mut String, field: &str) {
   if !line.is_empty() {
      line.push('\t');
   }
   let mut rest = field;
   while let Some(at) = rest.find(|c: char| c == '\\' || c.is_ascii_control()) {
      line.push_str(&rest[..at]);
      match rest.as_bytes()[at] {
         b'\\' => line.push_str("\\\\"),
         b'\n' => line.push_str("\\n"),
         b'\t' => line.push_str("\\t"),
         _ => {},
      }
      rest = &rest[at + 1..];
   }
   line.push_str(rest);
}

/// What [`push_field`] was given, without control characters.
pub fn field_text(field: &str) -> String {
   let mut out = String::with_capacity(field.len());
   let mut rest = field;
   while let Some(at) = rest.find('\\') {
      out.push_str(&rest[..at]);
      match rest.as_bytes().get(at + 1) {
         Some(b'n') => out.push('\n'),
         Some(b't') => out.push('\t'),
         Some(b'\\') => out.push('\\'),
         _ => {},
      }
      rest = rest.get(at + 2..).unwrap_or_default();
   }
   out.push_str(rest);
   out
}
