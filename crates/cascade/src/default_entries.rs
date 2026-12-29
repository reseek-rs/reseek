//! The entries a user-keyed map holds by default, under the map a file gives: laying the file's
//! map over them, and turning a map back into what a file has to say to give it.

use serde_json::Value;

use crate::describe::Kind;
use crate::overrides::same;
use crate::schema::Field;
use crate::tree;

/// `given`, a file's value of the user-keyed map `map`, over the entries the map holds by
/// default: a default entry it does not name stays, one it names keeps the keys the file does not
/// set, and one it gives as `false` is taken out. A key given as `false` that is not a boolean
/// goes back to what a new entry holds.
pub(crate) fn laid_over(map: &Field, given: Value) -> Value {
  let (Value::Object(defaults), Value::Object(changes)) = (&map.default, &given) else {
    // a value of the wrong shape is refused when the configuration is read into its type
    return given;
  };
  let mut entries = defaults.clone();
  for (name, entry) in changes {
    match entries.get_mut(name) {
      Some(Value::Object(_)) if *entry == Value::Bool(false) => {
        entries.remove(name);
      }
      Some(default) => lay(&map.entries, "", default, entry),
      None => {
        entries.insert(name.clone(), entry.clone());
      }
    }
  }
  Value::Object(entries)
}

/// Puts `over` on `under`, what a default entry holds at `at`, key by key.
fn lay(fields: &[Field], at: &str, under: &mut Value, over: &Value) {
  let (Value::Object(under), Value::Object(over)) = (&mut *under, over) else {
    *under = over.clone();
    return;
  };
  for (name, value) in over {
    let key = if at.is_empty() {
      name.clone()
    } else {
      format!("{at}.{name}")
    };
    let below = under.entry(name.clone()).or_insert(Value::Null);
    match fields.iter().find(|field| field.key == key) {
      None => lay(fields, &key, below, value),
      Some(field) if *value == Value::Bool(false) && field.kind != Kind::Bool => {
        *below = field.default.clone();
      }
      Some(_) => *below = value.clone(),
    }
  }
}

/// What a file has to say for the user-keyed map `map` to hold `value`: a default entry `value`
/// lacks as `false`, and so each key it leaves out of one that the default entry sets. A default
/// entry that is as it is by default is left out, unless `in_file` says the file has it. A value
/// of the wrong shape stays as it is, to be refused when the file is loaded.
///
/// `false` takes out neither a default entry that is not a table nor a boolean key that a new
/// entry holds as null. A `value` that leaves out one that is set by default is an error, the
/// message of which this returns.
pub(crate) fn as_given(
  map: &Field,
  value: &Value,
  in_file: impl Fn(&str) -> bool,
) -> Result<Value, String> {
  let mut value = value.clone();
  let (Value::Object(defaults), Value::Object(entries)) = (&map.default, &mut value) else {
    return Ok(value);
  };
  for (name, default) in defaults {
    match entries.get_mut(name) {
      Some(entry) if !in_file(name) && same(entry, default) => {
        entries.remove(name);
      }
      None | Some(Value::Null) if default.is_object() => {
        entries.insert(name.clone(), Value::Bool(false));
      }
      None | Some(Value::Null) => {
        return Err(format!(
          "`{name}` is set by default and a file cannot take it out"
        ));
      }
      Some(entry) => {
        for field in &map.entries {
          let by_default = tree::get(default, &field.key).unwrap_or(&Value::Null);
          if is_given(entry, &field.key) || *by_default == field.default {
            continue;
          }
          let left_out = match &field.default {
            Value::Null if field.kind == Kind::Bool => {
              return Err(format!(
                "`{name}.{}` is set by default and a file cannot take it out",
                field.key
              ));
            }
            Value::Null => Value::Bool(false),
            default => default.clone(),
          };
          tree::set(entry, &field.key, left_out);
        }
      }
    }
  }
  Ok(value)
}

/// Whether `entry` has a value at `key`, or one that is not a table where a table on the way to
/// `key` belongs.
fn is_given(entry: &Value, key: &str) -> bool {
  let mut at = entry;
  for part in key.split('.') {
    match at {
      Value::Object(table) => at = table.get(part).unwrap_or(&Value::Null),
      other => return !other.is_null(),
    }
  }
  !at.is_null()
}

#[cfg(test)]
mod tests {
  use std::collections::BTreeMap;
  use std::fs;
  use std::path::Path;

  use serde::{Deserialize, Serialize};
  use serde_json::json;

  use super::*;
  use crate::testing::{values, write};
  use crate::{Cascade, Error, FileEditor, Lasts, Layers, Overrides, Schema, Watcher};

