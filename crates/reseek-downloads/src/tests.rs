//! The engine on its own, not connected: a cancel or a resume that loses its race, a folder
//! download's filters, the gauges, the resume of what a stop interrupted, the places a peer
//! sends on its own, a job left by a file enqueued again in another, a reorder of the local
//! queue written, and the wait for a turn after a try that left its state behind.

use std::time::Duration;

use api_types::jobs::{JobEnding, JobKind, JobStarter, JobState};
use api_types::transfers::{TransferOutcome, TransferStates};
use reseek_config::safety::Os;
use reseek_core::wording::CANCELED;
use reseek_jobs::NewJob;
use reseek_transfer_records::cleanup::{end_unfinished, take_resumable};
use reseek_transfer_records::state::State;
use reseek_transfer_records::{Record, store};
use uuid::Uuid;

use crate::harness::{Harness, downloads};
use crate::{FileRequest, Group, incomplete_path};

fn done(username: &str, filename: &str) -> Record {
  let mut record = Record::download(username, filename, 3);
  record.state = State::Completed(TransferOutcome::Succeeded);
  record.ended_at = Some(chrono::Utc::now());
  record
}

/// Lists the download job `job` in the jobs list, as an enqueue does.
async fn listed_job(harness: &Harness, job: Uuid, name: &str) {
  let new = NewJob {
    id: job,
    ..NewJob::running(JobKind::Download, name, JobStarter::you())
  };
  harness.jobs.create(new).await.unwrap();
}

/// The job `job` as the jobs list has it: its state and how it ended.
async fn job_now(harness: &Harness, job: Uuid) -> (JobState, Option<JobEnding>) {
  let listed = harness.jobs.get(job).await.unwrap().unwrap();
  (listed.state, listed.ending)
}

/// Reads the download `id` until `done` holds for it, for ten seconds at most.
async fn read_until(harness: &Harness, id: Uuid, done: impl Fn(&Record) -> bool) -> Record {
  for _ in 0..1000 {
    let record = harness.read(id).await;
    if done(&record) {
      return record;
    }
    tokio::time::sleep(Duration::from_millis(10)).await;
  }
  panic!("the download never came to the state asked for");
}

/// The id of the download of `filename` still in the listings.
async fn listed(harness: &Harness, filename: &str) -> Uuid {
  let filename = filename.to_string();
  harness
    .transfers
    .read(move |conn| {
      conn.query_row(
        "SELECT Id FROM Transfers WHERE Filename = ?1 AND Removed = 0",
        [filename],
        |row| row.get::<_, String>(0),
      )
    })
    .await
    .unwrap()
    .parse()
    .unwrap()
}

/// Writes `bytes` of alice's `filename` where its download keeps it until it has arrived.
fn incomplete_file(harness: &Harness, filename: &str, bytes: usize) {
  let (incomplete, _) =
    incomplete_path(&harness.paths.incomplete, "alice", filename, Os::CURRENT).unwrap();
  std::fs::create_dir_all(incomplete.parent().unwrap()).unwrap();
  std::fs::write(&incomplete, vec![0; bytes]).unwrap();
}

/// A cancel reads a download no task runs, a task completes the download, and then the cancel
/// writes: the download keeps how it ended and the cancel answers that it had completed.
#[tokio::test]
async fn a_cancel_that_loses_the_race_to_completion_says_the_download_completed() {
  let harness = downloads("").await;
  let mut finished = done("alice", "a.flac");
  finished.local_path = Some("/music/a.flac".into());
  harness.insert(&finished).await;
  let mut stale = Record::download("alice", "a.flac", 3);
  stale.id = finished.id;
  stale.state = State::InProgress;
  let canceled = harness
    .downloads
    .cancel_unrun(stale, false, CANCELED)
    .await
    .unwrap();
  assert!(!canceled);
  let kept = harness.read(finished.id).await;
  assert_eq!(
    kept.state.kind(),
    TransferStates::Completed(TransferOutcome::Succeeded)
  );
  assert_eq!(kept.local_path.as_deref(), Some("/music/a.flac"));
}

