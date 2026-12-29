//! `analysis.db`: the newest report of each file, the user's judgment of each file, and the
//! spectrogram and waveform files kept on disk with when each was last viewed.

use api_types::Page;
use api_types::analysis::{
  AnalysisListQuery, AnalysisOverride, AnalysisVerdict, AudioAnalysis, Judgment,
};
use api_types::files::FileRoot;
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::report::{no_measures, spectrogram_url, unknown_format};
use reseek_shares::db::{self, Database, DbError, Schema};

/// The analysis database's migrations.
pub static SCHEMA: Schema = db::schema!(
  "analysis",
  [
    "0001_initial",
    "0002_drop_uploads",
    "0003_value_names",
    "0004_window_starts",
    "0005_bit_rate"
  ]
);

/// The shape of the report JSON this version writes. Raise it with any change a stored report
/// could not be read back through: a report stored in another shape reads as stale.
pub(super) const REPORT_FORMAT: i64 = 3;

/// What a stale report says in place of a reading.
pub(super) const STALE_SUMMARY: &str =
  "This was analyzed by an older version of reseek. Analyze again to see it.";

/// A report as it is stored.
#[derive(Clone, Debug)]
pub(super) struct Stored {
  /// the report, with its windows and the judgment set now
  pub report: AudioAnalysis,
  /// the size the file had when analyzed
  pub size: u64,
  /// when the file had last changed when analyzed, as stored
  pub modified: String,
  /// the name the report's spectrogram and waveform are kept under
  pub kept: String,
  /// why a report stored in this version's own shape could not be read, so it reads as stale
  pub unreadable: Option<String>,
}

/// A listed report: the report or its stale stand-in, and why it could not be read as
/// [`Stored::unreadable`] says.
pub(super) struct Listed {
  pub report: AudioAnalysis,
  pub unreadable: Option<String>,
}

/// A report to store, which names its file.
pub(super) struct NewReport<'a> {
  pub report: &'a AudioAnalysis,
  pub modified: &'a str,
  pub kept: &'a str,
}

/// A value of one of the API's enums as its JSON spells it, which the database stores.
fn spelled(value: &impl serde::Serialize) -> String {
  serde_plain::to_string(value).expect("the analysis enums are plain names")
}

/// A failure to read column `index` as its type.
fn conversion(index: usize) -> impl Fn(serde_plain::Error) -> rusqlite::Error {
  move |e| rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, e.into())
}

/// The report of a row read with [`JUDGED`], and why its JSON could not be read when it was in
/// this version's shape. A report in another shape, or one that does not read, is a stale
/// stand-in made from the row's columns, with the judgment kept.
fn judged_report(row: &rusqlite::Row<'_>) -> rusqlite::Result<(AudioAnalysis, Option<String>)> {
  let judgment = match row.get::<_, Option<String>>(4)? {
    Some(verdict) => Some(AnalysisOverride {
      verdict: serde_plain::from_str(&verdict).map_err(conversion(4))?,
      note: row.get(5)?,
      by: row.get(6)?,
      at: db::read_timestamp(&row.get::<_, String>(7)?)?,
    }),
    None => None,
  };
  let format: i64 = row.get(14)?;
  let (mut report, unreadable) = if format != REPORT_FORMAT {
    (stale(row)?, None)
  } else {
    match decoded(row)? {
      Ok(report) => (report, None),
      Err(e) => (stale(row)?, Some(e)),
    }
  };
  report.judgment = judgment;
  Ok((report, unreadable))
}

/// The report in a row's JSON, named by its columns, or why it does not read.
fn decoded(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<AudioAnalysis, String>> {
  let json: String = row.get(0)?;
  let naming = [
    ("root", row.get::<_, String>(8)?.into()),
    ("relativePath", row.get::<_, String>(9)?.into()),
    ("transferId", row.get::<_, Option<String>>(10)?.into()),
    ("stale", false.into()),
  ];
  let read = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&json)
    .and_then(|mut fields| {
      for (key, value) in naming {
        fields.insert(key.into(), value);
      }
      serde_json::from_value(fields.into())
    })
    .map_err(|e| e.to_string());
  Ok(read)
}

