//! The command line: the commands that run and exit, the values read before the
//! configuration exists, and every other flag handed to the configuration as it was given.
//!
//! A flag's value follows it (`--http-port 5030`) or is attached with `=` (`--http-port=5030`);
//! a boolean flag takes no following value, so `--debug` is true and `--debug=false` false.
//! Short boolean flags may be grouped (`-nx`), and the last one may take a value attached with
//! `=` (`-nd=false`). A list flag is repeated for each element. A flag no option has is passed
//! on when it stands alone or has its value attached, so the configuration warns about it; one
//! followed by a separate word is refused.

mod commands;
mod completions;
mod help;
mod man;

use std::ffi::OsString;
use std::path::PathBuf;

use cascade::{Kind, Schema};

pub use commands::{generate_cert, generate_secret, hash_password};
pub use completions::completions;
pub use help::{banner, envars, help};
pub use man::man;

/// What the command line asks for.
#[derive(Debug, PartialEq)]
pub enum Command {
  /// run the daemon
  Run(Invocation),
  /// print the version and exit
  Version,
  /// print the flags, the environment variables, or both, and exit
  Help {
    /// print the flags
    flags: bool,
    /// print the environment variables
    envars: bool,
    /// leave out the banner
    no_logo: bool,
  },
  /// write a self-signed certificate as PKCS#12 and exit
  GenerateCert {
    /// where to write it, `reseek.pfx` in the working directory when not given
    path: Option<PathBuf>,
  },
  /// print a random secret of this many bytes and exit
  GenerateSecret {
    /// how many random bytes
    length: usize,
  },
  /// read a password and print its argon2id hash
  HashPassword,
  /// print the completions of a shell
  Completions(Shell),
  /// print the manual page
  Man,
}

/// The command that prints a password's hash, given as the only argument.
pub const HASH_PASSWORD: &str = "hash-password";
/// The command that prints a shell's completions, given with the shell's name.
pub const COMPLETIONS: &str = "completions";
/// The command that prints the manual page, given as the only argument.
pub const MAN: &str = "man";

/// A shell the program writes completions for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
  /// GNU bash
  Bash,
  /// the Z shell
  Zsh,
  /// the friendly interactive shell
  Fish,
}

impl Shell {
  /// The shells' names, as `completions` takes them.
  pub const NAMES: [&str; 3] = ["bash", "zsh", "fish"];

  fn named(name: &str) -> Option<Self> {
    match name {
      "bash" => Some(Self::Bash),
      "zsh" => Some(Self::Zsh),
      "fish" => Some(Self::Fish),
      _ => None,
    }
  }
}

/// What the daemon is started with.
#[derive(Debug, Default, PartialEq)]
pub struct Invocation {
  /// the application directory, from `--app-dir` or `RESEEK_APP_DIR`, made absolute
  pub app_dir: Option<PathBuf>,
  /// the configuration files, from `--config`/`--config-file` or `RESEEK_CONFIG`, in the
  /// order they apply
  pub config_files: Vec<PathBuf>,
  /// every other flag as `(long flag, value)`, in the order given
  pub flags: Vec<(String, String)>,
  /// whether a supervisor restarts the daemon when it exits for a restart, from
  /// `--supervised`; `None` to tell from the environment
  pub supervised: Option<bool>,
}

/// A command line that cannot be understood; printed as `Invalid command line input: ...`.
#[derive(Debug, PartialEq, thiserror::Error)]
#[error("Invalid command line input: {0}")]
pub struct UsageError(pub String);

/// The fewest and most bytes `--generate-secret` makes.
const SECRET_LENGTHS: std::ops::RangeInclusive<usize> = 16..=255;

/// A flag of the command line itself, not an option.
#[derive(Clone, Copy, PartialEq)]
enum Bootstrap {
  AppDir,
  Config,
  Version,
  Help,
  Envars,
  GenerateCert,
  GenerateSecret,
  Supervised,
}

