//! Blocking: the name patterns, the networks, the countries, the refusal reason, the blocklist file
//! and the default scopes.

use api_types::users::blocking::BlockScope;

use super::Report;
use super::blocklist::{UNDETECTED, detect_file};
use super::fields::{cidr, country_code, is_regex, refusal_reason};
use super::paths::readable_file;
use crate::{Blocking, Blocklist};

pub(super) fn check(blocking: &Blocking, case_sensitive: bool, report: &mut Report) {
  for pattern in &blocking.patterns {
    if !is_regex(pattern, case_sensitive) {
      report.add(
        "blocking.patterns",
        format!("The pattern '{pattern}' is not a valid regular expression."),
      );
    }
  }
  for network in &blocking.networks {
    report.check("blocking.networks", cidr(network));
  }
  for code in &blocking.countries {
    report.check(
      "blocking.countries",
      country_code("blocking.countries", code),
    );
  }
  let key = "blocking.refusal_reason";
  report.check(key, refusal_reason(key, &blocking.refusal_reason));
  check_blocklist(&blocking.blocklist, report);
  for scope in &blocking.default_scopes {
    if let Err(message) = scope.parse::<BlockScope>() {
      report.add("blocking.default_scopes", message);
    }
  }
}

fn check_blocklist(blocklist: &Blocklist, report: &mut Report) {
  let key = "blocking.blocklist.file";
  match &blocklist.file {
    Some(file) => match readable_file(key, file) {
      Err(message) => report.add(key, message),
      Ok(()) if blocklist.enabled => {
        // a file that cannot be read was refused by the readable check above
        if detect_file(file).ok().flatten().is_none() {
          report.add(key, UNDETECTED);
        }
      }
      Ok(()) => {}
    },
    None if blocklist.enabled => report.add(
      key,
      format!("The field blocking.blocklist.enabled is true, but no {key} has been specified."),
    ),
    None => {}
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn problems(blocking: &Blocking) -> Vec<(String, String)> {
    let mut report = Report::default();
    check(blocking, false, &mut report);
    report.0.into_iter().map(|i| (i.key, i.message)).collect()
  }

  #[test]
  fn a_country_is_a_two_letter_code_in_either_case() {
    let blocking = Blocking {
      countries: ["SE", "no", "SWE", "S1"].map(String::from).into(),
      ..Blocking::default()
    };
    let refused = |code: &str| {
      let message =
        format!("The country '{code}' in blocking.countries is not a two-letter country code.");
      ("blocking.countries".to_string(), message)
    };
    assert_eq!(problems(&blocking), [refused("SWE"), refused("S1")]);
  }

  #[test]
  fn an_enabled_blocklist_needs_a_detectable_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut blocking = Blocking::default();
    blocking.blocklist.enabled = true;
    assert_eq!(
      problems(&blocking)[0].1,
      "The field blocking.blocklist.enabled is true, but no blocking.blocklist.file has been \
       specified."
    );
    let file = dir.path().join("list.txt");
    std::fs::write(&file, "# nothing but words\nhello\n").unwrap();
    blocking.blocklist.file = Some(file.clone());
    assert_eq!(problems(&blocking)[0].1, UNDETECTED);
    std::fs::write(&file, "1.2.4.0/24\n").unwrap();
    assert!(problems(&blocking).is_empty());
  }
}
