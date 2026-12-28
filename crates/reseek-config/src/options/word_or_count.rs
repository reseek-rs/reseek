//! Options written as one word or a whole number, such as `auto` or `4`.

use std::fmt;

use serde::Deserializer;
use serde::de::{Error, Visitor};

/// Reads the number, or `None` for `word`, in any case.
pub(super) fn deserialize<'de, D: Deserializer<'de>>(
  deserializer: D,
  word: &'static str,
) -> Result<Option<u32>, D::Error> {
  deserializer.deserialize_any(WordOrCount(word))
}

struct WordOrCount(&'static str);

impl Visitor<'_> for WordOrCount {
  type Value = Option<u32>;

  fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
    write!(f, "`{}` or a whole number", self.0)
  }

  fn visit_u64<E: Error>(self, value: u64) -> Result<Option<u32>, E> {
    u32::try_from(value)
      .map(Some)
      .map_err(|_| E::custom(format!("{value} is too large")))
  }

  fn visit_i64<E: Error>(self, value: i64) -> Result<Option<u32>, E> {
    match u64::try_from(value) {
      Ok(value) => self.visit_u64(value),
      Err(_) => Err(E::custom(format!(
        "{value} is not `{}` or a whole number",
        self.0
      ))),
    }
  }

  // the settings form sends what was typed, so a number can come as text
  fn visit_str<E: Error>(self, value: &str) -> Result<Option<u32>, E> {
    let value = value.trim();
    if value.eq_ignore_ascii_case(self.0) {
      return Ok(None);
    }
    value
      .parse()
      .map(Some)
      .map_err(|_| E::custom(format!("`{value}` is not `{}` or a whole number", self.0)))
  }
}
