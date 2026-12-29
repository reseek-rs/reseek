//! The event log: every raised event is written to `events.db` by a subscriber of the bus,
//! read back for the events API, and trimmed by age and by count by the cleanup job
//! (`schedules.cleanup`).
//!
//! The writer is a bus subscriber, so a raise never waits for the disk; when the writer falls
//! behind the bus's backlog, the oldest events not yet written are the ones lost.

use std::sync::Arc;
use std::time::Duration;

use api_types::Page;
use api_types::events::{Event, EventRecord, EventType, EventsQuery};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use reseek_shares::LogLimiter;
use rusqlite::types::Value;
use rusqlite::{Connection, params, params_from_iter};
use tracing::{error, warn};

use super::EventService;
use super::{EventBus, samples};
use crate::error::ServiceError;
use crate::keyset::Before;
use reseek_shares::db::{self, Database, DbError, Location, Schema};

/// `events.db`: one table of every event raised.
pub static SCHEMA: Schema = db::schema!(
  "events",
  [
    "0001_initial",
    "0002_sample_transfer_state",
    "0003_state_names",
    "0004_value_names",
    "0005_type_names",
    "0006_transfer_names",
    "0007_message_times",
    "0008_error_and_ip",
    "0009_disconnect_causes",
    "0010_bit_rate"
  ]
);

static NOT_WRITTEN: LogLimiter = LogLimiter::new();
static NOT_READ: LogLimiter = LogLimiter::new();

/// The event log.
pub struct EventLog {
  db: Database,
  bus: EventBus,
}

impl EventLog {
  /// Opens `events.db` in `location` and writes every event raised on `bus` from now on into
  /// it.
  pub async fn open(location: &Location, bus: &EventBus) -> Result<Arc<Self>, DbError> {
    let db = Database::open(&SCHEMA, location).await?;
    let writer = db.clone();
    bus.subscribe("event log", None, move |record: Arc<EventRecord>| {
      let db = writer.clone();
      async move {
        if let Err(e) = write(&db, &record).await
          && let Some(suppressed) = NOT_WRITTEN.allow()
        {
          warn!(id = %record.id, error = %e, suppressed, "Failed to add event record");
        }
        Ok(())
      }
    });
    Ok(Arc::new(Self {
      db,
      bus: bus.clone(),
    }))
  }

  /// `events.db`.
  pub fn database(&self) -> Database {
    self.db.clone()
  }

  /// A page of the events matching `query`, with how many match it on every page together.
  async fn page(&self, query: EventsQuery) -> Result<Page<EventRecord>, DbError> {
    self.db.read(move |conn| page(conn, &query)).await
  }

  /// The newest `limit` events of `types` about `username`, from `before` on when it is given:
  /// newest first, those of one time by id. The total is of all of them, whatever `before` is.
  pub async fn about(
    &self,
    username: &str,
    types: &[EventType],
    before: Option<Before>,
    limit: u64,
  ) -> Result<Page<EventRecord>, DbError> {
    let (username, types) = (username.to_string(), types.to_vec());
    self
      .db
      .read(move |conn| about(conn, &username, &types, before.as_ref(), limit))
      .await
  }

  /// Deletes the events older than `max_age` before `now` (none when it is zero) and the
  /// oldest beyond `max_rows` (none when it is zero); returns how many went each way.
  pub async fn prune(
    &self,
    now: DateTime<Utc>,
    max_age: Duration,
    max_rows: u32,
  ) -> Result<(usize, usize), DbError> {
    let cutoff = (!max_age.is_zero()).then(|| {
      let age = chrono::Duration::from_std(max_age).unwrap_or(chrono::Duration::MAX);
      db::timestamp(db::shifted(now, -age))
    });
    self
      .db
      .write(move |conn| {
        let aged = match &cutoff {
          Some(cutoff) => conn.execute("DELETE FROM Events WHERE Timestamp < ?1", [cutoff])?,
          None => 0,
        };
        let capped = if max_rows == 0 {
          0
        } else {
          conn.execute(
            "DELETE FROM Events WHERE Id IN (SELECT Id FROM Events \
             ORDER BY Timestamp DESC, Id DESC LIMIT -1 OFFSET ?1)",
            [max_rows],
          )?
        };
        Ok((aged, capped))
      })
      .await
  }
}

