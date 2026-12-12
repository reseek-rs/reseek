//! The banner and the generated lists of command-line flags and environment variables.

use cascade::{Field, Kind, Schema};
use serde_json::Value;

use super::{BOOTSTRAP, Bootstrap, COMPLETIONS, CONFIG_FILE, HASH_PASSWORD, MAN, Shell};
use reseek_core::version;

/// The startup banner: the name, the version, the license and the build's markers.
pub fn banner() -> String {
  let info = version::info();
  let mut text = format!(
    "\nreseek {}\nA Soulseek client daemon. AGPL-3.0-only (SPDX-License-Identifier: \
     AGPL-3.0-only)\n",
    info.full
  );
  if info.is_development {
    text.push_str("  development build\n");
  }
  if info.is_canary {
    text.push_str("  canary build\n");
  }
  text
}

/// One command-line flag as the help, the man page and the shell completions show it.
pub(super) struct FlagDoc {
  /// the one-letter form, if it has one
  pub short: Option<char>,
  /// the long form, with its `--`
  pub long: String,
  /// what its value is, `None` for a flag that takes none
  pub value: Option<String>,
  /// what it does, on one line
  pub doc: String,
  /// whether it may be given more than once, each time adding a value
  pub repeats: bool,
}

/// Every command-line flag, the command line's own first, then the options' in the order the
/// configuration declares them.
pub(super) fn flags(schema: &Schema) -> Vec<FlagDoc> {
  let mut flags: Vec<FlagDoc> = BOOTSTRAP
    .iter()
    .map(|(flag, short, long, value, doc)| FlagDoc {
      short: *short,
      long: (*long).to_string(),
      value: value.map(str::to_string),
      doc: (*doc).to_string(),
      repeats: *flag == Bootstrap::Config,
    })
    .collect();
  flags.push(FlagDoc {
    short: None,
    long: CONFIG_FILE.to_string(),
    value: Some("path".to_string()),
    doc: "Same as --config.".to_string(),
    repeats: true,
  });
  for field in schema.fields() {
    let Some(long) = &field.cli else {
      continue;
    };
    flags.push(FlagDoc {
      short: field.short,
      long: long.clone(),
      value: (field.kind != Kind::Bool).then(|| value_name(field)),
      doc: if field.negated {
        format!("{} This flag disables it.", described(field))
      } else {
        described(field)
      },
      repeats: matches!(field.kind, Kind::List(_)),
    });
  }
  flags
}

/// Every environment variable an option reads, with the kind of its value and what it does.
pub(super) fn variables(schema: &Schema) -> Vec<(String, String, String)> {
  schema
    .fields()
    .iter()
    .filter_map(|field| {
      let env = field.env.as_ref()?;
      Some((env.clone(), value_name(field), described(field)))
    })
    .collect()
}

/// Every command-line flag, as `--help` prints them.
pub fn help(schema: &Schema) -> String {
  let rows: Vec<(String, String)> = flags(schema)
    .into_iter()
    .map(|flag| {
      let mut item = flag_item(flag.short, &flag.long);
      if let Some(value) = &flag.value {
        item.push_str(&format!(" <{value}>"));
      }
      (item, flag.doc)
    })
    .collect();
  format!(
    "\nusage: reseek [arguments]\n       reseek {HASH_PASSWORD}   prints an argon2id hash of a \
     password read from the terminal, or from stdin, for password_hash\n       reseek \
     {COMPLETIONS} <shell>   prints the shell's completions: {shells}\n       reseek {MAN}   \
     prints the manual page\n\narguments:\n{}",
    table(&rows),
    shells = Shell::NAMES.join(", "),
  )
}

/// Every environment variable an option reads.
pub fn envars(schema: &Schema) -> String {
  let rows: Vec<(String, String)> = variables(schema)
    .into_iter()
    .map(|(env, kind, doc)| (format!("  {env} <{kind}>"), doc))
    .collect();
  format!(
    "\nenvironment variables (arguments and config file have precedence):\n{}",
    table(&rows)
  )
}

fn flag_item(short: Option<char>, long: &str) -> String {
  match short {
    Some(c) => format!("  -{c}|{long}"),
    None => format!("    {long}"),
  }
}

/// The option's help on one line, with its default unless it is a boolean.
fn described(field: &Field) -> String {
  let doc = field.doc.split_whitespace().collect::<Vec<_>>().join(" ");
  if field.kind == Kind::Bool {
    return doc;
  }
  let default = match &field.default {
    Value::Null => "<null>".to_string(),
    Value::String(s) => s.clone(),
    other => other.to_string(),
  };
  format!("{doc} (default: {default})")
}

/// What an option's value is, `path` for a file or directory.
fn value_name(field: &Field) -> String {
  match &field.kind {
    Kind::List(_) if field.path => "path[]".to_string(),
    _ if field.path => "path".to_string(),
    kind => kind_name(kind),
  }
}

fn kind_name(kind: &Kind) -> String {
  match kind {
    Kind::Bool => "bool".to_string(),
    Kind::Integer => "int".to_string(),
    Kind::Float => "float".to_string(),
    Kind::String => "string".to_string(),
    Kind::Duration => "duration".to_string(),
    Kind::Size => "size".to_string(),
    Kind::List(item) => format!("{}[]", kind_name(item)),
    Kind::Map | Kind::Table => "table".to_string(),
  }
}

/// The rows with their items padded to the longest, three spaces, then the help.
fn table(rows: &[(String, String)]) -> String {
  let width = rows.iter().map(|(item, _)| item.len()).max().unwrap_or(0);
  rows
    .iter()
    .map(|(item, doc)| format!("{item:width$}   {doc}\n"))
    .collect()
}
