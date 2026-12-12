//! The wishlist: saved searches run again with the server's wishlist search, one item a turn,
//! the item searched longest ago first, on the interval the server gives at login. Each item
//! remembers the [`KEPT`] files it found most recently by user and filename, so a turn that
//! finds new ones tells of them with a `search.wishlist_found` frame.

use std::time::Duration;

use api_types::jobs::JobEnding;
use api_types::live::LiveFrame;
use api_types::search::{SearchOutcome, SearchRequest, SearchState, WishlistFound, WishlistItem};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, Row, params};
use tracing::{debug, info, warn};
use uuid::Uuid;

use super::Searches;
use crate::db::{read_timestamp, timestamp};
use crate::error::ServiceError;
use crate::jobs::RunOutcome;
use crate::services::SearchService;

/// How long a wishlist search waits for another response.
const WAIT: Duration = Duration::from_secs(15);

/// The most users a found frame names.
const NAMED: usize = 5;

/// The longest wishlist text kept.
const LONGEST: usize = 256;

/// The most files an item keeps as found, four times what one search takes at most: past it,
/// the files found longest ago are forgotten, and count as new if found again.
const KEPT: u32 = 100_000;

fn item(row: &Row) -> rusqlite::Result<WishlistItem> {
  let id = |i: usize| -> rusqlite::Result<Option<Uuid>> {
    row
      .get::<_, Option<String>>(i)?
      .map(|text| {
        text.parse().map_err(|e: uuid::Error| {
          rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, e.into())
        })
      })
      .transpose()
  };
  Ok(WishlistItem {
    id: id(0)?.ok_or(rusqlite::Error::InvalidColumnType(
      0,
      "id".to_string(),
      rusqlite::types::Type::Null,
    ))?,
    search_text: row.get(1)?,
    added_at: read_timestamp(&row.get::<_, String>(2)?)?,
    last_searched_at: row
      .get::<_, Option<String>>(3)?
      .map(|text| read_timestamp(&text))
      .transpose()?,
    last_search_id: id(4)?,
    last_new_files: row.get(5)?,
  })
}

const ITEM_COLUMNS: &str =
  "id, search_text, added_at, last_searched_at, last_search_id, last_new_files";

fn list(conn: &Connection) -> rusqlite::Result<Vec<WishlistItem>> {
  conn
    .prepare(&format!(
      "SELECT {ITEM_COLUMNS} FROM wishlist ORDER BY added_at, id"
    ))?
    .query_map([], item)?
    .collect()
}

/// The item searched longest ago, one never searched first.
fn next(conn: &Connection) -> rusqlite::Result<Option<WishlistItem>> {
  conn
    .query_row(
      &format!(
        "SELECT {ITEM_COLUMNS} FROM wishlist \
         ORDER BY last_searched_at IS NOT NULL, last_searched_at, added_at, id LIMIT 1"
      ),
      [],
      item,
    )
    .optional()
}

/// Marks the files `found` as seen by the item `id` in this turn, keeps the `kept` files it found
/// most recently, and records its turn; returns those not seen before, or `None` when the item
/// was removed meanwhile.
fn seen(
  conn: &mut Connection,
  id: Uuid,
  search: Uuid,
  found: &[(String, String)],
  kept: u32,
) -> rusqlite::Result<Option<Vec<(String, String)>>> {
  let tx = conn.transaction()?;
  let Some(turn) = tx
    .query_row(
      "UPDATE wishlist SET turns = turns + 1 WHERE id = ?1 RETURNING turns",
      [id.to_string()],
      |row| row.get::<_, i64>(0),
    )
    .optional()?
  else {
    return Ok(None);
  };
  let mut fresh = Vec::new();
  {
    let mut insert = tx.prepare_cached(
      "INSERT OR IGNORE INTO wishlist_seen (item_id, username, filename, last_turn) \
       VALUES (?1, ?2, ?3, ?4)",
    )?;
    let mut found_again = tx.prepare_cached(
      "UPDATE wishlist_seen SET last_turn = ?4 WHERE item_id = ?1 AND username = ?2 \
       AND filename = ?3",
    )?;
    let item_id = id.to_string();
    for (username, filename) in found {
      let file = (&item_id, username, filename, turn);
      if insert.execute(file)? > 0 {
        fresh.push((username.clone(), filename.clone()));
      } else {
        found_again.execute(file)?;
      }
    }
  }
  tx.execute(
    "DELETE FROM wishlist_seen WHERE item_id = ?1 AND (username, filename) IN ( \
       SELECT username, filename FROM wishlist_seen WHERE item_id = ?1 \
       ORDER BY last_turn DESC LIMIT -1 OFFSET ?2)",
    params![id.to_string(), kept],
  )?;
  tx.execute(
    "UPDATE wishlist SET last_searched_at = ?2, last_search_id = ?3, last_new_files = ?4 \
     WHERE id = ?1",
    params![
      id.to_string(),
      timestamp(Utc::now()),
      search.to_string(),
      u32::try_from(fresh.len()).unwrap_or(u32::MAX)
    ],
  )?;
  tx.commit()?;
  Ok(Some(fresh))
}

