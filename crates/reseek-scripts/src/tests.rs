use super::*;

#[test]
fn a_script_runs_on_its_types_and_wildcards_but_never_on_its_own_record() {
  let on = |names: &[&str]| names.iter().map(ToString::to_string).collect::<Vec<_>>();
  assert!(runs_on(
    &on(&["downloadFileComplete"]),
    EventType::DownloadFileComplete
  ));
  assert!(!runs_on(
    &on(&["downloadFileComplete"]),
    EventType::DownloadFileFailed
  ));
  assert!(
    !runs_on(
      &on(&["DownloadFileComplete"]),
      EventType::DownloadFileComplete
    ),
    "a type is named as it is written"
  );
  for wildcard in ["any", "ALL", "*"] {
    assert!(runs_on(&on(&[wildcard]), EventType::Noop));
    assert!(!runs_on(&on(&[wildcard]), EventType::ScriptRunCompleted));
  }
  assert!(
    !runs_on(&on(&[]), EventType::Noop),
    "an empty list never runs"
  );
}

/// A run of nothing for the event numbered `n`.
fn job(n: u32) -> Job {
  Job {
    name: "busy".into(),
    script: Box::default(),
    record: Arc::new(EventRecord {
      id: uuid::Uuid::from_u128(n.into()),
      raised_at: chrono::Utc::now(),
      event: Event::Noop(api_types::events::NoFields { version: 0 }),
    }),
  }
}

#[test]
fn a_full_queue_drops_the_oldest_run() {
  let queue = Queue::default();
  for n in 0..=WAITING as u32 {
    assert!(queue.push(job(n)).is_ok());
  }
  // the run numbered 0 is gone, and every later one is run in its turn
  for n in 1..=WAITING as u32 {
    assert!(
      matches!(queue.next(), Next::Run(job) if job.record.id == uuid::Uuid::from_u128(n.into())),
      "run {n}"
    );
  }
  assert!(matches!(queue.next(), Next::Wait));
}

#[test]
fn a_closed_queue_takes_its_script_back_until_its_task_ends() {
  let queue = Queue::holding(job(1));
  queue.close();
  assert!(
    queue.push(job(2)).is_ok(),
    "added back before its task ended"
  );
  for n in [1, 2] {
    assert!(matches!(queue.next(), Next::Run(job) if job.record.id == uuid::Uuid::from_u128(n)));
  }
  assert!(
    matches!(queue.next(), Next::Wait),
    "open again, so its task waits"
  );
  queue.close();
  assert!(matches!(queue.next(), Next::End));
  assert!(queue.ended());
  assert!(
    queue.push(job(3)).is_err(),
    "a queue whose task ended takes no run"
  );
}
