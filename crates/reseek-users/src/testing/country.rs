//! Small country databases in MaxMind format, for the tests that look up addresses.

#![allow(clippy::unwrap_used, reason = "a test fails at the unwrap that breaks")]

use std::net::IpAddr;

/// What a branch of the search tree leads to.
#[derive(Clone, Copy)]
enum Branch {
  Nothing,
  Node(usize),
  /// the record at this offset of the data section
  Record(usize),
}

/// A database that gives each of `networks`, as `(network, country)` such as
/// `("192.0.2.0/24", "SE")`, its country. The networks do not overlap.
pub fn database(networks: &[(&str, &str)]) -> Vec<u8> {
  let mut records = Vec::new();
  let mut nodes = vec![[Branch::Nothing; 2]];
  for (network, country) in networks {
    let record = Branch::Record(records.len());
    map(&mut records, 1);
    text(&mut records, "country");
    map(&mut records, 1);
    text(&mut records, "iso_code");
    text(&mut records, country);

    let (address, length) = network.split_once('/').unwrap();
    let length: u32 = length.parse().unwrap();
    // an IPv4 network lies under ::/96
    let (bits, length) = match address.parse().unwrap() {
      IpAddr::V4(v4) => (u128::from(u32::from(v4)), length + 96),
      IpAddr::V6(v6) => (u128::from(v6), length),
    };
    let mut node = 0;
    for depth in 0..length {
      let side = usize::from(bits >> (127 - depth) & 1 == 1);
      node = match nodes[node][side] {
        _ if depth + 1 == length => {
          nodes[node][side] = record;
          break;
        }
        Branch::Node(next) => next,
        Branch::Nothing => {
          let next = nodes.len();
          nodes.push([Branch::Nothing; 2]);
          nodes[node][side] = Branch::Node(next);
          next
        }
        Branch::Record(_) => panic!("{network} overlaps another network"),
      };
    }
  }

  let mut out = Vec::new();
  for branch in nodes.iter().flatten() {
    let value = match branch {
      Branch::Nothing => nodes.len(),
      Branch::Node(node) => *node,
      // an offset counts from the 16 zero bytes between the tree and the records
      Branch::Record(offset) => nodes.len() + 16 + offset,
    };
    out.extend(&u32::try_from(value).unwrap().to_be_bytes()[1..]);
  }
  out.extend([0; 16]);
  out.extend(records);
  out.extend(b"\xab\xcd\xefMaxMind.com");
  map(&mut out, 9);
  text(&mut out, "node_count");
  uint32(&mut out, u32::try_from(nodes.len()).unwrap());
  text(&mut out, "record_size");
  uint16(&mut out, 24);
  text(&mut out, "ip_version");
  uint16(&mut out, 6);
  text(&mut out, "database_type");
  text(&mut out, "Test-Country");
  text(&mut out, "languages");
  // an array, whose type goes in a second byte
  out.extend([0, 4]);
  text(&mut out, "binary_format_major_version");
  uint16(&mut out, 2);
  text(&mut out, "binary_format_minor_version");
  uint16(&mut out, 0);
  text(&mut out, "build_epoch");
  // a 64-bit number of four bytes: 2026-12-01
  out.extend([4, 2]);
  out.extend(1_796_083_200_u32.to_be_bytes());
  text(&mut out, "description");
  map(&mut out, 1);
  text(&mut out, "en");
  text(&mut out, "test");
  out
}

fn map(out: &mut Vec<u8>, entries: u8) {
  out.push(7 << 5 | entries);
}

fn text(out: &mut Vec<u8>, text: &str) {
  let length = u8::try_from(text.len()).unwrap();
  assert!(length < 29, "a longer text takes a length of its own");
  out.push(2 << 5 | length);
  out.extend(text.as_bytes());
}

fn uint16(out: &mut Vec<u8>, value: u16) {
  out.push(5 << 5 | 2);
  out.extend(value.to_be_bytes());
}

fn uint32(out: &mut Vec<u8>, value: u32) {
  out.push(6 << 5 | 4);
  out.extend(value.to_be_bytes());
}
