//! Tests of `message_page`.

#![forbid(unsafe_code)]

use super::*;

const CHANNEL: u64 = 900;
/// A block of the log as `keepDeleted` writes it; its own tests make sure that
/// this is what it writes.
const LOG: &str = include_str!("../../../../plugins/wasm/keep-deleted/testdata/log.txt");

fn real(id: u64) -> String {
   format!(
      r#"{{"id":"{id}","channel_id":"{CHANNEL}","author":{{"id":"7","username":"now","new":[1, 2]}},"content":"r{id}"}}"#
   )
}

fn page(part: Part, limit: usize) -> Page {
   Page {
      channel: CHANNEL,
      part,
      limit,
   }
}

fn body(ids: &[u64]) -> String {
   let all: Vec<String> = ids.iter().map(|&id| real(id)).collect();
   format!("[{}]", all.join(","))
}

fn lost(ids: &[u64]) -> Vec<Line> {
   let entries = BTreeMap::from([(
      "log.0".to_owned(),
      ids.iter().fold("0".to_owned(), |block, id| {
         format!("{block}\n{id}\t50\t{CHANNEL}\tR*\t{{\"author\":{{\"id\":\"8\",\"username\":\"u\"}},\"content\":\"l{id}\"}}")
      }),
   )]);
   lines_of(&entries, CHANNEL, 0)
}

/// The ids of the merged page, and whether each was added.
fn merged(real: &[u64], page: Page, added: &[u64]) -> Option<Vec<(u64, bool)>> {
   let merged = merge(&body(real), page, &lost(added)).unwrap();
   if merged.added.is_empty() {
      assert!(merged.body.is_empty());
      return None;
   }
   let all: Vec<Value> = serde_json::from_str(&merged.body).unwrap();
   let marked = |m: &Value| m.get("phencord_deleted").is_some();
   assert_eq!(all.iter().filter(|m| marked(m)).count(), merged.added.len());
   Some(
      all.iter()
         .map(|m| (m["id"].as_str().unwrap().parse().unwrap(), marked(m)))
         .collect(),
   )
}

fn added(real: &[u64], page: Page, lost: &[u64]) -> Vec<u64> {
   let all = merged(real, page, lost).unwrap_or_default();
   assert!(all.is_sorted_by(|a, b| a.0 > b.0), "newest first");
   all.into_iter()
      .filter(|&(_, is_added)| is_added)
      .map(|(id, _)| id)
      .collect()
}

#[test]
fn messages_go_only_into_the_page_they_belong_to() {
   let all = [5, 15, 25, 35, 45];
   let full = [40, 30, 20];
   let latest = |limit| page(Part::Latest, limit);
   assert_eq!(added(&full, latest(3), &all), [45, 35, 25]);
   assert_eq!(added(&full, latest(50), &all), [45, 35, 25, 15, 5]);
   let before = |limit| page(Part::Before(42), limit);
   assert_eq!(added(&full, before(3), &all), [35, 25]);
   assert_eq!(added(&full, before(50), &all), [35, 25, 15, 5]);
   let after = |limit| page(Part::After(10), limit);
   assert_eq!(added(&full, after(3), &all), [35, 25, 15]);
   assert_eq!(added(&full, after(50), &all), [45, 35, 25, 15]);
   assert_eq!(added(&full, page(Part::Around, 50), &all), [35, 25]);
   // A page without messages is the end of the channel.
   assert_eq!(added(&[], latest(50), &all), [45, 35, 25, 15, 5]);
   assert_eq!(added(&[], before(50), &all), [35, 25, 15, 5]);
   assert_eq!(added(&[], after(50), &all), [45, 35, 25, 15]);
   assert!(added(&[], page(Part::Around, 50), &all).is_empty());
}

#[test]
fn the_end_of_a_channel_stays_the_end() {
   let many: Vec<u64> = (100..400).collect();
   for (ids, limit) in [(vec![], 50), (vec![90], 50), (vec![500, 90], 3)] {
      let all = merged(&ids, page(Part::Latest, limit), &many).map_or(ids.len(), |a| a.len());
      assert_eq!(all, limit - 1, "looks shorter than asked for");
   }
   assert_eq!(merged(&[90], page(Part::Latest, 2), &many), None, "no room");
   assert_eq!(
      added(&[500, 90], page(Part::Latest, 2), &many).len(),
      MAX_ADDED
   );
}