#[async_trait]
impl EventService for EventLog {
  async fn list(&self, query: EventsQuery) -> Result<Page<EventRecord>, ServiceError> {
    self.page(query).await.map_err(|e| {
      error!(error = %e, "Failed to list events");
      ServiceError::internal(e).logged()
    })
  }

  async fn raise_sample(
    &self,
    event_type: EventType,
    disambiguator: String,
  ) -> Result<EventRecord, ServiceError> {
    let event = samples::sample(event_type, &disambiguator, Utc::now()).ok_or_else(|| {
      ServiceError::bad_request(format!(
        "Event type '{}' cannot be raised",
        event_type.name()
      ))
    })?;
    Ok(EventRecord::clone(&self.bus.raise(event)))
  }
}

/// Writes one event.
async fn write(db: &Database, record: &EventRecord) -> Result<(), DbError> {
  let id = record.id.to_string();
  let timestamp = db::timestamp(record.raised_at);
  let kind = record.event.event_type().name();
  let data = data_of(&record.event);
  let username = username_of(&data);
  let text = data.to_string();
  db.write(move |conn| {
    conn
      .execute(
        "INSERT INTO Events (Id, Timestamp, Type, Username, Data) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, timestamp, kind, username, text],
      )
      .map(drop)
  })
  .await
}

/// An event's data, its fields without the type it is tagged with.
fn data_of(event: &Event) -> serde_json::Value {
  match serde_json::to_value(event) {
    Ok(serde_json::Value::Object(mut tagged)) => tagged.remove("data").unwrap_or_default(),
    // an enum of plain data types is always written as its tagged object
    _ => serde_json::Value::Null,
  }
}

/// The user an event is about: its `username`, else its transfer's or its message's.
fn username_of(data: &serde_json::Value) -> Option<String> {
  [
    &data["username"],
    &data["transfer"]["username"],
    &data["message"]["username"],
  ]
  .into_iter()
  .find_map(|value| value.as_str().map(str::to_string))
}

/// The page and the count of [`EventLog::page`], read in one go.
fn page(conn: &Connection, query: &EventsQuery) -> rusqlite::Result<Page<EventRecord>> {
  let mut filters = Vec::new();
  let mut values: Vec<Value> = Vec::new();
  if !query.types.is_empty() {
    let marks = vec!["?"; query.types.len()].join(", ");
    filters.push(format!("Type IN ({marks})"));
    values.extend(
      query
        .types
        .iter()
        .map(|kind| Value::Text(kind.name().to_string())),
    );
  }
  if let Some(username) = &query.username {
    filters.push("Username = ?".to_string());
    values.push(Value::Text(username.clone()));
  }
  if let Some(since) = query.since {
    filters.push("Timestamp >= ?".to_string());
    values.push(Value::Text(db::timestamp(since)));
  }
  if let Some(before) = query.before {
    filters.push("Timestamp < ?".to_string());
    values.push(Value::Text(db::timestamp(before)));
  }
  let total: i64 = conn.query_row(
    &format!("SELECT COUNT(*) FROM Events{}", clause(&filters)),
    params_from_iter(&values),
    |row| row.get(0),
  )?;
  // tailing from `since` reads forward; everything else reads back from the newest
  let order = if query.since.is_some() { "ASC" } else { "DESC" };
  values.push(Value::Integer(query.limit.into()));
  values.push(Value::Integer(
    i64::try_from(query.offset).unwrap_or(i64::MAX),
  ));
  let sql = format!(
    "SELECT Id, Timestamp, Type, Data FROM Events{} ORDER BY Timestamp {order}, Id {order} \
     LIMIT ? OFFSET ?",
    clause(&filters)
  );
  let items = records(conn, &sql, &values)?;
  Ok(Page {
    items,
    total: total.unsigned_abs(),
  })
}

