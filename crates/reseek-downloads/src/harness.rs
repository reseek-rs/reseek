//! An engine of its own for the unit tests, over the directory the users crate gives tests: its
//! directories and databases in a temporary directory, as the daemon lays them out, and a client
//! that never connects.

use std::sync::Arc;

use reseek_analysis::Analysis;
use reseek_auth::Auth;
use reseek_config::paths::{Defaults, Paths};
use reseek_files::Files;
use reseek_jobs::Jobs;
use reseek_network::Network;
use reseek_searches::Searches;
use reseek_shares::db::Database;
use reseek_telemetry::Telemetry;
use reseek_transfer_records::{Record, store};
use reseek_users::testing::harness;
use soulseek_client::Handler;
use uuid::Uuid;

use crate::Downloads;

/// Answers no peer: these tests never connect.
struct NoAnswers;

impl Handler for NoAnswers {}

/// The engine and what it was handed.
pub struct Harness {
  /// the engine
  pub downloads: Arc<Downloads>,
  /// the `transfers.db` it writes its records in
  pub transfers: Database,
  /// the jobs list it keeps its download jobs in
  pub jobs: Arc<Jobs>,
  /// the directories it downloads into
  pub paths: Paths,
  /// the directory holding `config.toml` and every directory of `paths`
  _dir: tempfile::TempDir,
}

/// An engine whose `config.toml` holds `config`, whose client is not connected.
pub async fn downloads(config: &str) -> Harness {
  let harness::Harness {
    directory: users,
    // the engine's own is on disk, where a read goes to a reader while the writer is held
    transfers: _,
    events,
    shares,
    state,
    live,
    config,
    shutdown,
    dir,
  } = harness::directory(config).await;
  let paths = Defaults::new(Some(dir.path()))
    .resolve(&config.current().values)
    .unwrap();
  paths.create().unwrap();
  let location = paths.databases(&config.current().values);
  let transfers = reseek_transfer_records::open(&location).await.unwrap();
  let network = Network::new(&config, NoAnswers, shares, state.clone(), shutdown.clone()).unwrap();
  users.attach_client(network.client().clone());
  let searches = Searches::open(
    &location,
    network.clone(),
    users.clone(),
    state.clone(),
    live.clone(),
    config.clone(),
  )
  .await
  .unwrap();
  let jobs = Jobs::open(&location, live.clone(), events.clone(), state)
    .await
    .unwrap();
  let auth = Arc::new(Auth::open(&location).await.unwrap());
  let files = Files::start(
    config.clone(),
    transfers.clone(),
    &paths,
    auth,
    shutdown.clone(),
  );
  let analysis = Analysis::open(
    &location,
    &paths.data,
    files.clone(),
    jobs.clone(),
    config.clone(),
    live.clone(),
    events.clone(),
    shutdown.clone(),
  )
  .await
  .unwrap();
  let telemetry = Telemetry::new(transfers.clone(), shutdown.clone());
  let downloads = Downloads::new(
    transfers.clone(),
    config,
    network,
    users,
    files,
    searches,
    events,
    live,
    telemetry,
    None,
    analysis,
    jobs.clone(),
    &paths,
    shutdown,
  );
  Harness {
    downloads,
    transfers,
    jobs,
    paths,
    _dir: dir,
  }
}

impl Harness {
  /// Writes `record` into `transfers.db`, at the end of the local queue when it has no place,
  /// as an enqueue writes it.
  pub async fn insert(&self, record: &Record) {
    let mut record = record.clone();
    self
      .transfers
      .write(move |conn| {
        if record.queue_position.is_none() {
          record.queue_position = Some(store::next_position(conn)?);
        }
        store::insert(conn, &record)
      })
      .await
      .unwrap();
  }

  /// The record of `id` as written.
  pub async fn read(&self, id: Uuid) -> Record {
    self
      .transfers
      .read(move |conn| store::get(conn, id))
      .await
      .unwrap()
      .unwrap()
  }
}