#[tokio::test]
async fn a_folder_download_skips_the_files_the_filters_match_before_asking_its_user() {
  let harness = downloads("").await;
  let group = |names: &[&str]| Group {
    username: "alice".into(),
    files: names
      .iter()
      .map(|name| FileRequest {
        filename: format!("@@a\\Album\\{name}"),
        size: 1,
        position: None,
      })
      .collect(),
    destination: None,
    folder: None,
    search_id: None,
  };
  let kept = ["Thumbs.db.flac", "01 desktop.ini.mp3", "exe.flac"];
  let mut groups = vec![group(&["setup.EXE", "Thumbs.db", ".DS_Store"])];
  groups.extend(kept.map(|name| group(&[name])));
  let mut results = harness
    .downloads
    .enqueue(Uuid::new_v4(), groups, true)
    .await
    .into_iter();
  let enqueued = results
    .next()
    .unwrap()
    .expect("nothing left to ask alice for");
  assert!(enqueued.enqueued.is_empty());
  let skipped: Vec<&str> = enqueued.failed.iter().map(|f| f.message.as_str()).collect();
  assert_eq!(skipped, ["Skipped: Filtered"; 3]);
  // a file the filters pass goes on to ask alice, which the missing server refuses
  for (name, result) in kept.iter().zip(results) {
    let refused = result.err().unwrap_or_else(|| panic!("{name} is skipped"));
    assert!(refused.is_unavailable(), "{name} is downloaded");
  }
}

#[tokio::test]
async fn the_gauges_count_the_downloads_waiting_here_but_not_the_paused_ones() {
  let harness = downloads("").await;
  let with = |username: &str, state: TransferStates, paused: bool| {
    let mut record = Record::download(username, &format!("{username}.flac"), 100);
    record.state = State::of(state);
    record.paused = paused;
    record
  };
  for record in [
    with("alice", TransferStates::QueuedLocally, false),
    with("bob", TransferStates::QueuedRemotely, false),
    with("carol", TransferStates::QueuedLocally, true),
    with("dave", TransferStates::InProgress, false),
    done("erin", "e.flac"),
  ] {
    harness.insert(&record).await;
  }
  let (queued, in_progress) = harness.downloads.tallies().await.unwrap();
  assert_eq!(queued, (2, 2, 200));
  assert_eq!(in_progress, (1, 1, 100));
}

#[tokio::test]
async fn an_interrupted_download_whole_here_is_moved_though_its_user_cannot_be_reached() {
  let harness = downloads("").await;
  let job = Uuid::new_v4();
  listed_job(&harness, job, "Album from alice").await;
  let mut arrived = Record::download("alice", "@@a\\Album\\1.flac", 10);
  arrived.job_id = Some(job);
  let mut partial = Record::download("alice", "@@a\\Album\\2.flac", 10);
  partial.job_id = Some(job);
  for (record, bytes) in [(&arrived, 10), (&partial, 4)] {
    harness.insert(record).await;
    incomplete_file(&harness, &record.filename, bytes);
  }
  end_unfinished(&harness.transfers).await.unwrap();

  // the engine is not connected, so alice cannot be reached
  harness.downloads.resume().await;
  let id = listed(&harness, "@@a\\Album\\1.flac").await;
  assert_ne!(id, arrived.id, "enqueued again as a new download");
  let moved = read_until(&harness, id, |r| r.local_path.is_some()).await;
  assert_eq!(
    moved.state.kind(),
    TransferStates::Completed(TransferOutcome::Succeeded)
  );
  assert_eq!(
    listed(&harness, "@@a\\Album\\2.flac").await,
    partial.id,
    "the partial one waits for its user"
  );
}