/// A flag of the command line itself: its short form, long form, the value it takes and help.
type BootstrapFlag = (
  Bootstrap,
  Option<char>,
  &'static str,
  Option<&'static str>,
  &'static str,
);

/// The command line's own flags.
const BOOTSTRAP: &[BootstrapFlag] = &[
  (
    Bootstrap::Version,
    Some('v'),
    "--version",
    None,
    "Prints the version and exits.",
  ),
  (
    Bootstrap::Help,
    Some('h'),
    "--help",
    None,
    "Prints the command-line flags and exits.",
  ),
  (
    Bootstrap::Envars,
    Some('e'),
    "--envars",
    None,
    "Prints the environment variables and exits.",
  ),
  (
    Bootstrap::GenerateCert,
    Some('g'),
    "--generate-cert",
    Some("path"),
    "Writes a self-signed PKCS#12 certificate to the given path, or to reseek.pfx, prints its \
     password and exits.",
  ),
  (
    Bootstrap::GenerateSecret,
    None,
    "--generate-secret",
    Some("int"),
    "Prints a random secret of this many bytes, from 16 to 255, and exits.",
  ),
  (
    Bootstrap::AppDir,
    Some('a'),
    "--app-dir",
    Some("path"),
    "Directory that holds the configuration, data, cache and logs.",
  ),
  (
    Bootstrap::Supervised,
    None,
    "--supervised",
    None,
    "Exits with code 75 on a restart request, so that a supervisor such as systemd restarts the \
     process. `--supervised=false` restarts in place instead. On by default under systemd and as \
     the first process of a container.",
  ),
  (
    Bootstrap::Config,
    Some('c'),
    "--config",
    Some("path"),
    "Configuration file to use instead of config.toml in the configuration directory. Repeat for \
     more files. Later files take precedence.",
  ),
];

/// A second spelling of `--config`.
const CONFIG_FILE: &str = "--config-file";

/// One flag the parser recognized.
enum Flag<'a> {
  Bootstrap(Bootstrap, bool),
  Option(&'a cascade::Field),
}

/// Reads the command line (without the program name) and the bootstrap environment variables.
pub fn parse(
  args: impl IntoIterator<Item = OsString>,
  env: impl Fn(&str) -> Option<OsString>,
  schema: &Schema,
) -> Result<Command, UsageError> {
  let args: Vec<String> = args
    .into_iter()
    .map(|a| {
      a.into_string()
        .map_err(|a| UsageError(format!("`{}` is not UTF-8", a.to_string_lossy())))
    })
    .collect::<Result<_, _>>()?;
  if let Some(command) = word_command(&args) {
    return command;
  }
  let mut invocation = Invocation::default();
  let mut seen: Vec<(Bootstrap, Option<String>)> = Vec::new();
  // the flag the previous token ended with, when no option has it and no value was attached
  let mut unknown: Option<String> = None;
  let mut i = 0;
  while i < args.len() {
    let token = &args[i];
    i += 1;
    let after_unknown = unknown.take();
    if token == "--" {
      if let Some(operand) = args.get(i) {
        return Err(UsageError(format!("unexpected argument `{operand}`")));
      }
      break;
    }
    if let Some(long) = token.strip_prefix("--") {
      let (name, attached) = match long.split_once('=') {
        Some((name, value)) => (format!("--{name}"), Some(value.to_string())),
        None => (token.clone(), None),
      };
      match lookup_long(&name, schema) {
        Some(flag) => {
          let next = (attached.is_none()).then(|| args.get(i)).flatten();
          let (value, consumed) = value_for(&flag, &name, attached, next)?;
          i += usize::from(consumed);
          record(flag, &name, value, &mut invocation, &mut seen);
        }
        None => {
          if attached.is_none() {
            unknown = Some(name.clone());
          }
          invocation
            .flags
            .push((name, attached.unwrap_or_else(|| "true".to_string())));
        }
      }
      continue;
    }
    if let Some(shorts) = token.strip_prefix('-').filter(|s| !s.is_empty()) {
      let chars = shorts.char_indices();
      for (at, c) in chars {
        let display = format!("-{c}");
        let rest = &shorts[at + c.len_utf8()..];
        let Some(flag) = lookup_short(c, schema) else {
          if rest.is_empty() {
            unknown = Some(display.clone());
          }
          invocation.flags.push((display, "true".to_string()));
          continue;
        };
        if !takes_value(&flag) {
          // a boolean read as `-d=false` takes the rest of the token, as `--debug=false` does
          let attached = rest.strip_prefix('=');
          if let Some(value) = attached
            && value != "true"
            && value != "false"
          {
            return Err(UsageError(format!(
              "`{display}` is true or false, not `{value}`"
            )));
          }
          let (value, _) = value_for(&flag, &display, attached.map(str::to_string), None)?;
          record(flag, &display, value, &mut invocation, &mut seen);
          if attached.is_some() {
            break;
          }
          continue;
        }
        let attached =
          (!rest.is_empty()).then(|| rest.strip_prefix('=').unwrap_or(rest).to_string());
        let next = (attached.is_none()).then(|| args.get(i)).flatten();
        let (value, consumed) = value_for(&flag, &display, attached, next)?;
        i += usize::from(consumed);
        record(flag, &display, value, &mut invocation, &mut seen);
        break;
      }
      continue;
    }
    if let Some(flag) = after_unknown {
      return Err(UsageError(format!("unknown flag `{flag}`")));
    }
    return Err(UsageError(format!(
      "unexpected argument `{token}`; a boolean flag takes its value attached, as in \
       `--debug=false`"
    )));
  }
  command(seen, invocation, env)
}

