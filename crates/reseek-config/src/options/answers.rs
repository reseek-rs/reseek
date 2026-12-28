//! What the members of a user group are told about this account in place of what everyone is
//! told.
//!
//! Every setting has three states. Left unset, it comes from the next group down the order the
//! user is in that sets it, and in the end from the profile and the real figures. A value is
//! told as it is. An empty text or picture is none at all, `real` is the real figure whatever a
//! lower group sets, and an empty refusal reason is the built-in one.

use std::path::PathBuf;

use cascade::Cascade;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::word_or_count;
use crate::enums::FreeSlot;

/// What the members of a group are told about this account. A setting left unset is taken from
/// the next group down the order the user is in that sets it, and when none does from the
/// profile and the real figures. The figures change nothing about what the group gets.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct GroupAnswers {
  /// Profile text. Variables such as `{{user}}`, the name of the user asking, are replaced with
  /// their values, and an unknown one is left as written. Empty for no text.
  pub description: Option<String>,
  /// Profile picture: JPEG, GIF or BMP. Empty for no picture. A relative path counts from the
  /// file that sets it.
  #[cascade(path)]
  pub picture: Option<GroupPicture>,
  /// Number of upload slots, or `real`.
  pub upload_slots: Option<Figure>,
  /// Number of queued uploads, or `real`.
  pub queue_length: Option<Figure>,
  /// Whether an upload slot is free: `yes`, `no` or `real`.
  pub free_slot: Option<FreeSlot>,
  /// Upload speed in search results in KiB/s, or `real`.
  pub upload_speed: Option<Figure>,
  /// Place in the upload queue of every file the user asks about, starting at 1, or `real`.
  pub queue_place: Option<Figure>,
  /// Reason a download is refused for a block, a group with no upload slots, or a daily or weekly
  /// limit. Variables are replaced as in the profile text. Empty for the built-in reason. The
  /// queued limits keep their built-in reasons, which other clients ask again after.
  pub refusal_reason: Option<String>,
}

/// The profile picture a group is shown, written as its path, empty for none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "PathBuf", into = "PathBuf")]
pub enum GroupPicture {
  /// no picture
  None,
  /// the image file at this path
  File(PathBuf),
}

impl From<PathBuf> for GroupPicture {
  fn from(path: PathBuf) -> Self {
    if path.as_os_str().is_empty() {
      Self::None
    } else {
      Self::File(path)
    }
  }
}

impl From<GroupPicture> for PathBuf {
  fn from(picture: GroupPicture) -> Self {
    match picture {
      GroupPicture::None => Self::new(),
      GroupPicture::File(path) => path,
    }
  }
}

impl Cascade for GroupPicture {
  fn shape() -> cascade::Shape {
    PathBuf::shape()
  }
}

/// A figure a group is told, written as `real` or a whole number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Figure {
  /// the real figure
  Real,
  /// this number, whatever the real one is
  Fixed(u32),
}

/// The largest figure a user is told. Clients that read the number as signed show a larger one as
/// negative.
pub const LARGEST_FIGURE: u32 = i32::MAX.cast_unsigned();

/// How [`Figure::Real`] is written.
const REAL: &str = "real";

impl Serialize for Figure {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    match self {
      Self::Real => serializer.serialize_str(REAL),
      Self::Fixed(number) => serializer.serialize_u32(*number),
    }
  }
}

impl<'de> Deserialize<'de> for Figure {
  fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    let number = word_or_count::deserialize(deserializer, REAL)?;
    Ok(number.map_or(Self::Real, Self::Fixed))
  }
}

impl Cascade for Figure {
  fn shape() -> cascade::Shape {
    cascade::Shape::leaf(cascade::Kind::String)
  }
}

#[cfg(test)]
mod tests {
  use std::path::Path;

  use cascade::{Lasts, Overrides, Watcher};
  use serde_json::{Value, json};

  use super::*;
  use crate::load::{self, ConfigFiles, Sources};
  use crate::paths::Defaults;
  use crate::view::config_view;
  use crate::{NOT_SHARED, Options};

  const USER_DEFINED: &str = "transfers.groups.user_defined";
  const BUDDIES: &str = "transfers.groups.buddies.answers";

  /// The configuration in `dir`, with the overrides kept there
  fn watcher(dir: &Path) -> Watcher<Options> {
    let sources = Sources {
      env: Vec::new(),
      files: ConfigFiles::new(&[], dir).unwrap(),
      cli: Vec::new(),
    };
    let overrides = Overrides::load(dir.join("overrides.toml")).unwrap();
    let defaults = Defaults::new(Some(dir));
    Watcher::new(load::layers(&sources, &defaults, Some(overrides))).unwrap()
  }

