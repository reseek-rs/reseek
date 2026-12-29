//! Runtime overrides: values set through the application while it runs, on top of every other
//! layer. They are kept in memory only, so they end with the process.
//!
//! Each override remembers the value the layers below it had when it was set. When that value
//! changes, because a file was edited, the override is dropped: a new declaration wins over an
//! older runtime change. A user-keyed map's override is not dropped whole: the entries it adds,
//! changes or deletes stay over the files, and a key of an entry gives way on its own when the
//! files change it too, and an order's override keeps its order while the files only add or
//! remove names.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

use crate::describe::Kind;
use crate::schema::{Field, Schema};
use crate::source::Source;
use crate::{Key, tree};

/// One runtime override.
#[derive(Clone, Debug, PartialEq)]
pub struct Override {
  /// the value in effect while the override lasts
  pub value: Value,
  /// the value the layers below had when the override was set, null for none
  pub declared: Value,
  /// who set it, as the application names them
  pub set_by: String,
  /// when it was set
  pub set_at: DateTime<Utc>,
}

/// The overrides of `items` that still apply over `declared`, the configuration below the
/// runtime layer, each as [`rebased`] over it, and the keys of those that no longer do, each
/// with the reason.
pub(crate) fn pruned(
  items: &BTreeMap<Key, Override>,
  schema: &Schema,
  declared: &Value,
  sources: &BTreeMap<Key, Source>,
) -> (BTreeMap<Key, Override>, Vec<(Key, String)>) {
  let mut kept = BTreeMap::new();
  let mut dropped = Vec::new();
  for (key, o) in items {
    let current = tree::get(declared, key).unwrap_or(&Value::Null);
    let outcome = if let Some(by) = sources.get(key).and_then(Source::fixed_by) {
      Err(format!("set by {by}"))
    } else {
      let field = schema
        .field(key)
        .expect("an override in effect is of a key the schema has");
      rebased(field, o, current, &mut dropped)
    };
    match outcome {
      Ok(o) => {
        kept.insert(key.clone(), o);
      }
      Err(reason) => dropped.push((key.clone(), reason)),
    }
  }
  (kept, dropped)
}

/// `items` without what the configuration refuses, by the keys of `refused`, with the keys
/// given up: an override of a refused key goes whole, while one of a user-keyed map gives up
/// each entry it changes that is refused as `map.name`, which goes back to the value it was set
/// over, and goes once it changes nothing else.
pub(crate) fn without_refused(
  schema: &Schema,
  items: &BTreeMap<Key, Override>,
  refused: &BTreeSet<&str>,
) -> (BTreeMap<Key, Override>, Vec<Key>) {
  let mut kept = BTreeMap::new();
  let mut dropped = Vec::new();
  for (key, o) in items {
    if refused.contains(key.as_str()) {
      dropped.push(key.clone());
      continue;
    }
    let mut o = o.clone();
    if schema.field(key).is_some_and(|f| f.kind == Kind::Map)
      && let Value::Object(entries) = &mut o.value
    {
      let entry = |side: &Value, name: &str| side.get(name).cloned().unwrap_or(Value::Null);
      let given_up: Vec<String> = entries
        .iter()
        .filter(|(name, value)| {
          refused.contains(format!("{key}.{name}").as_str())
            && !same(value, &entry(&o.declared, name))
        })
        .map(|(name, _)| name.clone())
        .collect();
      for name in given_up {
        match entry(&o.declared, &name) {
          Value::Null => entries.remove(&name),
          declared => entries.insert(name.clone(), declared),
        };
        dropped.push(format!("{key}.{name}"));
      }
      if same(&o.value, &o.declared) {
        continue;
      }
    }
    kept.insert(key.clone(), o);
  }
  (kept, dropped)
}

/// Why an override, or a key of a map entry it changes, gives way to the files.
const MOVED: &str = "the value it was set over changed";

