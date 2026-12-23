//! What is listed, worked out when something changes and not for every frame.

use std::{
   collections::{
      HashMap,
      HashSet,
      hash_map::DefaultHasher,
   },
   hash::{
      Hash,
      Hasher,
   },
   sync::Arc,
};

use super::{
   List,
   PAGE,
   diff::Line,
   markdown::{
      self,
      TextLine,
   },
   model::{
      Change,
      Row,
      Tab,
   },
};

/// Rows added at once while scrolling; few, so that it goes unnoticed.
const STEP: usize = 15;
/// Rows that are kept ready below the place scrolled to.
const AHEAD: f32 = 25.0;
/// Least height of a row.
const ROW_PX: f32 = 56.0;
/// About what a step of the wheel scrolls: rather too much downwards and too
/// little upwards, so that rows come too early and not too late.
const DOWN_PX: f32 = 150.0;
const UP_PX: f32 = 40.0;
/// Lines of a bio that fit into its collapsed card.
const BIO_LINES: usize = 6;
/// Letters that fit into a line of a card in a window of usual width.
const BIO_CHARS: usize = 56;

/// What is worked out once for a row.
pub(super) struct Info {
   /// What the search looks through, in lower case.
   text:           String,
   pub(super) bio: Option<BioInfo>,
}

pub(super) struct BioInfo {
   /// Stands for the row, also after others were added.
   pub(super) key:  u64,
   /// Whether it is likely higher than a collapsed card.
   pub(super) long: bool,
   /// Both sides, as they are copied.
   pub(super) text: [String; 2],
}

/// How the bios are shown that were clicked on, by [`BioInfo::key`].
#[derive(Clone, Default)]
pub(super) struct Bios {
   pub(super) open:      HashSet<u64>,
   pub(super) formatted: HashMap<u64, Arc<[Vec<TextLine>; 2]>>,
}

/// Where the list is scrolled to, as far as the wheel tells.
#[derive(Clone, Debug, Default)]
pub(super) struct Scroll {
   px:              f32,
   /// Discord keeps the place by the ID of the list: another one starts at the
   /// top.
   pub(super) view: usize,
}

impl Scroll {
   /// Discord forgot the place, as the page was not drawn.
   pub(super) fn forget(&mut self) {
      self.px = 0.0;
   }

   fn back_to_top(&mut self) {
      if self.px > 0.0 {
         self.view = self.view.wrapping_add(1);
         self.px = 0.0;
      }
   }
}

/// The text of one side of a bio.
fn bio_text(lines: &[Line]) -> String {
   let mut text = String::new();
   for (i, pieces) in lines.iter().enumerate() {
      if i > 0 {
         text.push('\n');
      }
      text.extend(pieces.iter().map(|piece| piece.text.as_str()));
   }
   text
}

/// About how many lines `text` takes in a card.
fn height(text: &str) -> usize {
   let width = |c: char| if c < '\u{1100}' { 1 } else { 2 };
   text
      .split('\n')
      .map(|line| {
         line
            .chars()
            .map(width)
            .sum::<usize>()
            .div_ceil(BIO_CHARS)
            .max(1)
      })
      .sum()
}

impl Info {
   pub(super) fn of(row: &Row) -> Self {
      let mut text = format!("{}\n{}", row.name, row.user);
      let mut add = |more: &str| {
         text.push('\n');
         text.push_str(more);
      };
      let mut bio = None;
      match &row.change {
         Change::Name(sides) => sides.iter().for_each(|side| add(side)),
         Change::Note(note) => add(note),
         Change::Bio(sides) => {
            let sides = sides.each_ref().map(|side| bio_text(side));
            sides.iter().for_each(|side| add(side));
            let mut hasher = DefaultHasher::new();
            (&row.user, &row.day, &row.time, &sides).hash(&mut hasher);
            bio = Some(BioInfo {
               key:  hasher.finish(),
               long: sides.iter().any(|side| height(side) > BIO_LINES),
               text: sides,
            });
         },
         _ => {},
      }
      Self {
         text: text.to_lowercase(),
         bio,
      }
   }
}