impl Searches {
  /// How often the server lets the wishlist search, while logged in and once it said.
  pub fn wishlist_interval(&self) -> Option<Duration> {
    let client = self.network.client();
    if !client.state().is_logged_in() {
      return None;
    }
    client
      .server_info()
      .wishlist_interval
      .filter(|interval| !interval.is_zero())
  }

  /// Every wishlist item, oldest first.
  pub async fn wishlist(&self) -> Result<Vec<WishlistItem>, ServiceError> {
    self.db.read(list).await.map_err(ServiceError::internal)
  }

  /// Adds `text` to the wishlist, trimmed; an item already there with the same text, ignoring
  /// case, is answered instead. Text a search would refuse is refused.
  pub async fn add_wish(&self, text: &str) -> Result<WishlistItem, ServiceError> {
    let text = text.trim().to_string();
    super::searchable(&text)?;
    if text.chars().count() > LONGEST {
      return Err(ServiceError::bad_request(format!(
        "The search text is longer than {LONGEST} characters"
      )));
    }
    let added = self
      .db
      .write(move |conn| {
        let tx = conn.transaction()?;
        let found = tx
          .query_row(
            &format!("SELECT {ITEM_COLUMNS} FROM wishlist WHERE lower(search_text) = lower(?1)"),
            [&text],
            item,
          )
          .optional()?;
        if let Some(found) = found {
          return Ok((found, false));
        }
        let id = Uuid::new_v4();
        tx.execute(
          "INSERT INTO wishlist (id, search_text, added_at) VALUES (?1, ?2, ?3)",
          params![id.to_string(), text, timestamp(Utc::now())],
        )?;
        let added = tx.query_row(
          &format!("SELECT {ITEM_COLUMNS} FROM wishlist WHERE id = ?1"),
          [id.to_string()],
          item,
        )?;
        tx.commit()?;
        Ok((added, true))
      })
      .await
      .map_err(ServiceError::internal)?;
    let (item, new) = added;
    if new {
      info!(id = %item.id, text = item.search_text, "wishlist item added");
    }
    Ok(item)
  }

  /// Removes the wishlist item `id` and what it found; 404 when there is none.
  pub async fn remove_wish(&self, id: Uuid) -> Result<(), ServiceError> {
    let removed = self
      .db
      .write(move |conn| {
        let tx = conn.transaction()?;
        tx.execute(
          "DELETE FROM wishlist_seen WHERE item_id = ?1",
          [id.to_string()],
        )?;
        let removed = tx.execute("DELETE FROM wishlist WHERE id = ?1", [id.to_string()])?;
        tx.commit()?;
        Ok(removed > 0)
      })
      .await
      .map_err(ServiceError::internal)?;
    if !removed {
      return Err(ServiceError::not_found(format!("No wishlist item {id}")));
    }
    info!(%id, "wishlist item removed");
    Ok(())
  }