/// `o`, an override of `field`, over `current`, the value below it now: as it is while that is
/// the value it was set over, else dropped. A user-keyed map's override instead keeps what it
/// changes and the files do not, set over `current`; each key of an entry that both change is
/// the files', and goes into `lost` with the reason. An order's override keeps its order over
/// the names the files add or remove, as [`merged_order`] says.
fn rebased(
  field: &Field,
  o: &Override,
  current: &Value,
  lost: &mut Vec<(Key, String)>,
) -> Result<Override, String> {
  if same(current, &o.declared) {
    return Ok(o.clone());
  }
  let value = if field.kind == Kind::Map {
    merged_map(field, &field.key, &o.declared, &o.value, current, lost)
  } else if field.order {
    merged_order(&o.declared, &o.value, current).ok_or_else(|| MOVED.to_string())?
  } else {
    return Err(MOVED.to_string());
  };
  if same(&value, current) {
    return Err(MOVED.to_string());
  }
  Ok(Override {
    value,
    declared: current.clone(),
    ..o.clone()
  })
}

/// The entries of `map`, a user-keyed map at `at`, with the runtime layer's changes from `base`
/// in `ours` kept over the files' in `theirs`, entry by entry.
fn merged_map<'a>(
  map: &Field,
  at: &str,
  base: &'a Value,
  ours: &'a Value,
  theirs: &'a Value,
  lost: &mut Vec<(Key, String)>,
) -> Value {
  let names: BTreeSet<&String> = [base, ours, theirs]
    .into_iter()
    .filter_map(Value::as_object)
    .flat_map(Map::keys)
    .collect();
  let mut merged = Map::new();
  for name in names {
    let entry = |side: &'a Value| side.get(name.as_str()).unwrap_or(&Value::Null);
    let at = format!("{at}.{name}");
    let value = merged_entry(map, &at, entry(base), entry(ours), entry(theirs), lost);
    if !value.is_null() {
      merged.insert(name.clone(), value);
    }
  }
  Value::Object(merged)
}

/// `ours`, an order of names set at run time over `base`, kept over `theirs`, the files' order
/// now, when the files only added or removed names: those they removed leave it, and each they
/// added comes right after the name before it in their order, or first. `None` when the files
/// also moved names they kept, which makes the order theirs.
fn merged_order(base: &Value, ours: &Value, theirs: &Value) -> Option<Value> {
  let names = |list: &Value| -> Vec<String> {
    let names = list
      .as_array()
      .into_iter()
      .flatten()
      .filter_map(Value::as_str);
    names.map(str::to_string).collect()
  };
  let (base, ours, theirs) = (names(base), names(ours), names(theirs));
  let kept = |list: &[String], other: &[String]| -> Vec<String> {
    list.iter().filter(|n| other.contains(n)).cloned().collect()
  };
  if kept(&base, &theirs) != kept(&theirs, &base) {
    return None;
  }
  let mut merged: Vec<String> = ours
    .into_iter()
    .filter(|n| theirs.contains(n) || !base.contains(n))
    .collect();
  for (at, name) in theirs.iter().enumerate() {
    if base.contains(name) || merged.contains(name) {
      continue;
    }
    let after = theirs[..at]
      .iter()
      .rev()
      .find_map(|before| merged.iter().position(|m| m == before));
    merged.insert(after.map_or(0, |p| p + 1), name.clone());
  }
  Some(Value::from(merged))
}

/// One entry of `map` merged as [`merged_map`] says: the side that changed it, or when both did
/// and both still have it, each of its keys on its own.
fn merged_entry<'a>(
  map: &Field,
  at: &str,
  base: &'a Value,
  ours: &'a Value,
  theirs: &'a Value,
  lost: &mut Vec<(Key, String)>,
) -> Value {
  if let Some(value) = settled(base, ours, theirs) {
    return value;
  }
  if map.entries.is_empty() || !ours.is_object() || !theirs.is_object() {
    lost.push((at.to_string(), MOVED.to_string()));
    return theirs.clone();
  }
  let mut entry = theirs.clone();
  for inner in &map.entries {
    let side = |side: &'a Value| tree::get(side, &inner.key).unwrap_or(&Value::Null);
    let (base, ours, theirs) = (side(base), side(ours), side(theirs));
    let at = format!("{at}.{}", inner.key);
    let value = match settled(base, ours, theirs) {
      Some(value) => value,
      None if inner.kind == Kind::Map => merged_map(inner, &at, base, ours, theirs, lost),
      None => {
        lost.push((at, MOVED.to_string()));
        theirs.clone()
      }
    };
    if value.is_null() {
      tree::remove(&mut entry, &inner.key);
    } else {
      tree::set(&mut entry, &inner.key, value);
    }
  }
  entry
}