/// The command a word given first names, with its arguments: `hash-password`, `completions
/// <shell>` or `man`. `None` when the first argument is no such word.
fn word_command(args: &[String]) -> Option<Result<Command, UsageError>> {
  let (word, rest) = args.split_first()?;
  let none = |command| match rest.first() {
    Some(extra) => Err(UsageError(format!(
      "{word} takes no arguments, not `{extra}`"
    ))),
    None => Ok(command),
  };
  let shells = || Shell::NAMES.join(", ");
  Some(match word.as_str() {
    HASH_PASSWORD => none(Command::HashPassword),
    MAN => none(Command::Man),
    COMPLETIONS => match rest {
      [name] => Shell::named(name)
        .map(Command::Completions)
        .ok_or_else(|| UsageError(format!("no completions for `{name}`; one of {}", shells()))),
      _ => Err(UsageError(format!(
        "{COMPLETIONS} takes one shell: {}",
        shells()
      ))),
    },
    _ => return None,
  })
}

/// The command the recognized flags ask for, in the order version, help and environment
/// variables, certificate, secret, then running the daemon.
fn command(
  seen: Vec<(Bootstrap, Option<String>)>,
  mut invocation: Invocation,
  env: impl Fn(&str) -> Option<OsString>,
) -> Result<Command, UsageError> {
  let has = |b: Bootstrap| seen.iter().any(|(s, _)| *s == b);
  let value = |b: Bootstrap| {
    seen
      .iter()
      .rev()
      .find(|(s, _)| *s == b)
      .and_then(|(_, v)| v.clone())
  };
  if has(Bootstrap::Version) {
    return Ok(Command::Version);
  }
  if has(Bootstrap::Help) || has(Bootstrap::Envars) {
    let no_logo = invocation
      .flags
      .iter()
      .any(|(flag, value)| flag == "--no-logo" && value != "false");
    return Ok(Command::Help {
      flags: has(Bootstrap::Help),
      envars: has(Bootstrap::Envars),
      no_logo,
    });
  }
  if has(Bootstrap::GenerateCert) {
    return Ok(Command::GenerateCert {
      path: value(Bootstrap::GenerateCert).map(PathBuf::from),
    });
  }
  if has(Bootstrap::GenerateSecret) {
    let length = value(Bootstrap::GenerateSecret)
      .and_then(|v| v.parse::<usize>().ok())
      .filter(|n| SECRET_LENGTHS.contains(n))
      .ok_or_else(|| {
        UsageError("secret length must be between 16 and 255, inclusive".to_string())
      })?;
    return Ok(Command::GenerateSecret { length });
  }
  if has(Bootstrap::Supervised) {
    invocation.supervised = match value(Bootstrap::Supervised).as_deref() {
      Some("true") => Some(true),
      Some("false") => Some(false),
      Some(other) => {
        return Err(UsageError(format!(
          "--supervised is true or false, not `{other}`"
        )));
      }
      None => None,
    };
  }
  if invocation.app_dir.is_none() {
    invocation.app_dir = env("RESEEK_APP_DIR").map(PathBuf::from);
  }
  // read once against the directory the daemon starts in, so every path derived from it and
  // stored is absolute
  invocation.app_dir = invocation
    .app_dir
    .map(|dir| {
      std::path::absolute(&dir).map_err(|e| {
        UsageError(format!(
          "the application directory `{}` has no absolute path: {e}",
          dir.display()
        ))
      })
    })
    .transpose()?;
  if invocation.config_files.is_empty() {
    invocation.config_files = env("RESEEK_CONFIG")
      .map(PathBuf::from)
      .into_iter()
      .collect();
  }
  Ok(Command::Run(invocation))
}

