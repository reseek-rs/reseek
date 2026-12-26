//! Fills the databases of an application directory with a realistic amount of made-up data, for
//! `just web-perf` to measure the UI against a daemon that holds some: about 5,000 downloads
//! and 5,000 uploads of the last month, 40 finished searches, 3,000 known users, 30 private
//! conversations, the history of a few rooms and the newest transfers' events.
//!
//! `seed <app-dir>` reads the configuration in the directory as `reseek --app-dir <app-dir>`
//! does, opens the databases where the daemon will, writes through each engine's own store,
//! and exits. It starts nothing and connects nowhere. The data is the same on every run but for
//! its times, which count back from now. A directory that holds a `transfers.db` already is
//! refused, so it is run once on a fresh one, before the daemon first starts on it.

mod chat;
mod names;
mod searches;
mod transfers;
mod users;

use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

use api_types::events::{DownloadFileComplete, Event, EventsQuery, UploadFileComplete};
use api_types::transfers::TransferDirection;
use chrono::{DateTime, Utc};
use rand::SeedableRng;
use rand::rngs::StdRng;
use reseek_config::Options;
use reseek_config::load::{self, ConfigFiles, Sources};
use reseek_config::paths::{Defaults, InstanceLock, Paths};
use reseek_core::events::{EventBus, EventLog, EventService};
use reseek_shares::db::{Database, DbError, Location};
use reseek_transfer_records::Record;

/// What the made-up data is drawn from. Another number gives other data.
const SEED: u64 = 2026;

/// How many users have a row.
const USERS: usize = 3_000;

/// How many of them we transfer with and talk to.
const PEERS: usize = 300;

/// How many of the newest transfers that succeeded have their event logged: fewer than the
/// event bus keeps for a subscriber that is behind, so the log's writer misses none.
const EVENTS: usize = 900;

fn main() -> ExitCode {
  let mut args = std::env::args_os().skip(1);
  let (Some(app_dir), None) = (args.next(), args.next()) else {
    eprintln!("usage: seed <app-dir>");
    return ExitCode::from(2);
  };
  match seed(Path::new(&app_dir)) {
    Ok(()) => ExitCode::SUCCESS,
    Err(e) => {
      eprintln!("seed: {e}");
      ExitCode::FAILURE
    }
  }
}

/// The options and paths `reseek --app-dir <app_dir>` starts with.
fn configuration(app_dir: &Path) -> Result<(Options, Paths), String> {
  let env: Vec<(OsString, OsString)> = std::env::vars_os().collect();
  let defaults = Defaults::new(Some(app_dir));
  let config_dir = defaults
    .config_dir(load::given_config_dir(&env, &[]))
    .map_err(|e| e.to_string())?;
  let files = ConfigFiles::new(&[], &config_dir).map_err(|e| e.to_string())?;
  let sources = Sources {
    env,
    files,
    cli: Vec::new(),
  };
  let options = load::layers(&sources, &defaults, None)
    .load()
    .map_err(|e| format!("invalid configuration: {e}"))?
    .values;
  let paths = defaults.resolve(&options).map_err(|e| e.to_string())?;
  paths.create().map_err(|e| e.to_string())?;
  Ok((options, paths))
}

fn seed(app_dir: &Path) -> Result<(), String> {
  let (options, paths) = configuration(app_dir)?;
  let location = paths.databases(&options);
  if location.volatile {
    return Err("flags.volatile keeps the databases in memory, so there is nothing to fill".into());
  }
  // a daemon running on the directory holds it
  let _lock = InstanceLock::acquire(&paths.lock()).map_err(|e| e.to_string())?;
  let transfers = location
    .data
    .join(format!("{}.db", reseek_transfer_records::SCHEMA.name));
  if transfers.exists() {
    return Err(format!(
      "{} is there already; a directory is seeded once, before the daemon first starts on it",
      transfers.display()
    ));
  }
  tokio::runtime::Builder::new_multi_thread()
    .enable_all()
    .build()
    .map_err(|e| format!("the async runtime could not start: {e}"))?
    .block_on(write(&location, &paths))
}