/// The value when only one side changed it from `base`, or both to the same; `None` when both
/// changed it apart.
fn settled(base: &Value, ours: &Value, theirs: &Value) -> Option<Value> {
  if same(ours, base) || same(ours, theirs) {
    Some(theirs.clone())
  } else if same(theirs, base) {
    Some(ours.clone())
  } else {
    None
  }
}

/// Whether two values are the same once nulls inside tables are left out, as a file's value has
/// none.
pub(crate) fn same(a: &Value, b: &Value) -> bool {
  without_nulls(a) == without_nulls(b)
}

fn without_nulls(value: &Value) -> Value {
  match value {
    Value::Object(entries) => Value::Object(
      entries
        .iter()
        .filter(|(_, v)| !v.is_null())
        .map(|(k, v)| (k.clone(), without_nulls(v)))
        .collect(),
    ),
    Value::Array(items) => Value::Array(items.iter().map(without_nulls).collect()),
    other => other.clone(),
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::testing::example_schema;
  use serde::Serialize;
  use serde_json::json;

  fn item(value: Value, declared: Value) -> Override {
    Override {
      value,
      declared,
      set_by: "admin".into(),
      set_at: Utc::now(),
    }
  }

  #[test]
  fn pruning_drops_moved_and_fixed_overrides() {
    let schema = example_schema();
    let items = BTreeMap::from([
      ("server.port".into(), item(json!(1), json!(2242))),
      ("server.address".into(), item(json!("a"), json!("old"))),
      ("debug".into(), item(json!(true), json!(false))),
      (
        "api_keys".into(),
        item(json!({}), json!({ "x": { "key": "k", "role": null } })),
      ),
    ]);
    let declared = json!({
      "server": { "port": 2242, "address": "new" },
      "debug": false,
      "api_keys": { "x": { "key": "k" } },
    });
    let sources = BTreeMap::from([(
      "debug".to_string(),
      Source::Env {
        var: "APP_DEBUG".into(),
      },
    )]);
    let (kept, dropped) = pruned(&items, &schema, &declared, &sources);
    assert_eq!(
      kept.keys().collect::<Vec<_>>(),
      ["api_keys", "server.port"],
      "a null a file's table leaves out still counts as the same value"
    );
    let dropped: BTreeMap<_, _> = dropped.into_iter().collect();
    assert_eq!(
      dropped["server.address"],
      "the value it was set over changed"
    );
    assert_eq!(dropped["debug"], "set by APP_DEBUG");
  }

  #[derive(Default, Serialize, crate::Cascade)]
  struct Seen {
    /// Who sees each share.
    #[cascade(user_keyed)]
    seen: BTreeMap<String, Vec<String>>,
  }

  #[test]
  fn a_map_override_keeps_what_the_files_do_not_change_too() {
    let schema = example_schema();
    let api_keys = schema.field("api_keys").unwrap();
    let mut lost = Vec::new();
    // an entry made at run time that a file defines later
    let made = item(json!({ "b": { "key": "mine", "role": "r" } }), json!({}));
    let kept = rebased(
      api_keys,
      &made,
      &json!({ "b": { "key": "file" } }),
      &mut lost,
    )
    .unwrap();
    assert_eq!(
      kept.value,
      json!({ "b": { "key": "file", "role": "r" } }),
      "each key of an entry both define is the runtime layer's until the file sets it too"
    );
    assert_eq!(kept.declared, json!({ "b": { "key": "file" } }));
    assert_eq!(lost, [("api_keys.b.key".to_string(), MOVED.to_string())]);
    let cleared = item(
      json!({ "a": { "key": "k", "role": null } }),
      json!({ "a": { "key": "k", "role": "r" } }),
    );
    let kept = rebased(
      api_keys,
      &cleared,
      &json!({ "a": { "key": "k2", "role": "r" } }),
      &mut lost,
    )
    .unwrap();
    assert_eq!(
      kept.value,
      json!({ "a": { "key": "k2" } }),
      "a key cleared at run time stays out"
    );

    let schema = Schema::of::<Seen>();
    let seen = schema.field("seen").unwrap();
    let mut lost = Vec::new();
    let set = item(
      json!({ "music": ["a", "b"], "films": ["b"] }),
      json!({ "music": ["a"] }),
    );
    let kept = rebased(seen, &set, &json!({ "music": ["c"] }), &mut lost).unwrap();
    assert_eq!(
      kept.value,
      json!({ "music": ["c"], "films": ["b"] }),
      "an entry with no keys of its own is one value"
    );
    assert_eq!(lost, [("seen.music".to_string(), MOVED.to_string())]);

    let mut lost = Vec::new();
    let set = item(json!({ "music": ["a"] }), json!({}));
    assert_eq!(
      rebased(seen, &set, &json!({ "music": ["c"] }), &mut lost),
      Err(MOVED.to_string()),
      "an override with nothing left over the files is dropped"
    );
  }

  #[derive(Default, Serialize, crate::Cascade)]
  struct Nested {
    /// Groups by name.
    #[cascade(user_keyed)]
    groups: BTreeMap<String, Group>,
  }

  #[derive(Default, Serialize, crate::Cascade)]
  struct Group {
    /// Its color.
    color: String,
    /// Its tags by name.
    #[cascade(user_keyed)]
    tags: BTreeMap<String, String>,
  }

  #[test]
  fn a_map_inside_an_entry_is_merged_entry_by_entry() {
    let schema = Schema::of::<Nested>();
    let groups = schema.field("groups").unwrap();
    let mut lost = Vec::new();
    let set = item(
      json!({ "v": { "color": "red", "tags": { "a": "9", "b": "2" } } }),
      json!({ "v": { "color": "red", "tags": { "a": "1" } } }),
    );
    let files = json!({ "v": { "color": "green", "tags": { "a": "8", "c": "3" } } });
    let kept = rebased(groups, &set, &files, &mut lost).unwrap();
    assert_eq!(
      kept.value,
      json!({ "v": { "color": "green", "tags": { "a": "8", "b": "2", "c": "3" } } })
    );
    assert_eq!(lost, [("groups.v.tags.a".to_string(), MOVED.to_string())]);

    let mut lost = Vec::new();
    let set = item(
      json!({ "v": { "color": "blue" } }),
      json!({ "v": { "color": "red" } }),
    );
    assert_eq!(
      rebased(
        groups,
        &set,
        &json!({ "v": { "color": "green" } }),
        &mut lost
      ),
      Err(MOVED.to_string()),
      "no side has the map inside, so none is made and nothing is left"
    );
  }

  #[derive(Default, Serialize, crate::Cascade)]
  struct Ranked {
    /// Groups, highest first.
    #[cascade(order)]
    order: Vec<String>,
  }

  #[test]
  fn an_order_set_at_run_time_keeps_its_order_over_names_the_files_add_or_remove() {
    let schema = Schema::of::<Ranked>();
    let order = schema.field("order").unwrap();
    // c moved first and e added at run time, over the files' a, b, c
    let set = item(json!(["c", "e", "a", "b"]), json!(["a", "b", "c"]));
    let over = |files: Value| rebased(order, &set, &files, &mut Vec::new()).map(|o| o.value);
    assert_eq!(
      over(json!(["a", "b", "c", "d"])),
      Ok(json!(["c", "d", "e", "a", "b"])),
      "a name the files add comes after the one before it in theirs"
    );
    assert_eq!(
      over(json!(["d", "a", "b", "c"])),
      Ok(json!(["d", "c", "e", "a", "b"]))
    );
    assert_eq!(
      over(json!(["a", "c"])),
      Ok(json!(["c", "e", "a"])),
      "a name the files remove leaves it"
    );
    assert_eq!(
      over(json!(["b", "a", "c"])),
      Err(MOVED.to_string()),
      "an order the files change too is theirs"
    );
    let moved_only = item(json!(["b", "a"]), json!(["a", "b"]));
    assert_eq!(
      rebased(order, &moved_only, &json!(["b"]), &mut Vec::new()),
      Err(MOVED.to_string()),
      "nothing is left over the files"
    );
  }
}