/// The page and the count of [`EventLog::about`], read in one go.
fn about(
  conn: &Connection,
  username: &str,
  types: &[EventType],
  before: Option<&Before>,
  limit: u64,
) -> rusqlite::Result<Page<EventRecord>> {
  let mut values = vec![Value::Text(username.to_string())];
  values.extend(
    types
      .iter()
      .map(|kind| Value::Text(kind.name().to_string())),
  );
  let marks = (2..=values.len())
    .map(|place| format!("?{place}"))
    .collect::<Vec<_>>()
    .join(", ");
  let filter = format!("Username = ?1 AND Type IN ({marks})");
  let total: i64 = conn.query_row(
    &format!("SELECT COUNT(*) FROM Events WHERE {filter}"),
    params_from_iter(&values),
    |row| row.get(0),
  )?;
  let from = before.map_or_else(String::new, |before| {
    format!(" AND {}", before.condition("Timestamp", "Id", &mut values))
  });
  values.push(Value::Integer(i64::try_from(limit).unwrap_or(i64::MAX)));
  let sql = format!(
    "SELECT Id, Timestamp, Type, Data FROM Events WHERE {filter}{from} \
     ORDER BY Timestamp DESC, Id ASC LIMIT ?{}",
    values.len()
  );
  Ok(Page {
    items: records(conn, &sql, &values)?,
    total: total.unsigned_abs(),
  })
}

/// The events the query `sql` gives with `values`, each row an id, a timestamp, a type and the
/// data. A row that cannot be read back is left out and warned of.
fn records(conn: &Connection, sql: &str, values: &[Value]) -> rusqlite::Result<Vec<EventRecord>> {
  let mut statement = conn.prepare(sql)?;
  let rows = statement.query_map(params_from_iter(values), |row| {
    Ok((
      row.get::<_, String>(0)?,
      row.get::<_, String>(1)?,
      row.get::<_, String>(2)?,
      row.get::<_, Option<String>>(3)?,
    ))
  })?;
  let mut items = Vec::new();
  for row in rows {
    let (id, timestamp, kind, data) = row?;
    match record(&id, &timestamp, &kind, data.as_deref()) {
      Ok(record) => items.push(record),
      Err(e) => {
        if let Some(suppressed) = NOT_READ.allow() {
          warn!(
            id,
            kind,
            error = e,
            suppressed,
            "logged event not read back"
          );
        }
      }
    }
  }
  Ok(items)
}

/// ` WHERE` and the filters joined by `AND`, or nothing without filters.
fn clause(filters: &[String]) -> String {
  if filters.is_empty() {
    String::new()
  } else {
    format!(" WHERE {}", filters.join(" AND "))
  }
}