/// A resume reads a paused download, a cancel ends it, and then the resume writes: the
/// download stays canceled, so the resume answers that it failed and starts no task. The
/// writes reach the one writer in the order the test queues them; the read goes to a reader.
#[tokio::test]
async fn a_resume_that_loses_the_race_to_a_cancel_fails_and_starts_no_task() {
  let harness = downloads("").await;
  let mut paused = Record::download("alice", "a.flac", 10);
  paused.paused = true;
  harness.insert(&paused).await;
  let id = paused.id;
  // the writer is held while the cancel's write queues for it and then the resume reads the
  // paused row and queues its save, so the cancel ends the row before the resume writes
  let (release, released) = std::sync::mpsc::channel::<()>();
  let (holding, held) = tokio::sync::oneshot::channel();
  let transfers = harness.transfers.clone();
  let hold = tokio::spawn(async move {
    transfers
      .write(move |_| {
        holding.send(()).unwrap();
        released.recv().unwrap();
        Ok(())
      })
      .await
  });
  held.await.unwrap();
  let (queuing, queued) = tokio::sync::oneshot::channel();
  let transfers = harness.transfers.clone();
  let canceling = tokio::spawn(async move {
    // the write takes its place in the writer's queue at its first poll, before this task
    // gives way, and the test runs on this one thread, so the test resumes after it
    queuing.send(()).unwrap();
    transfers
      .write(move |conn| {
        let state = TransferStates::Completed(TransferOutcome::Cancelled);
        store::end_unless_ended(conn, id, state, chrono::Utc::now(), CANCELED)
      })
      .await
  });
  queued.await.unwrap();
  let downloads = harness.downloads.clone();
  let resuming = tokio::spawn(async move { downloads.resume_paused(vec![id]).await });
  // the resume puts in the download's handle and queues its save in one go, after its read
  let saving = tokio::time::timeout(Duration::from_secs(5), async {
    while !reseek_shares::lock(&harness.downloads.in_flight).contains_key(&id) {
      tokio::task::yield_now().await;
    }
  })
  .await;
  assert!(saving.is_ok(), "the resume never got to its save");
  release.send(()).unwrap();
  let outcomes = resuming.await.unwrap();
  hold.await.unwrap().unwrap();
  assert!(canceling.await.unwrap().unwrap());
  assert!(
    matches!(outcomes[..], [Err(ref failed)] if failed.id == id),
    "{outcomes:?}"
  );
  assert!(!reseek_shares::lock(&harness.downloads.in_flight).contains_key(&id));
  assert_eq!(
    harness.read(id).await.state.kind(),
    TransferStates::Completed(TransferOutcome::Cancelled)
  );
}

