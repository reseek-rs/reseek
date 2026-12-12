//! Random secrets and their Base62 text form.

/// The digits of Base62, in value order.
const BASE62: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// `n` bytes from a cryptographically secure generator seeded by the operating system.
pub fn random_bytes(n: usize) -> Vec<u8> {
  let mut bytes = vec![0; n];
  rand::fill(&mut bytes[..]);
  bytes
}

/// `bytes` read as one big-endian number and written in Base62, most significant digit
/// first. Each leading zero byte before the last byte is written as a leading `0`, so the
/// length of the input shows.
pub fn base62(bytes: &[u8]) -> String {
  let zeros = bytes
    .iter()
    .take_while(|&&b| b == 0)
    .count()
    .min(bytes.len().saturating_sub(1));
  let mut number = bytes[zeros..].to_vec();
  let mut digits = Vec::new();
  while number.iter().any(|&b| b != 0) {
    let mut remainder = 0u32;
    for byte in &mut number {
      let value = (remainder << 8) | u32::from(*byte);
      *byte = u8::try_from(value / 62).expect("a byte's quotient by 62 fits a byte");
      remainder = value % 62;
    }
    digits.push(BASE62[remainder as usize]);
  }
  if digits.is_empty() {
    digits.push(b'0');
  }
  let mut text = "0".repeat(zeros);
  text.extend(digits.iter().rev().map(|&d| char::from(d)));
  text
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn base62_is_a_big_number_conversion_that_keeps_leading_zeros() {
    assert_eq!(base62(&[0, 0, 1]), "001");
    assert_eq!(base62(&[255]), "47");
    assert_eq!(base62(&[0]), "0");
    assert_eq!(base62(&[0, 0]), "00");
    assert_eq!(base62(&[1, 0]), "48");
    assert_eq!(base62(&[]), "0");
  }
}
