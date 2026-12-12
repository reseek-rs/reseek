//! How reseek words what it tells the user in more than one place.

/// Why an operation the user or the daemon canceled ended, as reseek tells it.
pub const CANCELED: &str = "the operation was canceled";

/// `n` with the word for one or many of what it counts, its digits grouped in threes as the UI
/// writes counts: `1 file`, `12,345 files`.
pub fn counted(n: impl Into<u64>, one: &str, many: &str) -> String {
  let n = n.into();
  let digits = n.to_string();
  let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
  for (i, digit) in digits.chars().enumerate() {
    if i > 0 && (digits.len() - i) % 3 == 0 {
      grouped.push(',');
    }
    grouped.push(digit);
  }
  format!("{grouped} {}", if n == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn counted_groups_digits_in_threes() {
    assert_eq!(counted(0u32, "file", "files"), "0 files");
    assert_eq!(counted(1u32, "file", "files"), "1 file");
    assert_eq!(counted(999u32, "file", "files"), "999 files");
    assert_eq!(counted(1_000u32, "file", "files"), "1,000 files");
    assert_eq!(counted(12_345u32, "file", "files"), "12,345 files");
    assert_eq!(counted(123_456u32, "file", "files"), "123,456 files");
    assert_eq!(counted(1_234_567u32, "file", "files"), "1,234,567 files");
    assert_eq!(
      counted(u64::MAX, "file", "files"),
      "18,446,744,073,709,551,615 files"
    );
  }
}