  /// A configuration whose map comes with entries.
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
  #[serde(default)]
  struct Shipped {
    /// Queues by name.
    #[cascade(user_keyed)]
    queues: BTreeMap<String, Queue>,
  }

  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
  #[serde(default)]
  struct Queue {
    /// How many at once.
    slots: Option<u32>,
    /// Whether it is open.
    open: bool,
    /// How it is served.
    order: String,
    limits: Limits,
  }

  #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
  #[serde(default)]
  struct Limits {
    /// Files a day.
    files: Option<u32>,
    /// Bytes a day.
    bytes: Option<u32>,
  }

  impl Default for Queue {
    fn default() -> Self {
      Self {
        slots: None,
        open: false,
        order: "turns".into(),
        limits: Limits::default(),
      }
    }
  }

  impl Default for Shipped {
    fn default() -> Self {
      let first = Queue {
        slots: Some(0),
        open: true,
        order: "arrival".into(),
        limits: Limits {
          files: Some(0),
          bytes: Some(0),
        },
      };
      Self {
        queues: BTreeMap::from([("first".into(), first), ("rest".into(), Queue::default())]),
      }
    }
  }

  fn layers(dir: &Path) -> Layers<Shipped> {
    Layers::new()
      .files(dir, ["config.toml", "config.d/*.toml"])
      .overrides(Overrides::load(dir.join("overrides.toml")).unwrap())
  }

  fn queues(dir: &Path) -> BTreeMap<String, Queue> {
    layers(dir).load().unwrap().values.queues
  }

  #[test]
  fn a_files_map_is_laid_over_the_entries_it_comes_with() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let shipped = Shipped::default().queues;
    write(
      dir,
      "config.toml",
      "[queues.mine]\nslots = 2\n[queues.first.limits]\nfiles = 5\n",
    );
    let loaded = queues(dir);
    assert_eq!(loaded.keys().collect::<Vec<_>>(), ["first", "mine", "rest"]);
    let mut first = shipped["first"].clone();
    first.limits.files = Some(5);
    assert_eq!(loaded["first"], first, "the keys it does not set stay");

    write(
      dir,
      "config.toml",
      "[queues]\nrest = false\nfirst = { slots = false, order = false, open = false }\n",
    );
    let loaded = queues(dir);
    assert_eq!(loaded.keys().collect::<Vec<_>>(), ["first"]);
    let cleared = Queue {
      limits: shipped["first"].limits.clone(),
      ..Queue::default()
    };
    assert_eq!(loaded["first"], cleared, "a key taken out");