/// An event as a row of the log stores it.
fn record(
  id: &str,
  timestamp: &str,
  kind: &str,
  data: Option<&str>,
) -> Result<EventRecord, String> {
  let data: serde_json::Value = match data {
    Some(text) => serde_json::from_str(text).map_err(|e| e.to_string())?,
    None => serde_json::Value::Null,
  };
  let event = serde_json::from_value(serde_json::json!({ "type": kind, "data": data }))
    .map_err(|e| e.to_string())?;
  Ok(EventRecord {
    id: id.parse().map_err(|e: uuid::Error| e.to_string())?,
    raised_at: db::read_timestamp(timestamp).map_err(|e| e.to_string())?,
    event,
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use api_types::analysis::{AnalysisFlag, AnalysisVerdict, GuideKind, GuideLine};
  use api_types::auth::Role;
  use api_types::events::{DisconnectCause, EventError, NoFields, ScriptRunCompleted, UserBlocked};
  use api_types::jobs::{JobEnding, JobStarter, ScheduleName};
  use api_types::transfers::{TransferOutcome, TransferState};
  use api_types::users::blocking::BlockScope;
  use uuid::Uuid;

  async fn log() -> (Arc<EventLog>, EventBus) {
    let bus = EventBus::new();
    let log = EventLog::open(&Location::memory(), &bus).await.unwrap();
    (log, bus)
  }

  fn query() -> EventsQuery {
    serde_json::from_str("{}").unwrap()
  }

  /// Waits until the log holds `count` events.
  async fn written(log: &EventLog, count: u64) {
    reseek_shares::testing::eventually(&format!("the log holds {count} events"), async || {
      log.page(query()).await.unwrap().total == count
    })
    .await;
  }

  fn blocked(username: &str) -> Event {
    Event::UserBlocked(UserBlocked {
      version: 0,
      username: username.to_string(),
      reason: None,
      scopes: vec![BlockScope::Uploads],
      expires_at: None,
      by: "local:admin".to_string(),
    })
  }

  fn noop() -> Event {
    Event::Noop(NoFields { version: 0 })
  }

  #[tokio::test]
  async fn raised_events_are_written_whole_filtered_counted_and_paged_both_ways() {
    let (log, bus) = log().await;
    let base: DateTime<Utc> = "2025-03-01T12:00:00Z".parse().unwrap();
    let at = |minutes: i64| base + chrono::Duration::minutes(minutes);
    let raised: Vec<_> = [
      (blocked("alice"), 0),
      (noop(), 1),
      (blocked("bob"), 2),
      (blocked("alice"), 3),
    ]
    .into_iter()
    .map(|(event, minute)| bus.raise_at(event, at(minute)))
    .collect();
    let ids: Vec<_> = raised.iter().map(|r| r.id).collect();
    written(&log, 4).await;

    let mut q = query();
    q.types = vec![EventType::UserBlocked];
    let page = log.page(q.clone()).await.unwrap();
    assert_eq!(page.total, 3);
    let newest_first = [&raised[3], &raised[2], &raised[0]].map(|r| EventRecord::clone(r));
    assert_eq!(page.items, newest_first);

    q.username = Some("alice".to_string());
    q.before = Some(at(3));
    let page = log.page(q.clone()).await.unwrap();
    assert_eq!(page.total, 1, "the count holds to the time bound");
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id, ids[0]);

    let mut tail = query();
    tail.since = Some(at(0));
    tail.limit = 2;
    let page = log.page(tail).await.unwrap();
    let oldest_first: Vec<_> = page.items.iter().map(|r| r.id).collect();
    assert_eq!(oldest_first, [ids[0], ids[1]], "from since, oldest first");
    assert_eq!(page.total, 4, "the count holds to since, which it includes");
  }

  #[tokio::test]
  async fn a_speed_reads_back_to_the_last_digit() {
    let (log, bus) = log().await;
    let now: DateTime<Utc> = "2025-03-01T12:00:00Z".parse().unwrap();
    let mut event = samples::sample(EventType::DownloadFileComplete, "x-", now).unwrap();
    let Event::DownloadFileComplete(complete) = &mut event else {
      unreachable!("the sample is of the type asked for");
    };
    // a significand above 2^53 that a parse dividing by a power of ten rounds twice
    complete.transfer.average_speed = 120849.92817599585;
    bus.raise_at(event.clone(), now);
    written(&log, 1).await;
    assert_eq!(log.page(query()).await.unwrap().items[0].event, event);
  }

  #[tokio::test]
  async fn events_logged_with_the_old_value_names_read_back_with_the_new_ones() {
    static BEFORE: Schema = Schema {
      name: SCHEMA.name,
      migrations: SCHEMA.migrations.split_at(2).0,
      private: SCHEMA.private,
    };
    let now: DateTime<Utc> = "2025-03-01T12:00:00Z".parse().unwrap();
    let mut events: Vec<Event> = [
      EventType::DownloadFileComplete,
      EventType::PrivateMessageReceived,
      EventType::RoomMessageReceived,
      EventType::SoulseekClientDisconnected,
      EventType::RelayAgentConnected,
      EventType::BuddyPresenceChanged,
      EventType::TokenCreated,
      EventType::JobFinished,
      EventType::FileAnalysisComplete,
    ]
    .into_iter()
    .map(|kind| samples::sample(kind, "x-", now).unwrap())
    .collect();
    events.push(Event::ScriptRunCompleted(ScriptRunCompleted {
      version: 0,
      script: "notify".to_string(),
      run_id: Uuid::nil(),
      event_id: Uuid::nil(),
      event_type: EventType::UserBlocked,
      succeeded: true,
      exit_code: Some(0),
      timed_out: false,
      error: None,
      duration_ms: 1,
      output: String::new(),
    }));
    for event in &mut events {
      match event {
        Event::DownloadFileComplete(complete) => {
          complete.transfer.state = TransferState::Completed(TransferOutcome::Errored);
          complete.transfer.error = Some("Connection reset".to_string());
          complete.transfer.elapsed_ms = Some(1500);
          complete.transfer.remaining_ms = Some(0);
        }
        Event::TokenCreated(token) => token.role = Role::ReadWrite,
        Event::SoulseekClientDisconnected(disconnected) => {
          disconnected.error = Some(EventError {
            kind: DisconnectCause::Kicked,
            message: "reset".to_string(),
          });
        }
        Event::JobFinished(job) => {
          job.ending = JobEnding::FinishedWithFailures;
          job.starter = JobStarter::schedule(ScheduleName::ShareRescan.as_str());
        }
        Event::FileAnalysisComplete(analysis) => {
          let report = &mut analysis.report;
          report.verdict = AnalysisVerdict::LikelyTranscode;
          report.flags = vec![AnalysisFlag::BitPadded, AnalysisFlag::DualMono];
          let layout = report
            .spectrogram
            .as_mut()
            .expect("the sample has a spectrogram");
          layout.guides = [GuideKind::Encoder, GuideKind::FileLimit]
            .map(|kind| GuideLine {
              hz: 22050.0,
              label: "limit".to_string(),
              kind,
            })
            .to_vec();
        }
        _ => {}
      }
    }
    // each event's data in the spellings the log held before its third migration, under its
    // type's old name, the variant's
    fn rename(object: &mut serde_json::Value, new: &str, old: &str) {
      let object = object.as_object_mut().expect("the field is in an object");
      let value = object.remove(new).expect("the object has the field");
      object.insert(old.into(), value);
    }
    let old = |event: &Event| {
      let mut data = data_of(event);
      match event {
        Event::DownloadFileComplete(_) => {
          let transfer = data["transfer"]
            .as_object_mut()
            .expect("a transfer is an object");
          transfer.insert("state".into(), "Completed, Errored".into());
          transfer.insert("direction".into(), "Download".into());
          for (new, old) in [
            ("error", "exception"),
            ("elapsedMs", "elapsedTime"),
            ("remainingMs", "remainingTime"),
          ] {
            let value = transfer.remove(new).expect("a transfer has every field");
            transfer.insert(old.into(), value);
          }
        }
        Event::PrivateMessageReceived(_) => {
          data["message"]["direction"] = "In".into();
          rename(&mut data["message"], "sentAt", "timestamp");
        }
        Event::RoomMessageReceived(_) => rename(&mut data["message"], "sentAt", "timestamp"),
        Event::SoulseekClientDisconnected(_) => {
          data["error"]["type"] = "KickedFromServer".into();
          rename(&mut data, "error", "exception");
        }
        Event::RelayAgentConnected(_) => rename(&mut data, "ip", "ipAddress"),
        Event::BuddyPresenceChanged(_) => {
          data["presence"] = "Online".into();
          data["previous"] = "Offline".into();
        }
        Event::TokenCreated(_) => data["role"] = "ReadWrite".into(),
        Event::JobFinished(_) => {
          data["ending"] = "finished_with_failures".into();
          data["starter"]["name"] = "share-rescan".into();
        }
        Event::FileAnalysisComplete(_) => {
          data["verdict"] = "likely_transcode".into();
          data["flags"] = serde_json::json!(["bit_padded", "dual_mono"]);
          data["spectrogram"]["guides"][1]["kind"] = "file_limit".into();
          rename(&mut data["claimed"], "bitRate", "bitrateKbps");
        }
        Event::ScriptRunCompleted(_) => data["eventType"] = "UserBlocked".into(),
        _ => unreachable!("only the events made above"),
      }
      data
    };
    let dir = tempfile::tempdir().unwrap();
    let location = Location::on_disk(dir.path());
    let db = Database::open(&BEFORE, &location).await.unwrap();
    let rows: Vec<(String, String, String)> = events
      .iter()
      .enumerate()
      .map(|(i, event)| {
        (
          format!("00000000-0000-0000-0000-00000000000{i}"),
          format!("{:?}", event.event_type()),
          old(event).to_string(),
        )
      })
      .collect();
    db.write(move |conn| {
      for (id, kind, data) in &rows {
        conn.execute(
          "INSERT INTO Events (Id, Timestamp, Type, Username, Data) VALUES (?1, ?2, ?3, NULL, ?4)",
          params![id, db::timestamp(now), kind, data],
        )?;
      }
      Ok(())
    })
    .await
    .unwrap();
    db.close().await;
    drop(db);

    let log = EventLog::open(&location, &EventBus::new()).await.unwrap();
    let mut read: Vec<_> = log
      .page(query())
      .await
      .unwrap()
      .items
      .into_iter()
      .map(|record| record.event)
      .collect();
    read.sort_by_key(|event| event.event_type().name());
    let mut expected = events;
    expected.sort_by_key(|event| event.event_type().name());
    assert_eq!(read, expected);
  }

  #[test]
  fn the_user_an_event_is_about_is_found_where_its_data_names_one() {
    let data = |value| username_of(&serde_json::json!(value));
    assert_eq!(
      data(serde_json::json!({ "username": "a" })),
      Some("a".into())
    );
    assert_eq!(
      data(serde_json::json!({ "transfer": { "username": "b" } })),
      Some("b".into())
    );
    assert_eq!(
      data(serde_json::json!({ "message": { "username": "c" } })),
      Some("c".into())
    );
    assert_eq!(data(serde_json::json!({ "version": 0 })), None);
  }

  #[tokio::test]
  async fn retention_deletes_by_age_then_by_count() {
    let (log, bus) = log().await;
    let now: DateTime<Utc> = "2025-03-31T00:00:00Z".parse().unwrap();
    for days in [40, 20, 2, 1, 0] {
      bus.raise_at(noop(), now - chrono::Duration::days(days));
    }
    written(&log, 5).await;
    let month = Duration::from_secs(30 * 24 * 3600);
    assert_eq!(log.prune(now, month, 0).await.unwrap(), (1, 0));
    assert_eq!(log.prune(now, Duration::ZERO, 2).await.unwrap(), (0, 2));
    let left = log.page(query()).await.unwrap();
    let ages: Vec<_> = left
      .items
      .iter()
      .map(|r| (now - r.raised_at).num_days())
      .collect();
    assert_eq!(ages, [0, 1], "the newest stay");
    assert_eq!(
      log.prune(now, Duration::ZERO, 0).await.unwrap(),
      (0, 0),
      "zero keeps everything"
    );
  }
}