/// The stand-in for a report this version cannot show, from the row's columns.
fn stale(row: &rusqlite::Row<'_>) -> rusqlite::Result<AudioAnalysis> {
  let root: FileRoot = serde_plain::from_str(&row.get::<_, String>(8)?).map_err(conversion(8))?;
  let relative_path: String = row.get(9)?;
  Ok(AudioAnalysis {
    path: row.get(11)?,
    spectrogram_url: spectrogram_url(root, &relative_path),
    root,
    relative_path,
    // written from a uuid
    transfer_id: row
      .get::<_, Option<String>>(10)?
      .and_then(|id| Uuid::parse_str(&id).ok()),
    // written from a u64, so never negative
    size: u64::try_from(row.get::<_, i64>(1)?).unwrap_or_default(),
    analyzed_at: db::read_timestamp(&row.get::<_, String>(12)?)?,
    duration_seconds: 0.0,
    claimed: unknown_format(),
    // a reading an older version gave that this one no longer has is no reading to show
    verdict: serde_plain::from_str(&row.get::<_, String>(13)?)
      .unwrap_or(AnalysisVerdict::Inconclusive),
    confidence: 0.0,
    flags: Vec::new(),
    grid: None,
    encoder_guess: None,
    summary: STALE_SUMMARY.to_string(),
    measures: no_measures(),
    windows: None,
    spectrogram: None,
    judgment: None,
    limitations: Vec::new(),
    stale: true,
  })
}

const JUDGED: &str = "SELECT r.report, r.size, r.modified, r.spectra, j.verdict, j.note, j.by, j.at, \
                      r.root, r.relative, r.transfer_id, r.path, r.analyzed_at, r.verdict, \
                      r.format \
                      FROM reports r LEFT JOIN judgments j ON j.path = r.path";

/// Stores `new` as the newest report of its file.
pub(super) async fn save(db: &Database, new: NewReport<'_>) -> Result<(), DbError> {
  // a report is strings, numbers and lists, which always serialize
  let json = serde_json::to_string(&AudioAnalysis {
    judgment: None,
    ..new.report.clone()
  })
  .expect("a report serializes");
  let row = (
    new.report.path.clone(),
    new.report.root.to_string(),
    new.report.relative_path.clone(),
    i64::try_from(new.report.size).unwrap_or(i64::MAX),
    new.modified.to_string(),
    new.report.transfer_id.map(|id| id.to_string()),
    db::timestamp(new.report.analyzed_at),
    spelled(&new.report.verdict),
    new.kept.to_string(),
    json,
  );
  db.write(move |conn| {
    conn.execute(
      "INSERT OR REPLACE INTO reports \
       (path, root, relative, size, modified, transfer_id, analyzed_at, verdict, spectra, \
       report, format) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
      params![
        row.0,
        row.1,
        row.2,
        row.3,
        row.4,
        row.5,
        row.6,
        row.7,
        row.8,
        row.9,
        REPORT_FORMAT
      ],
    )?;
    Ok(())
  })
  .await
}

/// The newest report of the file at `path`.
pub(super) async fn find(db: &Database, path: &str) -> Result<Option<Stored>, DbError> {
  let path = path.to_string();
  db.read(move |conn| {
    conn
      .query_row(&format!("{JUDGED} WHERE r.path = ?1"), [path], |row| {
        let (report, unreadable) = judged_report(row)?;
        Ok(Stored {
          report,
          unreadable,
          // written from a u64, so never negative
          size: u64::try_from(row.get::<_, i64>(1)?).unwrap_or_default(),
          modified: row.get(2)?,
          kept: row.get(3)?,
        })
      })
      .optional()
  })
  .await
}

/// The page of reports `query` asks for, newest first, without their windows, with how many
/// match on every page together.
pub(super) async fn list(
  db: &Database,
  query: &AnalysisListQuery,
) -> Result<Page<Listed>, DbError> {
  let verdict = query.verdict.as_ref().map(spelled);
  let since = query.since.map(db::timestamp);
  let limit = query.limit;
  let offset = i64::try_from(query.offset).unwrap_or(i64::MAX);
  db.read(move |conn| {
    let filter = "(?1 IS NULL OR r.verdict = ?1) AND (?2 IS NULL OR r.analyzed_at >= ?2)";
    let total: i64 = conn.query_row(
      &format!("SELECT COUNT(*) FROM reports r WHERE {filter}"),
      params![verdict, since],
      |row| row.get(0),
    )?;
    let mut statement = conn.prepare(&format!(
      "{JUDGED} WHERE {filter} ORDER BY r.analyzed_at DESC LIMIT ?3 OFFSET ?4"
    ))?;
    let rows = statement.query_map(params![verdict, since, limit, offset], |row| {
      let (mut report, unreadable) = judged_report(row)?;
      report.windows = None;
      Ok(Listed { report, unreadable })
    })?;
    Ok(Page {
      items: rows.collect::<rusqlite::Result<_>>()?,
      total: total.unsigned_abs(),
    })
  })
  .await
}