impl List {
   pub(super) fn set_rows(&mut self, rows: Vec<Row>, info: Vec<Info>) {
      self.rows = Arc::new(rows);
      self.info = Arc::new(info);
      // The page may be opened by other ways than its row, such as Back.
      self.shown = self.shown.max(PAGE);
      self.filter();
   }

   /// Shows everything of `user`, or of everyone, from the top.
   pub(super) fn start(&mut self, user: Option<String>) {
      self.user = user;
      self.tab = Tab::All;
      self.query.clear();
      self.changed_filter();
   }

   pub(super) fn set_tab(&mut self, tab: Tab) {
      self.tab = tab;
      self.changed_filter();
   }

   pub(super) fn search(&mut self, query: &str) {
      if self.query != query {
         query.clone_into(&mut self.query);
         self.changed_filter();
      }
   }

   fn changed_filter(&mut self) {
      self.large = None;
      self.shown = PAGE;
      self.scroll.back_to_top();
      self.filter();
   }

   fn filter(&mut self) {
      let query = self.query.trim().to_lowercase();
      let listed = self
         .rows
         .iter()
         .zip(self.info.iter())
         .enumerate()
         .filter(|(_, (row, info))| {
            row.is_in(self.tab)
               && self.user.as_ref().is_none_or(|user| *user == row.user)
               && info.text.contains(&query)
         })
         .map(|(i, _)| i)
         .collect();
      self.listed = Arc::new(listed);
   }

   /// The first `count` rows of what is listed.
   pub(super) fn listed(&self, count: usize) -> impl Iterator<Item = (&Row, &Info)> {
      self
         .listed
         .iter()
         .take(count)
         .filter_map(|i| self.rows.get(*i).zip(self.info.get(*i)))
   }

   /// Follows the wheel, `steps` downwards. Returns whether there are more rows
   /// to draw. At the end of the list, turning it further always adds some.
   pub(super) fn scrolled(&mut self, steps: f32) -> bool {
      let px = if steps > 0.0 { DOWN_PX } else { UP_PX };
      self.scroll.px = (self.scroll.px + steps * px).max(0.0);
      if steps <= 0.0
         || self.shown >= self.listed.len()
         || self.scroll.px / ROW_PX + AHEAD <= self.shown as f32
      {
         return false;
      }
      self.shown += STEP;
      true
   }

   pub(super) fn toggle_bio(&mut self, key: u64) {
      if !self.bios.open.remove(&key) {
         self.bios.open.insert(key);
      }
   }

   pub(super) fn toggle_bio_format(&mut self, key: u64) {
      if self.bios.formatted.remove(&key).is_some() {
         return;
      }
      let mut bios = self.info.iter().filter_map(|info| info.bio.as_ref());
      if let Some(bio) = bios.find(|bio| bio.key == key) {
         let sides = bio.text.each_ref().map(|side| markdown::lines(side));
         self.bios.formatted.insert(key, Arc::new(sides));
      }
   }
}

#[cfg(test)]
mod tests {
   use super::{
      super::model::{
         self,
         Avatars,
      },
      *,
   };

   fn list(events: &str) -> List {
      let events = serde_json::from_str(events).unwrap();
      let rows = model::rows(events, &Avatars::new(), true, |_| 0);
      let info = rows.iter().map(Info::of).collect();
      let mut list = List::default();
      list.start(None);
      list.set_rows(rows, info);
      list
   }

   /// Gives `list` the rows of `from`.
   fn put(list: &mut List, from: List) {
      let rows = Arc::into_inner(from.rows).unwrap();
      list.set_rows(rows, Arc::into_inner(from.info).unwrap());
   }

   const HASH: &str = "0123456789abcdef0123456789abcdef";

   fn names(list: &List) -> String {
      let names: Vec<&str> = list
         .listed(list.shown)
         .map(|(row, _)| row.name.as_str())
         .collect();
      names.join(" ")
   }