/// Writes every database in `location`, printing a line for each.
async fn write(location: &Location, paths: &Paths) -> Result<(), String> {
  let failed = |name: &'static str| move |e| format!("{name}.db: {e}");
  let mut rng = StdRng::seed_from_u64(SEED);
  let now = reseek_jobs::now();
  let everyone = names::peers(&mut rng, USERS);
  let peers = &everyone[..PEERS];

  let db = reseek_transfer_records::open(location)
    .await
    .map_err(failed("transfers"))?;
  let seeded = transfers::seed(&db, &mut rng, peers, now, &paths.downloads)
    .await
    .map_err(failed("transfers"))?;
  finish(&db).await.map_err(failed("transfers"))?;
  println!(
    "transfers.db: {} downloads and {} uploads with {} users, {} downloads paused, {} transfers \
     ended as a stop ends them",
    seeded.downloads, seeded.uploads, PEERS, seeded.paused, seeded.interrupted
  );
  let succeeded = seeded.succeeded;

  let db = Database::open(&reseek_searches::SCHEMA, location)
    .await
    .map_err(failed("search"))?;
  let seeded = searches::seed(&db, &mut rng, &everyone, now)
    .await
    .map_err(failed("search"))?;
  finish(&db).await.map_err(failed("search"))?;
  println!(
    "search.db: {} searches with {} responses and {} files",
    seeded.searches, seeded.responses, seeded.files
  );

  let db = Database::open(&reseek_users::SCHEMA, location)
    .await
    .map_err(failed("users"))?;
  let seeded = users::seed(&db, &mut rng, &everyone, PEERS, now)
    .await
    .map_err(failed("users"))?;
  finish(&db).await.map_err(failed("users"))?;
  println!(
    "users.db: {} users, {} of them buddies, {} in groups, {} blocked",
    seeded.users, seeded.buddies, seeded.grouped, seeded.blocked
  );

  let db = reseek_messaging::open(location)
    .await
    .map_err(failed("messaging"))?;
  let seeded = chat::seed(&db, &mut rng, peers, now)
    .await
    .map_err(failed("messaging"))?;
  finish(&db).await.map_err(failed("messaging"))?;
  println!(
    "messaging.db: {} conversations with {} messages, {} rooms with {} messages",
    seeded.conversations, seeded.private_messages, seeded.rooms, seeded.room_messages
  );

  let logged = events(location, &succeeded, now).await?;
  println!("events.db: {logged} events of the newest transfers that succeeded");
  Ok(())
}

/// Leaves `db` as one file holding everything written, with nothing waiting in its write-ahead
/// log, and closes it.
async fn finish(db: &Database) -> Result<(), DbError> {
  db.vacuum().await?;
  db.close().await;
  Ok(())
}

/// Logs the events the newest [`EVENTS`] of `succeeded`, which is oldest first, raised when
/// they ended, through the event log's own writer. Returns how many the log holds.
async fn events(
  location: &Location,
  succeeded: &[Record],
  now: DateTime<Utc>,
) -> Result<u64, String> {
  let bus = EventBus::new();
  let log = EventLog::open(location, &bus)
    .await
    .map_err(|e| format!("events.db: {e}"))?;
  let newest = succeeded.len().saturating_sub(EVENTS);
  for record in &succeeded[newest..] {
    let transfer = record.transfer();
    let remote_filename = record.filename.clone();
    let event = match record.direction {
      TransferDirection::Download => Event::DownloadFileComplete(DownloadFileComplete {
        version: 0,
        local_filename: record
          .local_path
          .clone()
          .expect("a seeded download that succeeded was moved to its place"),
        remote_filename,
        transfer,
      }),
      TransferDirection::Upload => Event::UploadFileComplete(UploadFileComplete {
        version: 0,
        local_filename: format!("/srv/{}", record.filename.replace('\\', "/")),
        remote_filename,
        transfer,
      }),
    };
    bus.raise_at(event, record.ended_at.unwrap_or(now));
  }
  // the writer takes what was raised before it sees the stop
  bus.stop().await;
  let everything = EventsQuery {
    offset: 0,
    limit: 1,
    types: Vec::new(),
    username: None,
    since: None,
    before: None,
  };
  let logged = log
    .list(everything)
    .await
    .map_err(|e| format!("events.db: {e:?}"))?
    .total;
  finish(&log.database())
    .await
    .map_err(|e| format!("events.db: {e}"))?;
  Ok(logged)
}