/// Records the user's judgment of the file at `path`, replacing one recorded before.
pub(super) async fn judge(
  db: &Database,
  path: &str,
  verdict: Judgment,
  note: Option<String>,
  by: &str,
  at: DateTime<Utc>,
) -> Result<(), DbError> {
  let row = (
    path.to_string(),
    spelled(&verdict),
    note,
    by.to_string(),
    db::timestamp(at),
  );
  db.write(move |conn| {
    conn.execute(
      "INSERT OR REPLACE INTO judgments (path, verdict, note, by, at) VALUES (?1, ?2, ?3, ?4, ?5)",
      params![row.0, row.1, row.2, row.3, row.4],
    )?;
    Ok(())
  })
  .await
}

/// Takes the user's judgment of the file at `path` away; whether there was one.
pub(super) async fn unjudge(db: &Database, path: &str) -> Result<bool, DbError> {
  let path = path.to_string();
  db.write(move |conn| Ok(conn.execute("DELETE FROM judgments WHERE path = ?1", [path])? > 0))
    .await
}

/// Records that the spectrogram and waveform file named `name` takes `bytes` and was made or
/// viewed `at`.
pub(super) async fn used(
  db: &Database,
  name: &str,
  bytes: Option<u64>,
  at: DateTime<Utc>,
) -> Result<(), DbError> {
  let (name, at) = (name.to_string(), db::timestamp(at));
  let bytes = bytes.map(|bytes| i64::try_from(bytes).unwrap_or(i64::MAX));
  db.write(move |conn| {
    match bytes {
      Some(bytes) => conn.execute(
        "INSERT OR REPLACE INTO spectra (name, bytes, used_at) VALUES (?1, ?2, ?3)",
        params![name, bytes, at],
      )?,
      None => conn.execute(
        "UPDATE spectra SET used_at = ?2 WHERE name = ?1",
        params![name, at],
      )?,
    };
    Ok(())
  })
  .await
}

/// The file of every report, with when it had last changed when analyzed.
pub(super) async fn analyzed_files(db: &Database) -> Result<Vec<(String, String)>, DbError> {
  db.read(|conn| {
    conn
      .prepare("SELECT path, modified FROM reports")?
      .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
      .collect()
  })
  .await
}

/// Removes the reports of the files in `gone`, given as [`analyzed_files`] lists them, each
/// only while it is still the report of the file as it was then; returns how many went.
pub(super) async fn forget(db: &Database, gone: Vec<(String, String)>) -> Result<usize, DbError> {
  db.write(move |conn| {
    let transaction = conn.transaction()?;
    let mut forgotten = 0;
    {
      let mut statement =
        transaction.prepare("DELETE FROM reports WHERE path = ?1 AND modified = ?2")?;
      for (path, modified) in &gone {
        forgotten += statement.execute([path, modified])?;
      }
    }
    transaction.commit()?;
    Ok(forgotten)
  })
  .await
}

/// Forgets the least recently used spectrogram and waveform files until the rest take no more
/// than `limit` bytes, keeping the most recently used whatever its size; returns the names
/// forgotten, whose files are to go.
pub(super) async fn evict(db: &Database, limit: u64) -> Result<Vec<String>, DbError> {
  db.write(move |conn| {
    let transaction = conn.transaction()?;
    let kept: Vec<(String, u64)> = {
      let mut statement =
        transaction.prepare("SELECT name, bytes FROM spectra ORDER BY used_at")?;
      statement
        .query_map([], |row| {
          Ok((
            row.get(0)?,
            // written from a u64, so never negative
            u64::try_from(row.get::<_, i64>(1)?).unwrap_or_default(),
          ))
        })?
        .collect::<rusqlite::Result<_>>()?
    };
    let mut total: u64 = kept.iter().map(|(_, bytes)| bytes).sum();
    let mut gone = Vec::new();
    for (name, bytes) in kept.iter().take(kept.len().saturating_sub(1)) {
      if total <= limit {
        break;
      }
      transaction.execute("DELETE FROM spectra WHERE name = ?1", [name])?;
      total -= bytes;
      gone.push(name.clone());
    }
    transaction.commit()?;
    Ok(gone)
  })
  .await
}