fn lookup_long<'a>(name: &str, schema: &'a Schema) -> Option<Flag<'a>> {
  if name == CONFIG_FILE {
    return Some(Flag::Bootstrap(Bootstrap::Config, true));
  }
  if let Some((b, _, _, value, _)) = BOOTSTRAP.iter().find(|(_, _, long, _, _)| *long == name) {
    return Some(Flag::Bootstrap(*b, value.is_some()));
  }
  schema
    .fields()
    .iter()
    .find(|f| f.cli.as_deref() == Some(name))
    .map(Flag::Option)
}

fn lookup_short(c: char, schema: &Schema) -> Option<Flag<'_>> {
  if let Some((b, _, _, value, _)) = BOOTSTRAP.iter().find(|(_, short, ..)| *short == Some(c)) {
    return Some(Flag::Bootstrap(*b, value.is_some()));
  }
  schema
    .fields()
    .iter()
    .find(|f| f.short == Some(c))
    .map(Flag::Option)
}

fn takes_value(flag: &Flag<'_>) -> bool {
  match flag {
    Flag::Bootstrap(_, value) => *value,
    Flag::Option(field) => field.kind != Kind::Bool,
  }
}

/// The value of `flag`: the attached one, else the next token when the flag takes one. Returns
/// whether the next token was used. `--generate-cert` takes the next token only when it is not
/// a flag. A flag that turns a boolean off gives `false`, or the opposite of the value attached.
fn value_for(
  flag: &Flag<'_>,
  shown: &str,
  attached: Option<String>,
  next: Option<&String>,
) -> Result<(String, bool), UsageError> {
  if let Flag::Option(field) = flag
    && field.negated
  {
    let off = match attached.as_deref() {
      None | Some("true") => "false",
      Some("false") => "true",
      Some(other) => {
        return Err(UsageError(format!(
          "`{shown}` is true or false, not `{other}`"
        )));
      }
    };
    return Ok((off.to_string(), false));
  }
  if let Some(value) = attached {
    return Ok((value, false));
  }
  if !takes_value(flag) {
    return Ok(("true".to_string(), false));
  }
  let optional = matches!(flag, Flag::Bootstrap(Bootstrap::GenerateCert, _));
  match next {
    Some(next) if !(optional && next.starts_with('-')) => Ok((next.clone(), true)),
    _ if optional => Ok((String::new(), false)),
    _ => Err(UsageError(format!("`{shown}` needs a value"))),
  }
}