   fn mixed() -> List {
      list(&format!(
         r#"[{{"at":5,"u":"11","n":"Ann","k":"bio","b":"","a":"I like\nCÄTS a lot"}},
         {{"at":4,"u":"22","n":"Bob","k":"username","b":"oldbob","a":"bob"}},
         {{"at":3,"u":"33","n":"Cat","k":"avatar","b":"{HASH}","a":null}},
         {{"at":2,"u":"11","n":"Ann","k":"unfriended","a":"ann.x"}}]"#
      ))
   }

   #[test]
   fn new_rows_show_without_the_list_being_started() {
      let mut list = List::default();
      put(&mut list, many());
      assert_eq!(list.shown, PAGE);
   }

   #[test]
   fn searches_names_ids_and_texts_but_not_pictures() {
      let mut list = mixed();
      let mut found = |query: &str| {
         list.search(query);
         names(&list)
      };
      assert_eq!(found(""), "Ann Bob Cat Ann");
      assert_eq!(found(" cäts "), "Ann");
      assert_eq!(found("cat"), "Cat");
      assert_eq!(found("OLDB"), "Bob");
      assert_eq!(found("11"), "Ann Ann");
      assert_eq!(found("ann.x"), "Ann");
      assert_eq!(found("0123"), "");
   }

   #[test]
   fn the_search_works_together_with_tabs_and_new_rows() {
      let mut list = mixed();
      list.search("ann");
      list.shown = 500;
      list.set_tab(Tab::Bios);
      assert_eq!((names(&list).as_str(), list.shown), ("Ann", PAGE));
      list.shown = 500;
      list.search("ann");
      assert_eq!(list.shown, 500, "nothing changed");
      put(&mut list, mixed());
      assert_eq!((names(&list).as_str(), list.shown), ("Ann", 500));
      list.start(Some("22".to_owned()));
      assert_eq!((names(&list).as_str(), list.query.as_str()), ("Bob", ""));
   }

   fn many() -> List {
      let events: Vec<String> = (0..100)
         .map(|i| format!(r#"{{"at":{i},"u":"1","n":"a","k":"friendAdded"}}"#))
         .collect();
      list(&format!("[{}]", events.join(",")))
   }

   #[test]
   fn scrolling_down_adds_rows_until_all_are_there() {
      let mut list = many();
      assert!(!list.scrolled(1.0), "far from the end");
      assert!(!list.scrolled(-1.0));
      while list.shown < 100 {
         let before = list.shown;
         let steps = (0..100).take_while(|_| !list.scrolled(1.0)).count();
         // The wheel cannot reach the end of the rows before more come.
         assert!(steps < 15 && list.shown == before + STEP);
      }
      assert!(!list.scrolled(50.0));
   }

   #[test]
   fn another_filter_starts_at_the_top() {
      let mut list = many();
      list.search("a");
      assert_eq!(list.scroll.view, 0, "was at the top");
      list.scrolled(30.0);
      list.set_tab(Tab::Friends);
      assert_eq!((list.scroll.view, list.shown), (1, PAGE));
      list.scrolled(1.0);
      assert_eq!(list.shown, PAGE);
   }

   #[test]
   fn bios_keep_their_state_when_rows_are_added() {
      let bio = |at: u32, text: &str| {
         format!(r#"{{"at":{at},"u":"1","n":"a","k":"bio","b":"","a":"{text}"}}"#)
      };
      let mut old = list(&format!("[{}]", bio(1, "**x**")));
      let key = |list: &List, i: usize| list.info[i].bio.as_ref().unwrap().key;
      let first = key(&old, 0);
      old.toggle_bio(first);
      old.toggle_bio_format(first);
      assert!(old.bios.formatted[&first][1][0].spans[0].bold);
      let new = list(&format!("[{},{}]", bio(1, "**x**"), bio(2, "y")));
      put(&mut old, new);
      assert_eq!(key(&old, 1), first);
      assert_ne!(key(&old, 0), first);
      assert!(old.bios.open.contains(&first));
      old.toggle_bio(first);
      old.toggle_bio_format(first);
      assert!(old.bios.open.is_empty() && old.bios.formatted.is_empty());
      old.toggle_bio_format(7);
      assert!(old.bios.formatted.is_empty(), "no such bio");
   }

   #[test]
   fn estimates_the_height_of_bios() {
      assert_eq!(height(""), 1);
      assert_eq!(height("a\n\nb"), 3);
      assert_eq!(height(&"a".repeat(BIO_CHARS + 1)), 2);
      assert_eq!(height(&"猫".repeat(BIO_CHARS)), 2);
   }
}
