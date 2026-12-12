//! What lets a file sent unasked in: a file whose download from its sender is unfinished, or
//! was canceled within a day, is refused before any job is made, a sender is held to the files
//! they may send at once even when their offers all come together, and the groups and size
//! the options allow.

use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use api_types::jobs::{JobListQuery, JobStarterKind};
use api_types::transfers::TransferOutcome;
use chrono::Utc;

use super::*;
use crate::harness::{Harness, downloads};

/// Everyone may send files, two at a time.
const EVERYONE: &str = "[transfers.download.received]\nfrom = [\"default\"]\nmax_files = 2\n";

/// The address the offers in these tests come from.
const HERE: [u8; 4] = [10, 0, 0, 1];

/// A download of `filename` from alice that ended canceled `ago`.
fn canceled(filename: &str, ago: chrono::Duration) -> Record {
  let mut record = Record::download("alice", filename, 3);
  record.complete(TransferOutcome::Cancelled, None).unwrap();
  record.ended_at = Some(Utc::now() - ago);
  record
}

/// How many jobs a user started, as the jobs list has them: the jobs of files sent unasked.
async fn sent_jobs(harness: &Harness) -> usize {
  let query = JobListQuery {
    starter: Some(JobStarterKind::User),
    ..JobListQuery::default()
  };
  harness.jobs.list(query).await.unwrap().len()
}

#[tokio::test]
async fn a_file_not_finished_or_canceled_within_a_day_is_refused_before_any_job() {
  let harness = downloads(EVERYONE).await;
  let downloads = &harness.downloads;
  let mut paused = Record::download("alice", "@@s\\paused.flac", 3);
  paused.paused = true;
  harness.insert(&paused).await;
  harness
    .insert(&canceled("@@s\\canceled.flac", chrono::Duration::hours(20)))
    .await;
  // cleared from the list after the cancel, which the check still sees
  let mut cleared = canceled("@@s\\cleared.flac", chrono::Duration::minutes(5));
  cleared.removed = true;
  harness.insert(&cleared).await;
  for file in [
    "@@s\\paused.flac",
    "@@s\\canceled.flac",
    "@@s\\cleared.flac",
  ] {
    let refused = downloads.receive("alice", HERE.into(), file, 3).await;
    assert!(
      matches!(refused, Err(NotTaken::Refused(_))),
      "{file}: {refused:?}"
    );
  }
  assert_eq!(sent_jobs(&harness).await, 0, "a refused offer makes no job");

  harness
    .insert(&canceled("@@s\\long ago.flac", chrono::Duration::hours(25)))
    .await;
  // canceled, then downloaded again, whose row was cleared
  harness
    .insert(&canceled("@@s\\again.flac", chrono::Duration::minutes(10)))
    .await;
  let mut again = Record::download("alice", "@@s\\again.flac", 3);
  again.complete(TransferOutcome::Succeeded, None).unwrap();
  again.removed = true;
  harness.insert(&again).await;
  for file in ["@@s\\long ago.flac", "@@s\\again.flac"] {
    let taken = downloads.receive("alice", HERE.into(), file, 3).await;
    assert!(taken.is_ok(), "{file}: {taken:?}");
  }
  assert_eq!(
    sent_jobs(&harness).await,
    1,
    "files sent close together are one job"
  );
}

#[tokio::test]
async fn offers_that_come_together_are_held_to_the_files_one_address_may_send() {
  let harness = downloads(EVERYONE).await;
  let downloads = &harness.downloads;
  // names nobody confirms are the sender's to pick, so each offer comes under another
  let offers = ["bob", "carol", "dave", "erin"].map(|name| async move {
    let file = format!("@@s\\{name}.flac");
    downloads.receive(name, IpAddr::from(HERE), &file, 3).await
  });
  let answers = futures_util::future::join_all(offers).await;
  let taken = answers.iter().filter(|answer| answer.is_ok()).count();
  assert_eq!(taken, 2, "{answers:?}");
}

#[test]
fn buddies_behind_one_address_each_send_their_own_files_but_strangers_share_one_count() {
  let senders = Arc::new(Mutex::new(Senders::default()));
  let here = IpAddr::from(HERE);
  let reserve = |everyone, name| Senders::reserve(&senders, counted_as(everyone, name, here), 1);
  let alice = reserve(false, "alice");
  assert!(
    reserve(false, "bob").is_some(),
    "a buddy is counted by name"
  );
  let stranger = reserve(true, "carol");
  assert!(
    reserve(true, "dave").is_none(),
    "when everyone may send, one address is one sender"
  );
  drop((alice, stranger));
}

fn received(from: &[&str]) -> Received {
  Received {
    from: from.iter().map(|g| g.to_string()).collect(),
    max_size: Some(bytesize::ByteSize::mib(10)),
    max_files: 2,
  }
}

/// a buddy, in default like everyone
fn buddy(group: &str) -> bool {
  group == "buddies" || group == DEFAULT_GROUP
}

#[test]
fn a_file_sent_unasked_is_taken_only_from_the_groups_allowed() {
  let take =
    |from: &[&str], in_group: fn(&str) -> bool| refusal(&received(from), in_group, 1).is_none();
  assert!(!take(&[], buddy), "no one may send files by default");
  assert!(take(&["buddies"], buddy));
  assert!(
    take(&[DEFAULT_GROUP], |g| g == DEFAULT_GROUP),
    "default is everyone"
  );
  assert!(!take(&["buddies"], |g| g == DEFAULT_GROUP));
  assert!(
    !take(&["friends"], buddy),
    "a group the sender is not in, or that does not exist, lets no one in"
  );
}

#[test]
fn a_file_sent_unasked_is_held_to_its_size() {
  let options = received(&["buddies"]);
  let mib = 1024 * 1024;
  assert!(refusal(&options, buddy, 10 * mib).is_none());
  assert!(refusal(&options, buddy, 10 * mib + 1).is_some());
  let unlimited = Received {
    max_size: None,
    ..options
  };
  assert!(refusal(&unlimited, buddy, u64::MAX).is_none());
}
