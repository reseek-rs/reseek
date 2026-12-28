//! The directory of known users: their stored pictures, and where their countries come from.

use std::path::PathBuf;

use cascade::Cascade;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Directory of known users.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Users {
  /// Stores the profile pictures of other users.
  #[cascade(env = "RESEEK_USERS_CACHE_PICTURES")]
  pub cache_pictures: bool,
  /// Largest profile picture stored.
  #[cascade(env = "RESEEK_USERS_PICTURE_MAX_BYTES", kind = "size")]
  pub picture_max_bytes: bytesize::ByteSize,
  /// Database in MaxMind format that gives the country of a user's address: a URL, an absolute
  /// path, or `off`. In a URL, `{{year}}` and `{{month}}` are replaced with the current year and
  /// the month in two digits.
  #[cascade(env = "RESEEK_USERS_COUNTRY_DATABASE")]
  pub country_database: CountryDatabase,
}

impl Default for Users {
  fn default() -> Self {
    Self {
      cache_pictures: true,
      picture_max_bytes: bytesize::ByteSize::mb(2),
      country_database: CountryDatabase::default(),
    }
  }
}

/// DB-IP Lite's country database, published each month under a new name.
pub const DBIP_COUNTRY_LITE: &str =
  "https://download.db-ip.com/free/dbip-country-lite-{{year}}-{{month}}.mmdb.gz";

/// Where the country database comes from, written as `off`, a URL or a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CountryDatabase {
  /// nowhere, so no country is told from an address
  Off,
  /// downloaded from this `http` or `https` URL, its variables not yet replaced
  Url(String),
  /// the file at this path
  File(PathBuf),
}

/// How [`CountryDatabase::Off`] is written.
const OFF: &str = "off";

impl Default for CountryDatabase {
  fn default() -> Self {
    Self::Url(DBIP_COUNTRY_LITE.to_string())
  }
}

impl From<&str> for CountryDatabase {
  /// Text that is neither `off` nor a URL is a path, which the checks refuse unless it is an
  /// absolute one.
  fn from(text: &str) -> Self {
    let text = text.trim();
    if text.eq_ignore_ascii_case(OFF) {
      Self::Off
    } else if text.contains("://") {
      Self::Url(text.to_string())
    } else {
      Self::File(text.into())
    }
  }
}

impl Serialize for CountryDatabase {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    match self {
      Self::Off => serializer.serialize_str(OFF),
      Self::Url(url) => serializer.serialize_str(url),
      Self::File(path) => path.serialize(serializer),
    }
  }
}

impl<'de> Deserialize<'de> for CountryDatabase {
  fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    Ok(String::deserialize(deserializer)?.as_str().into())
  }
}

impl Cascade for CountryDatabase {
  fn shape() -> cascade::Shape {
    cascade::Shape::leaf(cascade::Kind::String)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_country_database_is_off_a_url_or_a_path_and_is_written_as_read() {
    for (text, expected) in [
      ("off", CountryDatabase::Off),
      (
        DBIP_COUNTRY_LITE,
        CountryDatabase::Url(DBIP_COUNTRY_LITE.into()),
      ),
      (
        "/srv/GeoLite2-Country.mmdb",
        CountryDatabase::File("/srv/GeoLite2-Country.mmdb".into()),
      ),
      ("C:\\geo.mmdb", CountryDatabase::File("C:\\geo.mmdb".into())),
    ] {
      let value = serde_json::Value::from(text);
      let read: CountryDatabase = serde_json::from_value(value.clone()).unwrap();
      assert_eq!(read, expected);
      assert_eq!(serde_json::to_value(read).unwrap(), value);
    }
    assert_eq!(CountryDatabase::from(" OFF "), CountryDatabase::Off);
  }
}
