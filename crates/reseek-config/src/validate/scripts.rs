//! The user's scripts: the events they run on and how each is started.

use api_types::events::EventType;

use super::Report;
use crate::{Integrations, Script, WILDCARDS};

const KEY: &str = "integrations.scripts";

pub(super) fn check(integrations: &Integrations, report: &mut Report) {
  for (name, script) in &integrations.scripts {
    check_script(name, script, report);
  }
}

fn check_script(name: &str, script: &Script, report: &mut Report) {
  let entry = &format!("{KEY}.{name}");
  let on = format!("{entry}.on");
  if script.on.iter().any(|event| event.trim().is_empty()) {
    report.add(
      entry,
      format!("The field {on} contains one or more null or empty values."),
    );
  }
  // a script's own record runs no script, so naming it would never run one
  let types: Vec<&str> = EventType::ALL
    .iter()
    .filter(|&&kind| kind != EventType::ScriptRunCompleted)
    .map(|kind| kind.name())
    .collect();
  let known = |event: &str| {
    types.contains(&event)
      || WILDCARDS
        .iter()
        .any(|wildcard| wildcard.eq_ignore_ascii_case(event))
  };
  if script
    .on
    .iter()
    .any(|event| !event.trim().is_empty() && !known(event))
  {
    report.add(
      entry,
      format!(
        "Each element of the field {on} must be one of the wildcards {} in any case, or one \
         of the event types {}.",
        WILDCARDS.join(", "),
        types.join(", ")
      ),
    );
  }
  let set = |value: &Option<String>| value.as_deref().is_some_and(|v| !v.trim().is_empty());
  let run = &script.run;
  if set(&run.command) == set(&run.executable) {
    report.add(
      entry,
      format!(
        "Script '{name}': Exactly one of the fields Command and Executable must be specified. \
         To use the system shell, omit 'executable'. To use another executable, omit 'command' \
         and specify either 'args' or 'arglist'."
      ),
    );
  }
  if set(&run.args) && run.arglist.is_some() {
    report.add(
      entry,
      format!(
        "Script '{name}': Only one of the fields Args and Arglist may be specified. Specify \
         'args' to write a single quoted string, or 'arglist' to have reseek handle the quoting."
      ),
    );
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::ScriptRun;

  fn problems(script: Script) -> Vec<String> {
    let mut integrations = Integrations::default();
    integrations.scripts.insert("notify".into(), script);
    let mut report = Report::default();
    check(&integrations, &mut report);
    report.0.into_iter().map(|i| i.message).collect()
  }

  fn command(on: &[&str]) -> Script {
    Script {
      on: on.iter().map(|e| e.to_string()).collect(),
      run: ScriptRun {
        command: Some("echo hi".into()),
        ..ScriptRun::default()
      },
      ..Script::default()
    }
  }

  #[test]
  fn events_are_type_names_as_written_or_wildcards_in_any_case() {
    assert!(problems(command(&["downloadFileComplete", "All", "any", "*"])).is_empty());
    assert_eq!(problems(command(&["**"])).len(), 1);
    assert!(problems(command(&[])).is_empty(), "never runs");
    let found = problems(command(&["DownloadFinished", ""]));
    assert_eq!(found.len(), 2);
    assert!(found[0].ends_with("contains one or more null or empty values."));
    assert!(found[1].contains(
      "wildcards Any, All, * in any case, or one of the event types downloadFileComplete"
    ));
    assert_eq!(
      problems(command(&["DownloadFileComplete"])).len(),
      1,
      "a type is named as it is written"
    );
    assert_eq!(problems(command(&["None"])).len(), 1, "None never matches");
    assert_eq!(
      problems(command(&["scriptRunCompleted"])).len(),
      1,
      "a run's record runs no script"
    );
  }

  #[test]
  fn a_script_runs_one_command_or_one_program() {
    let neither = Script::default();
    assert_eq!(problems(neither).len(), 1);
    let mut both = command(&[]);
    both.run.executable = Some("/bin/sh".into());
    assert_eq!(problems(both).len(), 1);
    let mut program = Script::default();
    program.run.executable = Some("/usr/bin/notify".into());
    program.run.args = Some("--quiet".into());
    program.run.arglist = Some(Vec::new());
    let found = problems(program);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("Only one of the fields Args and Arglist"));
  }
}
