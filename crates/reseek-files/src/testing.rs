//! AIFF and AIFF-C files built byte by byte.

#![allow(clippy::unwrap_used, reason = "a test fails at the unwrap that breaks")]

/// 44100 as an 80-bit extended float.
const RATE: [u8; 10] = [0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0];

/// An AIFF file of big-endian `samples`.
pub fn aiff_file(channels: u16, bits: u16, samples: &[u8]) -> Vec<u8> {
  file(None, channels, bits, samples)
}

/// A mono 8-bit AIFF-C file of `samples` compressed as `kind`.
pub fn aiff_c_file(kind: &[u8; 4], samples: &[u8]) -> Vec<u8> {
  file(Some(kind), 1, 8, samples)
}

/// An AIFF file of `samples`, compressed as `kind` for AIFF-C, with a chunk before them.
pub fn file(kind: Option<&[u8; 4]>, channels: u16, bits: u16, samples: &[u8]) -> Vec<u8> {
  let width = usize::from(bits.div_ceil(8));
  let frames = samples.len() / (usize::from(channels) * width);
  let mut common = Vec::new();
  common.extend_from_slice(&channels.to_be_bytes());
  common.extend_from_slice(&u32::try_from(frames).unwrap().to_be_bytes());
  common.extend_from_slice(&bits.to_be_bytes());
  common.extend_from_slice(&RATE);
  if let Some(kind) = kind {
    common.extend_from_slice(kind);
    common.extend_from_slice(b"\x04name\x00");
  }
  let mut out = Vec::new();
  out.extend_from_slice(b"FORM\0\0\0\0");
  out.extend_from_slice(if kind.is_some() { b"AIFC" } else { b"AIFF" });
  // an odd chunk, whose pad byte the walk must step over
  out.extend_from_slice(b"NAME\0\0\0\x03abc\0");
  out.extend_from_slice(b"COMM");
  out.extend_from_slice(&u32::try_from(common.len()).unwrap().to_be_bytes());
  out.extend_from_slice(&common);
  if common.len() % 2 == 1 {
    out.push(0);
  }
  out.extend_from_slice(b"SSND");
  out.extend_from_slice(&u32::try_from(samples.len() + 12).unwrap().to_be_bytes());
  // an offset of four bytes before the samples
  out.extend_from_slice(&[0, 0, 0, 4, 0, 0, 0, 0, 0xde, 0xad, 0xbe, 0xef]);
  out.extend_from_slice(samples);
  out
}
