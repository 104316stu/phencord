use super::*;

#[test]
fn tells_what_is_set() {
   assert_eq!(state("300", "4"), State {
      seconds:  300,
      shortcut: 4,
   });
}

#[test]
fn unknown_values_become_the_usual_ones() {
   assert_eq!(state("", "x"), State {
      seconds:  120,
      shortcut: 0,
   });
}

#[test]
fn the_snapshot_has_the_names_the_host_reads() {
   assert_eq!(
      serde_json::to_string(&state("60", "1")).unwrap(),
      r#"{"seconds":60,"shortcut":1}"#
   );
}