fn record(
  flag: Flag<'_>,
  shown: &str,
  value: String,
  invocation: &mut Invocation,
  seen: &mut Vec<(Bootstrap, Option<String>)>,
) {
  match flag {
    Flag::Bootstrap(Bootstrap::AppDir, _) => invocation.app_dir = Some(PathBuf::from(value)),
    Flag::Bootstrap(Bootstrap::Config, _) => invocation.config_files.push(PathBuf::from(value)),
    Flag::Bootstrap(b, _) => seen.push((b, Some(value).filter(|v| !v.is_empty()))),
    Flag::Option(field) => {
      // a short flag is handed on by its long form, which the configuration knows it by
      let long = field.cli.clone().unwrap_or_else(|| shown.to_string());
      invocation.flags.push((long, value));
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::config::Options;

  fn run(args: &[&str]) -> Result<Command, UsageError> {
    let schema = Schema::of::<Options>();
    parse(args.iter().map(OsString::from), |_| None, &schema)
  }

  fn flags(args: &[&str]) -> Vec<(String, String)> {
    match run(args).unwrap() {
      Command::Run(invocation) => invocation.flags,
      other => panic!("{other:?}"),
    }
  }

  fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
      .iter()
      .map(|(f, v)| (f.to_string(), v.to_string()))
      .collect()
  }

  #[test]
  fn supervised_is_a_boolean_left_out_by_default() {
    let supervised = |args: &[&str]| match run(args) {
      Ok(Command::Run(invocation)) => Ok(invocation.supervised),
      Ok(other) => panic!("{other:?}"),
      Err(e) => Err(e),
    };
    assert_eq!(supervised(&[]).unwrap(), None);
    assert_eq!(supervised(&["--supervised"]).unwrap(), Some(true));
    assert_eq!(supervised(&["--supervised=false"]).unwrap(), Some(false));
    assert!(supervised(&["--supervised=maybe"]).is_err());
  }

  #[test]
  fn values_follow_or_attach_and_booleans_take_none() {
    assert_eq!(
      flags(&["--http-port", "5030", "--debug", "-l=1", "--no-https=false"]),
      pairs(&[
        ("--http-port", "5030"),
        ("--debug", "true"),
        ("--http-port", "1"),
        ("--no-https", "false"),
      ])
    );
    assert_eq!(
      flags(&["-nx", "-l5031", "-s", "/a", "--shared", "/b"]),
      pairs(&[
        ("--no-logo", "true"),
        ("--no-start", "true"),
        ("--http-port", "5031"),
        ("--shared", "/a"),
        ("--shared", "/b"),
      ])
    );
    // a short boolean with `=` takes the rest of the token, never more flags of the group
    assert_eq!(
      flags(&["-d=false", "-nd=true"]),
      pairs(&[
        ("--debug", "false"),
        ("--no-logo", "true"),
        ("--debug", "true"),
      ])
    );
    assert_eq!(
      run(&["-d=lse"]).unwrap_err(),
      UsageError("`-d` is true or false, not `lse`".into())
    );
  }

  #[test]
  fn a_flag_that_turns_an_option_off_sets_it_false() {
    assert_eq!(
      flags(&["--slsk-no-port-mapping"]),
      pairs(&[("--slsk-no-port-mapping", "false")])
    );
    assert_eq!(
      flags(&["--slsk-no-port-mapping=false"]),
      pairs(&[("--slsk-no-port-mapping", "true")])
    );
    assert!(run(&["--slsk-no-port-mapping=no"]).is_err());
  }

  #[test]
  fn unknown_flags_are_passed_on_and_stray_words_refused() {
    assert_eq!(
      flags(&["--htp-port=1", "-q"]),
      pairs(&[("--htp-port", "1"), ("-q", "true")])
    );
    assert!(
      run(&["--debug", "false"])
        .unwrap_err()
        .0
        .contains("`false`")
    );
    assert_eq!(
      run(&["--http-port"]).unwrap_err(),
      UsageError("`--http-port` needs a value".into())
    );
    // the word after an unknown flag is its value, which may be a secret, so only the flag is named
    for (args, flag) in [
      (&["--htp-port", "5030"][..], "--htp-port"),
      (&["--slsk-pasword", "hunter2"], "--slsk-pasword"),
      (&["-q", "x"], "-q"),
    ] {
      assert_eq!(
        run(args).unwrap_err(),
        UsageError(format!("unknown flag `{flag}`"))
      );
    }
  }

  #[test]
  fn bootstrap_values_and_commands() {
    let Command::Run(invocation) =
      run(&["-a", "/app", "-c", "/a.toml", "--config-file", "/b.toml"]).unwrap()
    else {
      panic!()
    };
    assert_eq!(invocation.app_dir, Some(PathBuf::from("/app")));
    assert_eq!(
      invocation.config_files,
      [PathBuf::from("/a.toml"), PathBuf::from("/b.toml")]
    );
    assert_eq!(run(&["--help", "-v"]).unwrap(), Command::Version);
    assert_eq!(
      run(&["-h", "--envars", "-n"]).unwrap(),
      Command::Help {
        flags: true,
        envars: true,
        no_logo: true
      }
    );
    assert_eq!(run(&["-g"]).unwrap(), Command::GenerateCert { path: None });
    assert_eq!(
      run(&["--generate-cert", "out.pfx"]).unwrap(),
      Command::GenerateCert {
        path: Some("out.pfx".into())
      }
    );
    assert_eq!(
      run(&["--generate-secret", "32"]).unwrap(),
      Command::GenerateSecret { length: 32 }
    );
    for bad in [["--generate-secret", "15"], ["--generate-secret", "x"]] {
      assert_eq!(
        run(&bad).unwrap_err().to_string(),
        "Invalid command line input: secret length must be between 16 and 255, inclusive"
      );
    }
    assert_eq!(run(&["hash-password"]).unwrap(), Command::HashPassword);
    assert!(run(&["hash-password", "x"]).is_err());
    assert_eq!(
      run(&["completions", "zsh"]).unwrap(),
      Command::Completions(Shell::Zsh)
    );
    for bad in [
      &["completions"][..],
      &["completions", "tcsh"],
      &["completions", "bash", "x"],
    ] {
      assert!(run(bad).is_err(), "{bad:?}");
    }
    assert_eq!(run(&["man"]).unwrap(), Command::Man);
    assert!(run(&["man", "1"]).is_err());
    assert_eq!(
      flags(&["-k", "abc"]),
      pairs(&[("--api-key", "abc")]),
      "-k is the API key, not the secret generator"
    );
  }

  #[test]
  fn a_relative_app_dir_is_read_against_the_working_directory() {
    let Command::Run(invocation) = run(&["-a", "app"]).unwrap() else {
      panic!("not a run");
    };
    let here = std::env::current_dir().unwrap();
    assert_eq!(invocation.app_dir, Some(here.join("app")));
  }

  #[test]
  fn the_environment_gives_the_bootstrap_values_the_command_line_does_not() {
    let schema = Schema::of::<Options>();
    let env = |name: &str| match name {
      "RESEEK_APP_DIR" => Some(OsString::from("/env-app")),
      "RESEEK_CONFIG" => Some(OsString::from("/env.toml")),
      _ => None,
    };
    let Command::Run(invocation) =
      parse(["-a", "/cli-app"].map(OsString::from), env, &schema).unwrap()
    else {
      panic!()
    };
    assert_eq!(invocation.app_dir, Some(PathBuf::from("/cli-app")));
    assert_eq!(invocation.config_files, [PathBuf::from("/env.toml")]);
  }
}
