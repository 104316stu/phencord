//! JSON objects and lists the way Discord's events nest them.

#![forbid(unsafe_code)]

use std::mem;

use serde_json::{
   Map,
   Value,
};

pub(super) type Object = Map<String, Value>;

pub(super) fn object(value: Value) -> Object {
   match value {
      Value::Object(object) => object,
      _ => Object::new(),
   }
}

pub(super) fn items(value: Value) -> Vec<Value> {
   match value {
      Value::Array(items) => items,
      _ => Vec::new(),
   }
}

pub(super) fn take_list(object: &mut Object, key: &str) -> Vec<Value> {
   object.remove(key).map(items).unwrap_or_default()
}

/// The list under `key`, a new one if there is none.
pub(super) fn list<'a>(object: &'a mut Object, key: &str) -> &'a mut Vec<Value> {
   let value = object
      .entry(key)
      .or_insert_with(|| Value::Array(Vec::new()));
   if !value.is_array() {
      *value = Value::Array(Vec::new());
   }
   match value {
      Value::Array(items) => items,
      _ => unreachable!("made a list above"),
   }
}

pub(super) fn id<'a>(object: &'a Object, key: &str) -> Option<&'a str> {
   object.get(key)?.as_str()
}

pub(super) fn user_id_of(object: &Object) -> Option<&str> {
   id(object, "user_id").or_else(|| object.get("user")?.get("id")?.as_str())
}

/// Turns the `user` of an event into the `user_id` of the lists.
pub(super) fn name_user_by_id(object: &mut Object) {
   if let Some(user) = user_id_of(object).map(str::to_owned) {
      object.remove("user");
      object.insert("user_id".into(), user.into());
   }
}

pub(super) fn find(items: &[Value], key: &str, id: &str) -> Option<usize> {
   items
      .iter()
      .position(|item| item.get(key).and_then(Value::as_str) == Some(id))
}

/// Writes `changed` over the item with the same `key`, or adds it.
pub(super) fn update(items: &mut Vec<Value>, key: &str, changed: Object) {
   let Some(id) = id(&changed, key) else {
      return;
   };
   match find(items, key, id) {
      Some(at) => {
         let mut item = object(mem::take(&mut items[at]));
         item.extend(changed);
         items[at] = item.into();
      },
      None => items.push(changed.into()),
   }
}

/// Writes `person` over what `people` says about them. Adds nobody.
pub(super) fn renew(people: Option<&mut Value>, person: &Object) {
   let (Some(Value::Array(people)), Some(id)) = (people, id(person, "id")) else {
      return;
   };
   if let Some(Value::Object(known)) = find(people, "id", id).map(|at| &mut people[at]) {
      known.extend(person.clone());
   }
}

/// Removes the item whose `key` is the `id_key` of `data`.
pub(super) fn remove(items: &mut Vec<Value>, key: &str, data: &Object, id_key: &str) {
   if let Some(at) = id(data, id_key).and_then(|id| find(items, key, id)) {
      items.remove(at);
   }
}