  /// One turn of the wishlist: the item searched longest ago is searched with the server's
  /// wishlist search, and the files it finds that it had not found before are told of.
  pub async fn wishlist_turn(&self) -> RunOutcome {
    let failed = |error: String| RunOutcome {
      ending: JobEnding::Failed,
      error: Some(error),
      summary: None,
      job_id: None,
    };
    let item = match self.db.read(next).await {
      Ok(Some(item)) => item,
      Ok(None) => {
        return RunOutcome {
          ending: JobEnding::Succeeded,
          error: None,
          summary: Some("The wishlist is empty".to_string()),
          job_id: None,
        };
      }
      Err(e) => return failed(e.to_string()),
    };
    let request: SearchRequest = match serde_json::from_value(serde_json::json!({
      "searchText": item.search_text,
      "scope": { "type": "wishlist" },
    })) {
      Ok(request) => request,
      Err(e) => return failed(e.to_string()),
    };
    let search = match self.start(request, WAIT).await {
      Ok(search) => search,
      Err(e) => {
        debug!(
          text = item.search_text,
          error = e.message(),
          "wishlist search not started"
        );
        return failed(e.message().to_string());
      }
    };
    // the client's end is enough, as a search's responses are read from memory until its end
    // is written
    let ended = self
      .running()
      .get(&search.id)
      .map(|running| running.ended.subscribe());
    let ended = match ended {
      Some(mut ended) => match ended.wait_for(Option::is_some).await {
        Ok(state) => *state,
        Err(_) => {
          warn!(id = %search.id, "a wishlist search ended without saying");
          None
        }
      },
      // gone from the running searches, so its end is written
      None => match self.get(search.id, false).await {
        Ok(stored) => Some(stored.state),
        Err(e) => return failed(e.message().to_string()),
      },
    };
    // a failed search found nothing, so the item is not marked searched
    if ended == Some(SearchState::Completed(SearchOutcome::Errored)) {
      return failed(format!("The search for \"{}\" failed", item.search_text));
    }
    let responses = match self.responses(search.id).await {
      Ok(responses) => responses,
      Err(e) => return failed(e.message().to_string()),
    };
    let found: Vec<(String, String)> = responses
      .iter()
      .flat_map(|response| {
        response
          .files
          .iter()
          .map(|file| (response.username.clone(), file.filename.clone()))
      })
      .collect();
    let (id, search_id) = (item.id, search.id);
    let fresh = match self
      .db
      .write(move |conn| seen(conn, id, search_id, &found, KEPT))
      .await
    {
      Ok(Some(fresh)) => fresh,
      Ok(None) => {
        debug!(id = %item.id, "wishlist item removed during its search");
        return RunOutcome {
          ending: JobEnding::Succeeded,
          error: None,
          summary: Some(format!(
            "Searched for \"{}\", which was removed from the wishlist meanwhile",
            item.search_text
          )),
          job_id: None,
        };
      }
      Err(e) => return failed(e.to_string()),
    };
    let count = u32::try_from(fresh.len()).unwrap_or(u32::MAX);
    if count > 0 {
      let mut usernames: Vec<String> = Vec::new();
      for (username, _) in &fresh {
        if !usernames.contains(username) && usernames.len() < NAMED {
          usernames.push(username.clone());
        }
      }
      info!(id = %item.id, text = item.search_text, new = count, "wishlist search found new files");
      self
        .live
        .publish(LiveFrame::SearchWishlistFound(WishlistFound {
          item_id: item.id,
          search_text: item.search_text.clone(),
          search_id: search.id,
          new_files: count,
          usernames,
        }));
    }
    RunOutcome {
      ending: JobEnding::Succeeded,
      error: None,
      summary: Some(format!(
        "Searched for \"{}\": {}",
        item.search_text,
        if count == 0 {
          "no new files".to_string()
        } else {
          crate::wording::counted(count, "new file", "new files")
        }
      )),
      job_id: None,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[tokio::test]
  async fn a_wishlist_turn_tells_only_of_files_it_had_not_found() {
    let db = crate::db::Database::memory(&super::super::store::SCHEMA).await;
    let item = Uuid::new_v4();
    let at = timestamp(Utc::now());
    let id = item.to_string();
    db.write(move |conn| {
      conn.execute(
        "INSERT INTO wishlist (id, search_text, added_at) VALUES (?1, 'animals', ?2)",
        params![id, at],
      )
    })
    .await
    .unwrap();
    let file = |user: &str, name: &str| (user.to_string(), name.to_string());
    let turn = |found: Vec<(String, String)>| {
      let db = db.clone();
      async move {
        db.write(move |conn| seen(conn, item, Uuid::new_v4(), &found, KEPT))
          .await
          .unwrap()
          .unwrap()
      }
    };
    let first = turn(vec![file("alice", "a\\1.flac"), file("bob", "b\\1.flac")]).await;
    assert_eq!(first.len(), 2, "everything is new the first time");
    let second = turn(vec![
      file("alice", "a\\1.flac"),
      file("alice", "a\\2.flac"),
      file("carol", "a\\1.flac"),
    ])
    .await;
    assert_eq!(
      second,
      [file("alice", "a\\2.flac"), file("carol", "a\\1.flac")]
    );
    let items = db.read(list).await.unwrap();
    assert_eq!(items[0].last_new_files, 2);
    assert!(items[0].last_search_id.is_some());
    assert_eq!(db.read(next).await.unwrap().unwrap().id, item);

    let gone = Uuid::new_v4();
    let found = vec![file("dave", "d\\1.flac")];
    let removed = db
      .write(move |conn| seen(conn, gone, Uuid::new_v4(), &found, KEPT))
      .await
      .unwrap();
    assert_eq!(
      removed, None,
      "an item removed during its turn sees nothing"
    );
    let rows: i64 = db
      .read(|conn| conn.query_row("SELECT count(*) FROM wishlist_seen", [], |r| r.get(0)))
      .await
      .unwrap();
    assert_eq!(rows, 4, "and keeps no files for it");
  }

  #[tokio::test]
  async fn an_item_keeps_the_files_it_found_most_recently() {
    let db = crate::db::Database::memory(&super::super::store::SCHEMA).await;
    let item = Uuid::new_v4();
    let (id, at) = (item.to_string(), timestamp(Utc::now()));
    db.write(move |conn| {
      conn.execute(
        "INSERT INTO wishlist (id, search_text, added_at) VALUES (?1, 'animals', ?2)",
        params![id, at],
      )
    })
    .await
    .unwrap();
    let files = |names: &[&str]| -> Vec<(String, String)> {
      names
        .iter()
        .map(|name| ("alice".to_string(), (*name).to_string()))
        .collect()
    };
    let turn = |found: Vec<(String, String)>| {
      let db = db.clone();
      async move {
        db.write(move |conn| seen(conn, item, Uuid::new_v4(), &found, 3))
          .await
          .unwrap()
          .unwrap()
      }
    };
    turn(files(&["a", "b"])).await;
    turn(files(&["c"])).await;
    // `a` found again stays, `b` found longest ago goes
    let fresh = turn(files(&["a", "d"])).await;
    assert_eq!(fresh, files(&["d"]));
    let mut kept: Vec<String> = db
      .read(|conn| {
        conn
          .prepare("SELECT filename FROM wishlist_seen")?
          .query_map([], |row| row.get(0))?
          .collect()
      })
      .await
      .unwrap();
    kept.sort();
    assert_eq!(kept, ["a", "c", "d"]);
    assert_eq!(
      turn(files(&["b"])).await,
      files(&["b"]),
      "a file forgotten is new"
    );
  }

  #[tokio::test]
  async fn text_with_nothing_to_send_is_refused_and_a_failed_turn_leaves_its_item_unsearched() {
    use crate::testing::soulseek::{self, Server};

    let app = soulseek::app("").await;
    let searches = app.state.searches.clone();
    assert!(searches.add_wish("-live").await.is_err());
    assert!(searches.add_wish("a b").await.is_err());
    let server = Server::silent().await;
    server.login(&app).await;
    // an item the client refuses to search, written past the check
    let at = timestamp(Utc::now());
    searches
      .db
      .write(move |conn| {
        conn.execute(
          "INSERT INTO wishlist (id, search_text, added_at) VALUES (?1, 'a b', ?2)",
          params![Uuid::new_v4().to_string(), at],
        )
      })
      .await
      .unwrap();
    let outcome = searches.wishlist_turn().await;
    assert_eq!(outcome.ending, JobEnding::Failed);
    let items = searches.wishlist().await.unwrap();
    assert_eq!(items[0].last_searched_at, None);
  }
}