#[test]
fn nothing_comes_twice_and_real_messages_stay_as_they_are() {
   let merged = merge(
      &body(&[30, 20]),
      page(Part::Latest, 50),
      &lost(&[20, 25, 30]),
   )
   .unwrap();
   assert_eq!(merged.added.len(), 1);
   assert!(merged.body.starts_with(&format!("[{},", real(30))));
   assert!(merged.body.ends_with(&format!(",{}]", real(20))));
}

#[test]
fn unexpected_pages_are_left_alone() {
   let lines = lost(&[25]);
   let merge = |body: &str| merge(body, page(Part::Latest, 50), &lines).is_some();
   assert!(merge(&body(&[30, 20])));
   for other in [
      "",
      "{}",
      "null",
      "[1]",
      r#"{"message":"Missing Access","code":50001}"#,
      r#"[{"id":"30"}]"#,
      &body(&[20, 30]),
      &body(&[30, 30]),
      &body(&[30]).replace("900", "901"),
      &body(&[30, 20])[1..],
      &format!("{}x", body(&[30])),
   ] {
      assert!(!merge(other), "{other}");
   }
}

#[test]
fn authors_look_as_they_do_now() {
   let mut lines = lost(&[25]);
   lines[0].rest = r#"{"author":{"id":"7","username":"then"},"content":"x"}"#.to_owned();
   let all = merge(&body(&[30]), page(Part::Latest, 50), &lines).unwrap();
   let all: Vec<Value> = serde_json::from_str(&all.body).unwrap();
   assert_eq!(all[1]["author"], all[0]["author"]);
   lines[0].rest = r#"{"author":{"id":"7","username":"then"},"webhook_id":"7"}"#.to_owned();
   let all = merge(&body(&[30]), page(Part::Latest, 50), &lines).unwrap();
   let all: Vec<Value> = serde_json::from_str(&all.body).unwrap();
   assert_eq!(all[1]["author"]["username"], "then", "a webhook");
}

#[test]
fn who_is_only_known_by_name_is_looked_for() {
   let line = |id: u64, look: &str, rest: &str| format!("{id}\t50\t{CHANNEL}\t{look}\t{rest}");
   let json = |id: &str, name: &str, nick: &str| {
      let author = serde_json::json!({ "id": id, "username": name, "avatar": "pic" });
      serde_json::json!({ "author": author, "nick": nick, "content": "x" }).to_string()
   };
   let block = [
      "0".to_owned(),
      line(10, "R", "now\t\tin the page"),
      line(11, "R", "Nick\t[a.png]\tin the log"),
      line(12, "R", "two\t\tsomebody"),
      line(13, "R+", "gone\t\t0\t\tsomebody"),
      line(14, "R", "gone\t\tthe same"),
      line(15, "R", "\t\tnobody"),
      line(20, "R*", &json("8", "u", "Nick")),
      line(21, "R*", &json("9", "two", "")),
      line(22, "R*", &json("8", "two", "")),
   ]
   .join("\n");
   let entries = BTreeMap::from([("log.0".to_owned(), block)]);
   let lines = lines_of(&entries, CHANNEL, 0);
   let all = merge(&body(&[30]), page(Part::Latest, 50), &lines).unwrap();
   let all: Vec<Value> = serde_json::from_str(&all.body).unwrap();
   let author = |id: u64| {
      let id = id.to_string();
      let message = all.iter().find(|m| m["id"] == *id)?;
      Some(message["author"].clone())
   };
   assert_eq!(author(10), author(30), "as in the page");
   let nick = author(11).unwrap();
   assert_eq!((&nick["id"], &nick["avatar"]), (&"8".into(), &"pic".into()));
   assert_eq!(author(12).unwrap()["id"], stand_in("two").to_string());
   assert_eq!(author(13), author(14));
   assert_eq!(author(14).unwrap()["id"], stand_in("gone").to_string());
   assert!(author(15).is_none());
   assert!((1..1 << 40).contains(&stand_in("")));
}