  fn answers(config: &Watcher<Options>) -> [GroupAnswers; 2] {
    let groups = &config.current().values.transfers.groups;
    [
      groups.buddies.answers.clone(),
      groups.user_defined["friends"].answers.clone(),
    ]
  }

  /// The answers of a group as the settings page reads them
  fn shown(config: &Watcher<Options>, pointer: &str) -> Value {
    let values = config_view(&config.current()).values;
    values
      .pointer(&format!("/transfers/groups/{pointer}"))
      .unwrap()
      .clone()
  }

  #[tokio::test]
  async fn each_state_survives_the_file_the_settings_page_and_an_override() {
    let dir = tempfile::tempdir().unwrap();
    let dir = std::fs::canonicalize(dir.path()).unwrap();
    let picture = dir.join("friends.jpg");
    std::fs::write(&picture, "").unwrap();
    let set = "description = \"hi {{user}}, {{nope}} {x}\"\npicture = \"friends.jpg\"\n\
               upload_slots = 0\nqueue_length = 7\nfree_slot = \"yes\"\nupload_speed = 100\n\
               queue_place = 3\nrefusal_reason = \"not you\"\n";
    let none = "description = \"\"\npicture = \"\"\nupload_slots = \"real\"\n\
                queue_length = \"REAL\"\nfree_slot = \"real\"\nupload_speed = \"real\"\n\
                queue_place = \"real\"\nrefusal_reason = \"\"\n";
    std::fs::write(
      dir.join("config.toml"),
      format!("[{BUDDIES}]\n{none}[{USER_DEFINED}.friends.answers]\n{set}"),
    )
    .unwrap();
    let with_values = GroupAnswers {
      description: Some("hi {{user}}, {{nope}} {x}".into()),
      picture: Some(GroupPicture::File(picture)),
      upload_slots: Some(Figure::Fixed(0)),
      queue_length: Some(Figure::Fixed(7)),
      free_slot: Some(FreeSlot::Yes),
      upload_speed: Some(Figure::Fixed(100)),
      queue_place: Some(Figure::Fixed(3)),
      refusal_reason: Some("not you".into()),
    };
    let with_none = GroupAnswers {
      description: Some(String::new()),
      picture: Some(GroupPicture::None),
      upload_slots: Some(Figure::Real),
      queue_length: Some(Figure::Real),
      free_slot: Some(FreeSlot::Real),
      upload_speed: Some(Figure::Real),
      queue_place: Some(Figure::Real),
      refusal_reason: Some(String::new()),
    };
    let config = watcher(&dir);
    assert_eq!(answers(&config), [with_none.clone(), with_values.clone()]);

    // the page sends back what it read, here each group's answers for the other's
    let swapped = |config: &Watcher<Options>| {
      let mut friends = shown(config, "user_defined");
      let buddies = std::mem::replace(
        &mut friends["friends"]["answers"],
        shown(config, "buddies/answers"),
      );
      buddies
        .as_object()
        .unwrap()
        .iter()
        .map(|(field, value)| (format!("{BUDDIES}.{field}"), value.clone()))
        .chain([(USER_DEFINED.to_string(), friends)])
        .collect()
    };
    let revision = config.current().files[0].revision.clone();
    config
      .patch_file(
        "config.toml",
        revision.as_deref(),
        None,
        swapped(&config),
        Vec::new(),
      )
      .await
      .unwrap();
    assert_eq!(answers(&config), [with_values.clone(), with_none.clone()]);
    assert_eq!(
      answers(&watcher(&dir)),
      [with_values.clone(), with_none.clone()]
    );

    config
      .set_overrides(
        swapped(&config),
        Vec::new(),
        "admin",
        Lasts::UntilRemoved,
        None,
      )
      .await
      .unwrap();
    assert_eq!(answers(&config), [with_none.clone(), with_values.clone()]);
    assert_eq!(answers(&watcher(&dir)), [with_none, with_values]);
  }

  #[test]
  fn a_setting_left_out_is_inherited_and_a_blocked_user_is_told_of_no_slots() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
      dir.path().join("config.toml"),
      format!(
        "[{USER_DEFINED}.friends]\n[transfers.groups.blacklisted.answers]\nqueue_length = \"real\"\n"
      ),
    )
    .unwrap();
    let config = watcher(dir.path());
    assert_eq!(answers(&config), [(); 2].map(|()| GroupAnswers::default()));
    assert_eq!(
      shown(&config, "blacklisted/answers"),
      json!({
        "description": null,
        "picture": null,
        "upload_slots": 0,
        "queue_length": "real",
        "free_slot": "no",
        "upload_speed": null,
        "queue_place": null,
        "refusal_reason": NOT_SHARED,
      })
    );
  }
}