#[cfg(test)]
mod tests {
  use super::*;
  use api_types::analysis::{
    AnalysisFlag, AnalysisWindow, GuideKind, GuideLine, SpectrogramLayout, SpectrogramScale,
  };

  const PATH: &str = "/srv/downloads/a.flac";

  #[tokio::test]
  async fn a_report_of_this_format_that_does_not_read_is_stale_and_says_why() {
    let db = Database::memory(&SCHEMA).await;
    let at = db::timestamp(Utc::now());
    db.write(move |conn| {
      conn.execute(
        "INSERT INTO reports \
         (path, root, relative, size, modified, transfer_id, analyzed_at, verdict, spectra, \
         report, format) \
         VALUES (?1, 'downloads', 'a.flac', 10, 'then', NULL, ?2, 'likelyTranscode', 'img', \
         '{\"path\": \"/srv/downloads/a.flac\", \"summary\": \"no other field\"}', ?3)",
        params![PATH, at, REPORT_FORMAT],
      )
    })
    .await
    .unwrap();

    let stored = find(&db, PATH).await.unwrap().unwrap();
    assert!(stored.report.stale);
    assert!(stored.unreadable.unwrap().contains("missing field"));
  }

  #[tokio::test]
  async fn reports_of_uploaded_files_go_with_the_upgrade() {
    static BEFORE: Schema = Schema {
      name: SCHEMA.name,
      migrations: SCHEMA.migrations.split_at(1).0,
      private: SCHEMA.private,
    };
    let dir = tempfile::tempdir().unwrap();
    let location = db::Location::on_disk(dir.path());
    let db = Database::open(&BEFORE, &location).await.unwrap();
    db.write(|conn| {
      for (path, root) in [(PATH, "downloads"), ("/srv/uploads/held.flac", "temporary")] {
        conn.execute(
          "INSERT INTO reports \
           (path, root, relative, size, modified, transfer_id, analyzed_at, verdict, spectra, \
           report, format) \
           VALUES (?1, ?2, 'x.flac', 10, 'then', NULL, 'then', 'likely_transcode', 'img', '{}', \
           ?3)",
          params![path, root, REPORT_FORMAT],
        )?;
      }
      Ok(())
    })
    .await
    .unwrap();
    db.close().await;
    drop(db);

    let db = Database::open(&SCHEMA, &location).await.unwrap();
    let left: Vec<String> = db
      .read(|conn| {
        conn
          .prepare("SELECT path FROM reports")?
          .query_map([], |row| row.get(0))?
          .collect()
      })
      .await
      .unwrap();
    assert_eq!(left, [PATH]);
  }