    write(dir, "config.d/1.toml", "[queues.mine]\nslots = 2\n");
    assert_eq!(
      queues(dir).keys().collect::<Vec<_>>(),
      ["first", "mine", "rest"],
      "a later file's map replaces an earlier file's whole"
    );
  }

  #[test]
  fn a_value_of_the_wrong_shape_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    for text in [
      "queues = 5\n",
      "queues = false\n",
      "[queues]\nfirst = 5\n",
      "[queues]\nmine = false\n",
      "[queues.first]\nlimits = 5\n",
      "[queues.first]\nslots = \"many\"\n",
    ] {
      write(dir.path(), "config.toml", text);
      let refused = layers(dir.path()).load();
      assert!(
        matches!(&refused, Err(Error::Value { key, .. }) if key == "queues"),
        "{text}: {refused:?}"
      );
    }
  }

  #[tokio::test]
  async fn what_is_written_is_what_loads_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let watcher = Watcher::new(layers(dir.path())).unwrap();
    let write = async |queues: Value| {
      let revision = watcher.current().files[0].revision.clone();
      watcher
        .patch_file(
          "config.toml",
          revision.as_deref(),
          None,
          values(&[("queues", queues.clone())]),
          vec![],
        )
        .await
        .unwrap();
      let wanted: BTreeMap<String, Queue> = serde_json::from_value(queues).unwrap();
      assert_eq!(watcher.current().values.queues, wanted);
      fs::read_to_string(&path).unwrap()
    };
    let mut map = watcher.current().tree()["queues"].clone();
    map["mine"] = json!({ "slots": 2, "open": false, "order": "turns" });
    let text = write(map).await;
    assert_eq!(
      text, "[queues.mine]\nopen = false\norder = \"turns\"\nslots = 2\n",
      "an entry as it came is left out"
    );

    let first = json!({ "slots": null, "open": true, "order": "turns", "limits": { "files": 3 } });
    let text = write(json!({ "first": first })).await;
    assert!(
      text.contains("rest = false") && text.contains("slots = false"),
      "{text}"
    );

    let back = serde_json::to_value(Shipped::default().queues).unwrap();
    let text = write(back).await;
    assert!(
      !text.contains("rest"),
      "an entry put back needs no line: {text}"
    );
  }

  #[tokio::test]
  async fn a_file_write_leaves_a_wrong_shape_to_be_refused() {
    let dir = tempfile::tempdir().unwrap();
    let watcher = Watcher::new(layers(dir.path())).unwrap();
    let patch = async |queues: Value| {
      let revision = watcher.current().files[0].revision.clone();
      let set = values(&[("queues", queues)]);
      watcher
        .patch_file("config.toml", revision.as_deref(), None, set, vec![])
        .await
    };
    for queues in [
      json!({ "first": 5 }),
      json!({ "first": "x" }),
      json!({ "first": { "limits": 5 } }),
    ] {
      let refused = patch(queues.clone()).await;
      assert!(
        matches!(&refused, Err(Error::Value { key, .. }) if key == "queues"),
        "{queues}: {refused:?}"
      );
      assert!(!dir.path().join("config.toml").exists(), "{queues}");
    }

    patch(json!({ "first": false, "rest": {} })).await.unwrap();
    let loaded = queues(dir.path());
    assert_eq!(loaded.keys().collect::<Vec<_>>(), ["rest"]);
  }

  #[tokio::test]
  async fn an_entry_taken_out_at_run_time_stays_out() {
    let dir = tempfile::tempdir().unwrap();
    let watcher = Watcher::new(layers(dir.path())).unwrap();
    let mut map = watcher.current().tree()["queues"].clone();
    map.as_object_mut().unwrap().remove("rest");
    map["first"]["slots"] = Value::Null;
    watcher
      .set_overrides(
        values(&[("queues", map)]),
        vec![],
        "admin",
        Lasts::UntilRemoved,
        None,
      )
      .await
      .unwrap();
    write(dir.path(), "config.toml", "[queues.mine]\nslots = 2\n");
    let loaded = queues(dir.path());
    assert_eq!(loaded.keys().collect::<Vec<_>>(), ["first", "mine"]);
    assert_eq!(loaded["first"].slots, None);
  }

  /// A configuration whose default entries hold what `false` cannot take out of a file.
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
  #[serde(default)]
  struct Plain {
    /// Switches by name.
    #[cascade(user_keyed)]
    flags: BTreeMap<String, bool>,
    /// Words by name.
    #[cascade(user_keyed)]
    words: BTreeMap<String, Vec<String>>,
    /// Doors by name.
    #[cascade(user_keyed)]
    doors: BTreeMap<String, Door>,
  }

  #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
  #[serde(default)]
  struct Door {
    /// Whether it is locked.
    locked: Option<bool>,
    /// Whether it has a bell.
    #[serde(skip_serializing_if = "Option::is_none")]
    bell: Option<bool>,
  }

  impl Default for Plain {
    fn default() -> Self {
      let door = Door {
        locked: Some(true),
        bell: None,
      };
      Self {
        flags: BTreeMap::from([("a".into(), true)]),
        words: BTreeMap::from([("music".into(), vec!["flac".into()])]),
        doors: BTreeMap::from([("front".into(), door)]),
      }
    }
  }

  #[test]
  fn what_a_file_cannot_take_out_is_refused() {
    let schema = Schema::of::<Plain>();
    let patch = |key: &str, value: Value| {
      FileEditor::new(&schema).patch("config.toml", "", &values(&[(key, value)]), &[])
    };
    for (key, value, named) in [
      ("flags", json!({ "b": true }), "`a`"),
      ("words", json!({}), "`music`"),
      (
        "doors",
        json!({ "front": { "locked": null } }),
        "`front.locked`",
      ),
    ] {
      let refused = patch(key, value.clone());
      assert!(
        matches!(
          &refused,
          Err(Error::Value { key: at, by, message })
            if at == key && by == "config.toml" && message.contains(named)
        ),
        "{key} = {value}: {refused:?}"
      );
    }

    let dir = tempfile::tempdir().unwrap();
    let load = |text: &str| {
      write(dir.path(), "config.toml", text);
      let mut layers = Layers::<Plain>::new().files(dir.path(), ["config.toml"]);
      layers.load().unwrap().values
    };
    let text = patch("flags", json!({ "a": false, "b": true })).unwrap();
    let flags = BTreeMap::from([("a".into(), false), ("b".into(), true)]);
    assert_eq!(load(&text).flags, flags);
    let text = patch("doors", json!({ "front": { "locked": false } })).unwrap();
    let door = Door {
      locked: Some(false),
      bell: None,
    };
    assert_eq!(load(&text).doors["front"], door);
    let text = patch("doors", json!({})).unwrap();
    assert!(load(&text).doors.is_empty());
  }
}