#[tokio::test]
async fn a_resume_while_logged_out_leaves_the_interrupted_downloads_for_the_next_login() {
  let harness = downloads("").await;
  let job = Uuid::new_v4();
  listed_job(&harness, job, "Album from alice").await;
  let mut interrupted = Record::download("alice", "@@a\\Album\\1.flac", 10);
  interrupted.job_id = Some(job);
  harness.insert(&interrupted).await;
  end_unfinished(&harness.transfers).await.unwrap();

  // the engine is not connected, so nothing can be enqueued
  harness.downloads.resume().await;
  let left = take_resumable(&harness.transfers).await.unwrap();
  let files: Vec<&str> = left
    .get(&job)
    .into_iter()
    .flatten()
    .flat_map(|group| &group.files)
    .map(|file| file.filename.as_str())
    .collect();
  assert_eq!(files, ["@@a\\Album\\1.flac"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn places_a_peer_sends_on_its_own_are_kept_in_the_order_sent() {
  let harness = downloads("").await;
  let queued = |filename: &str| {
    let mut record = Record::download("alice", filename, 10);
    record.state = State::QueuedRemotely {
      place_in_queue: None,
    };
    record
  };
  let (sent_often, sent_last) = (queued("a.flac"), queued("b.flac"));
  harness.insert(&sent_often).await;
  harness.insert(&sent_last).await;
  let downloads = &harness.downloads;
  for place in 1..=20 {
    downloads
      .place_sent("alice".into(), "a.flac".into(), place)
      .await;
  }
  downloads
    .place_sent("alice".into(), "b.flac".into(), 7)
    .await;
  read_until(&harness, sent_last.id, |r| r.place_in_queue() == Some(7)).await;
  assert_eq!(harness.read(sent_often.id).await.place_in_queue(), Some(20));
}

#[tokio::test]
async fn a_file_enqueued_again_in_another_job_ends_the_job_it_waited_in_canceled() {
  let harness = downloads("").await;
  let filename = "@@a\\Album\\1.flac";
  // interrupted in a job and resumed while logged out, so it waits for a login
  let waited_in = Uuid::new_v4();
  listed_job(&harness, waited_in, "Album from alice").await;
  let mut interrupted = Record::download("alice", filename, 10);
  interrupted.job_id = Some(waited_in);
  harness.insert(&interrupted).await;
  end_unfinished(&harness.transfers).await.unwrap();
  harness.downloads.resume().await;
  assert_eq!(
    job_now(&harness, waited_in).await,
    (JobState::Running, None)
  );
  // whole here now, so the new job needs nothing of alice, who cannot be reached
  incomplete_file(&harness, filename, 10);
  let again = Group {
    username: "alice".into(),
    files: vec![FileRequest {
      filename: filename.into(),
      size: 10,
      position: None,
    }],
    destination: None,
    folder: None,
    search_id: None,
  };
  let results = harness
    .downloads
    .enqueue(Uuid::new_v4(), vec![again], false)
    .await;
  assert_eq!(results[0].as_ref().unwrap().enqueued.len(), 1);
  assert_eq!(
    job_now(&harness, waited_in).await,
    (JobState::Ended, Some(JobEnding::Canceled))
  );
}

#[tokio::test]
async fn a_reorder_of_the_local_queue_is_written_to_the_database() {
  let harness = downloads("").await;
  let downloads = &harness.downloads;
  // waiting in the local queue for a request none of whose files may take a turn
  let request = downloads.starts.request();
  let mut ids = Vec::new();
  // kept to the end, as the tasks that wait would be
  let mut _waiting = Vec::new();
  for name in ["1.flac", "2.flac", "3.flac"] {
    let record = Record::download("alice", &format!("@@a\\Album\\{name}"), 10);
    harness.insert(&record).await;
    let position = harness.read(record.id).await.queue_position.unwrap();
    let wait = downloads
      .starts
      .wait(record.id, "alice", position, Some((request, 0)));
    _waiting.push(wait);
    ids.push(record.id);
  }
  assert_eq!(downloads.queue_order(), ids);

  // as the API's reorder moves them
  let moved = downloads.move_queued(&[ids[2]], Some(ids[0])).await;
  assert_eq!(moved, [ids[2]]);
  let mut stored = Vec::new();
  for id in &ids {
    stored.push((harness.read(*id).await.queue_position.unwrap(), *id));
  }
  stored.sort_by(|a, b| a.0.total_cmp(&b.0));
  let order: Vec<Uuid> = stored.into_iter().map(|(_, id)| id).collect();
  assert_eq!(
    order,
    [ids[2], ids[0], ids[1]],
    "a restart reads the new order"
  );
}

/// A try stopped because its user went offline ends with its record in the state it reached.
/// When the user is back before the task looks, nothing writes the wait for them, so the wait
/// for the next turn does: the download reads as waiting here, and the states of its next try
/// follow from there.
#[tokio::test]
async fn a_download_waiting_for_its_turn_after_a_stopped_try_reads_as_waiting_here() {
  let harness = downloads("").await;
  let mut record = Record::download("alice", "@@a\\1.flac", 10);
  record.state = State::QueuedRemotely {
    place_in_queue: Some(3),
  };
  harness.insert(&record).await;
  let position = harness.read(record.id).await.queue_position.unwrap();
  let never = tokio_util::sync::CancellationToken::new();
  let turn = harness
    .downloads
    .next_turn(&mut record, position, &never)
    .await;
  assert!(turn.is_some(), "a slot is free");
  let stored = harness.read(record.id).await;
  assert_eq!(stored.state, State::WAITING);
  let id = record.id;
  let history = harness
    .transfers
    .read(move |conn| store::history(conn, id))
    .await
    .unwrap();
  let last = history.last().map(|change| change.state);
  assert_eq!(last, Some(TransferStates::QueuedLocally));
}