  #[tokio::test]
  async fn reports_stored_with_the_old_value_names_read_back_with_the_new_ones() {
    static BEFORE: Schema = Schema {
      name: SCHEMA.name,
      migrations: SCHEMA.migrations.split_at(2).0,
      private: SCHEMA.private,
    };
    let file = reseek_files::LocalFile {
      root: FileRoot::Downloads,
      relative: "a.flac".to_string(),
      path: PATH.into(),
      resolved: PATH.into(),
      transfer_id: None,
      size: 10,
      modified: std::time::SystemTime::UNIX_EPOCH,
    };
    let guide = |kind| GuideLine {
      hz: 22050.0,
      label: "limit".to_string(),
      kind,
    };
    let mut report = AudioAnalysis {
      verdict: AnalysisVerdict::LikelyTranscode,
      flags: vec![AnalysisFlag::BitPadded, AnalysisFlag::DualMono],
      spectrogram: Some(SpectrogramLayout {
        scale: SpectrogramScale::Log,
        max_hz: 22050.0,
        duration_seconds: 1.0,
        sampled: false,
        guides: vec![guide(GuideKind::Encoder), guide(GuideKind::FileLimit)],
        bins: 1,
        columns_per_second: 1,
        peaks_per_second: 1,
        tile_seconds: 1,
        tiles: 1,
      }),
      windows: Some(vec![AnalysisWindow {
        start_seconds: 1.5,
        cutoff_hz: Some(16000),
        shelf_db: None,
        rms_dbfs: -20.0,
      }]),
      ..crate::report::unread(&file, "short".to_string(), Utc::now())
    };
    report.claimed.bit_rate = Some(320);
    // the report in the spellings the database held before its third migration
    let mut old = serde_json::to_value(&report).unwrap();
    let claimed = old["claimed"].as_object_mut().unwrap();
    let bit_rate = claimed.remove("bitRate").unwrap();
    claimed.insert("bitrateKbps".into(), bit_rate);
    old["verdict"] = "likely_transcode".into();
    old["flags"] = serde_json::json!(["bit_padded", "dual_mono"]);
    old["spectrogram"]["guides"][1]["kind"] = "file_limit".into();
    let window = old["windows"][0].as_object_mut().unwrap();
    let start = window.remove("startSeconds").unwrap();
    window.insert("t".into(), start);
    let at = db::timestamp(report.analyzed_at);

    let dir = tempfile::tempdir().unwrap();
    let location = db::Location::on_disk(dir.path());
    let db = Database::open(&BEFORE, &location).await.unwrap();
    db.write(move |conn| {
      conn.execute(
        "INSERT INTO reports \
         (path, root, relative, size, modified, transfer_id, analyzed_at, verdict, spectra, \
         report, format) \
         VALUES (?1, 'downloads', 'a.flac', 10, 'then', NULL, ?2, 'likely_transcode', 'img', \
         ?3, ?4)",
        params![PATH, at, old.to_string(), REPORT_FORMAT],
      )?;
      Ok(())
    })
    .await
    .unwrap();
    db.close().await;
    drop(db);

    let db = Database::open(&SCHEMA, &location).await.unwrap();
    let stored = find(&db, PATH).await.unwrap().unwrap();
    assert_eq!(stored.unreadable, None);
    assert_eq!(stored.report, report);
    let query = AnalysisListQuery {
      verdict: Some(AnalysisVerdict::LikelyTranscode),
      since: None,
      offset: 0,
      limit: 10,
    };
    assert_eq!(
      list(&db, &query).await.unwrap().total,
      1,
      "listed by its reading"
    );
    let since = AnalysisListQuery {
      since: Some(report.analyzed_at),
      ..query
    };
    assert_eq!(
      list(&db, &since).await.unwrap().total,
      1,
      "since includes its own time"
    );
  }

  #[tokio::test]
  async fn only_reports_of_the_files_as_they_were_listed_are_forgotten() {
    let db = Database::memory(&SCHEMA).await;
    db.write(|conn| {
      for (path, modified) in [
        ("/srv/downloads/gone.flac", "then"),
        ("/srv/downloads/again.flac", "now"),
      ] {
        conn.execute(
          "INSERT INTO reports \
           (path, root, relative, size, modified, transfer_id, analyzed_at, verdict, spectra, \
           report, format) \
           VALUES (?1, 'downloads', 'x.flac', 10, ?2, NULL, 'then', 'likelyTranscode', 'img', \
           '{}', ?3)",
          params![path, modified, REPORT_FORMAT],
        )?;
      }
      Ok(())
    })
    .await
    .unwrap();
    let mut listed = analyzed_files(&db).await.unwrap();
    listed.sort();
    assert_eq!(
      listed,
      [
        ("/srv/downloads/again.flac".to_string(), "now".to_string()),
        ("/srv/downloads/gone.flac".to_string(), "then".to_string()),
      ]
    );
    let gone = vec![
      ("/srv/downloads/gone.flac".to_string(), "then".to_string()),
      // analyzed again since it was listed
      ("/srv/downloads/again.flac".to_string(), "then".to_string()),
    ];
    assert_eq!(forget(&db, gone).await.unwrap(), 1);
    let left: Vec<String> = db
      .read(|conn| {
        conn
          .prepare("SELECT path FROM reports ORDER BY path")?
          .query_map([], |row| row.get(0))?
          .collect()
      })
      .await
      .unwrap();
    assert_eq!(left, ["/srv/downloads/again.flac"]);
  }
}