#[test]
fn text_of_others_stays_text() {
   let evil = r#""}],"x\u0000":[{"id":"1"#;
   let mut lines = lost(&[25]);
   lines[0].rest = serde_json::json!({
      "author": { "id": "8", "username": evil },
      "content": evil,
      "id": "31",
      "channel_id": "1",
      "phencord_deleted": "G",
   })
   .to_string();
   let all = merge(&body(&[30]), page(Part::Latest, 50), &lines).unwrap();
   let all: Vec<Value> = serde_json::from_str(&all.body).unwrap();
   assert_eq!(all.len(), 2);
   assert_eq!(all[1]["content"], evil);
   assert_eq!(all[1]["author"]["username"], evil);
   assert_eq!(
      (&all[1]["id"], &all[1]["channel_id"]),
      (&"25".into(), &"900".into())
   );
   assert_eq!(all[1]["phencord_deleted"], "R");
   for broken in ["", "{", "[]", r#"{"content":"no author"}"#] {
      lines[0].rest = broken.to_owned();
      let all = merge(&body(&[30]), page(Part::Latest, 50), &lines).unwrap();
      assert!(all.added.is_empty(), "{broken}");
   }
}

#[test]
fn the_log_is_read_as_the_plugin_writes_it() {
   let entries = |blocks: &[&str]| -> BTreeMap<String, String> {
      let blocks = blocks.iter().enumerate();
      blocks
         .map(|(n, block)| (format!("log.{n}"), (*block).to_owned()))
         .collect()
   };
   let lines = lines_of(&entries(&[LOG]), CHANNEL, 0);
   assert_eq!(lines.len(), 1);
   let all = merge("[]", page(Part::Latest, 50), &lines).unwrap();
   let all: Vec<Value> = serde_json::from_str(&all.body).unwrap();
   assert_eq!(all[0]["content"], "a \"b\"\n\\ <@8>");
   assert_eq!(all[0]["type"], 19);
   assert_eq!(all[0]["author"]["discriminator"], "0");
   assert_eq!(all[0]["author"]["global_name"], "U");
   assert_eq!(all[0]["mentions"][0]["username"], "x");
   assert_eq!(all[0]["attachments"][0]["filename"], "a.png");
   assert_eq!(all[0]["message_reference"]["message_id"], "5");
   assert_eq!(all[0]["embeds"], serde_json::json!([]));
   assert_eq!(all[0]["timestamp"], "2026-12-24T14:00:00.000000+00:00");
   assert_eq!(all[0]["phencord_deleted"], "R");

   let old = "1\n10\t50\t900\tR\tn\tf\ttext\n11\t50\t900\tP+\tn\\tm\ta.png\t8\thash\ta\\nb\\\\\n12\t9\t900\tR*\t{}\n13\t50\t901\tR*\t{}\nx";
   let lines = lines_of(&entries(&["0", old]), CHANNEL, 10);
   assert_eq!(lines.len(), 2, "not when too old");
   let all = merge("[]", page(Part::Latest, 50), &lines).unwrap();
   let all: Vec<Value> = serde_json::from_str(&all.body).unwrap();
   assert_eq!(all[1]["content"], "text\nf");
   assert_eq!(all[1]["author"]["global_name"], "n");
   assert_eq!(all[1]["author"]["id"], stand_in("n").to_string());
   assert_eq!(all[0]["content"], "a\nb\\\na.png");
   assert_eq!(all[0]["author"]["username"], "n\tm");
   assert_eq!(all[0]["author"]["avatar"], "hash");
   assert_eq!(all[0]["phencord_deleted"], "P");

   // Cleared later: the block with the higher number counts.
   let cleared = entries(&["96\n11\t50\t900\tG", old]);
   let lines = lines_of(&cleared, CHANNEL, 10);
   assert_eq!(lines.len(), 1, "the other one is still there");
   let left = merge("[]", page(Part::Latest, 50), &lines).unwrap();
   assert!(left.body.contains("text\\nf"), "{}", left.body);
   assert!(is_cleared(&cleared, 11));
   assert!(!is_cleared(&cleared, 1) && !is_cleared(&cleared, 10));
   assert!(!is_cleared(&entries(&["0\n11\t50\t900\tG", old]), 11));
}

#[test]
fn times_are_written_as_by_the_server() {
   let at = |ms: u64| timestamp((ms - DISCORD_EPOCH_MS) << 22);
   assert_eq!(at(1_582_979_696_789), "2020-02-29T12:34:56.789000+00:00");
   assert_eq!(at(1_798_761_599_999), "2026-12-31T23:59:59.999000+00:00");
   assert_eq!(timestamp(0), "2015-01-01T00:00:00.000000+00:00");
}
