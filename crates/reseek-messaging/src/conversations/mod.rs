//! Private conversations: a message received is stored, then pushed and raised; one sent goes to
//! the server, then is stored; reading a conversation acknowledges its messages to the server,
//! which then stops delivering them again at each login. The server's own notices are kept in a
//! conversation of their own, acknowledged at once and never unread.

pub mod store;

use api_types::events::{Event, PrivateMessageReceived};
use api_types::live::LiveFrame;
use api_types::messaging::conversations::{
  Conversation, ConversationListQuery, ConversationMessage, ConversationMessagesQuery,
  ConversationUpdate, PrivateMessage,
};
use api_types::messaging::{ExportFormat, NotifyLevel, ServerMessage};
use api_types::users::blocking::BlockScope;
use chrono::{DateTime, Utc};
use http::Response;
use reseek_core::body::Streamed;
use reseek_core::error::ServiceError;
use reseek_shares::db::DbError;
use reseek_shares::lock;
use reseek_users::Touch;
use soulseek_client::{Error as ClientError, ErrorKind};
use tracing::{Instrument, debug, info, trace, warn};

use super::{Messaging, export};
use store::{Inbound, SERVER};

/// How many messages a conversation is read with.
const WINDOW: u32 = 100;

fn internal(error: DbError) -> ServiceError {
  ServiceError::internal(error)
}

fn no_conversation(username: &str) -> ServiceError {
  ServiceError::not_found(format!("There is no conversation with {username}"))
}

/// `text` on one line, as a private message has to be: the server drops one holding a line
/// break, in either direction, and tells the sender nothing. Each run of line breaks becomes one
/// space and trailing whitespace goes.
fn one_line(text: &str) -> String {
  let mut line = String::with_capacity(text.len());
  let mut in_break = false;
  for c in text.chars() {
    let breaks = c == '\n' || c == '\r';
    if !breaks {
      line.push(c);
    } else if !in_break {
      line.push(' ');
    }
    in_break = breaks;
  }
  line.truncate(line.trim_end().len());
  line
}

/// The answer to a request the server could not take: 409 while not logged in, else 502.
pub(super) fn unsent(error: ClientError) -> ServiceError {
  match error.kind() {
    ErrorKind::InvalidOperation => ServiceError::conflict("Not logged in", Some(error.to_string())),
    _ => ServiceError::upstream("Could not reach the server", Some(error.to_string())),
  }
}

impl Messaging {
  /// A private message from a user not blocked from messaging us: stored, then pushed, raised
  /// and counted unread. It stays unacknowledged until it is read, so the server delivers it
  /// again at the next login until then; one the store refused is left to that. A message
  /// stored already is raised again but not pushed.
  pub(super) async fn received(&self, message: soulseek_client::PrivateMessage) {
    let inbound = Inbound {
      id: message.id,
      timestamp: DateTime::<Utc>::from(message.timestamp),
      username: message.username,
      message: message.message,
      replayed: message.replayed,
    };
    let username = inbound.username.clone();
    let notice = username == SERVER;
    let now = Utc::now();
    let active = self.active.clone();
    let stored = self
      .db
      .write(move |conn| {
        let tx = conn.transaction()?;
        if notice {
          store::ensure(&tx, SERVER)?;
        } else {
          store::activate(&tx, &inbound.username)?;
        }
        let stored = store::receive(&tx, &inbound)?;
        tx.commit()?;
        if !notice {
          lock(&active).insert(inbound.username);
        }
        Ok(stored)
      })
      .await;
    let (stored, new) = match stored {
      Ok(stored) => stored,
      Err(e) => {
        return warn!(
          username,
          error = %e,
          "private message not stored; the server delivers it again at the next login"
        );
      }
    };
    debug!(
      username,
      id = ?stored.id,
      replayed = stored.was_replayed,
      new,
      "private message stored"
    );
    trace!(username, text = stored.message, "private message text");
    if notice {
      info!("server notice received");
      if let Err(e) = self.acknowledge_ids(SERVER, &[message.id]).await {
        debug!(error = ?e, "server notice not acknowledged; it comes again at the next login");
      }
      // this push is what clients announce at once; one from the offline store is no news
      if new && !stored.was_replayed {
        self
          .live
          .publish(LiveFrame::ApplicationServerMessage(ServerMessage {
            message: stored.message.clone(),
            received_at: now,
          }));
      }
    } else {
      self
        .events
        .raise(Event::PrivateMessageReceived(PrivateMessageReceived {
          version: 0,
          message: stored.clone(),
        }));
      self.watch_peer(&username);
      // one sent while we were not logged in is not answered: we were not there to be away
      if new
        && !stored.was_replayed
        && let Some(reply) = self.reply_for(&username)
      {
        self.auto_reply(&username, reply);
      }
    }
    // clients announce a pushed message unless it came from the offline store, so a repeat is
    // not pushed as one; the conversation update carries it, unread again, and its count
    let (pushed, redelivered) = if new {
      (Some(stored), None)
    } else {
      (None, Some(stored))
    };
    // the conversation goes first, so a client has its notification level when the message comes
    if !notice {
      self.conversation_changed(&username, redelivered).await;
      // after the user's summary is dropped, since the touch may wait for room in its queue
      self.users.touch(&username, Touch::MessageIn).await;
    }
    if let Some(message) = pushed {
      self
        .live
        .publish(LiveFrame::ConversationsMessage(ConversationMessage {
          username,
          message,
        }));
    }
  }

  /// Pushes the conversation with `username` as it is now, with `redelivered` when the server
  /// delivered that message again, and the unread counts. One push at a time, each reading the
  /// conversation after the one before it was sent, so a push read before a change is never sent
  /// after it. The user's summary, which counts their messages, is read anew from here on.
  async fn conversation_changed(&self, username: &str, redelivered: Option<PrivateMessage>) {
    self.users.conversation_changed(username).await;
    let _pushing = self.conversations_pushing.lock().await;
    let name = username.to_string();
    match self
      .db
      .read(move |conn| store::conversation(conn, &name))
      .await
    {
      Ok(Some(conversation)) => {
        self
          .live
          .publish(LiveFrame::ConversationsUpdate(ConversationUpdate {
            conversation,
            redelivered,
          }));
      }
      Ok(None) => {}
      Err(e) => warn!(username, error = %e, "conversation not read to push it"),
    }
    self.unread.changed();
  }

  /// Watches the peer of an open conversation, so its presence is known, while logged in.
  fn watch_peer(&self, username: &str) {
    if !self.logged_in_now() || self.users.kept_watched(username) {
      return;
    }
    let (users, client, username) = (
      self.users.clone(),
      self.client().clone(),
      username.to_string(),
    );
    self
      .tasks
      .spawn(async move { users.watch(&client, &username).await }.in_current_span());
  }

  /// After a login: the peers of the open conversations are watched.
  pub(super) fn watch_conversations(&self) {
    let peers: Vec<String> = lock(&self.active).iter().cloned().collect();
    for peer in peers {
      self.watch_peer(&peer);
    }
  }

  /// Tells the server the messages from `username` with `ids` were read, and marks them so;
  /// the first that cannot be told stops it and is the error, the ones told before stay
  /// marked.
  async fn acknowledge_ids(&self, username: &str, ids: &[u32]) -> Result<(), ServiceError> {
    let mut told = Vec::new();
    let mut failed = None;
    for &id in ids {
      match self.client().users().acknowledge_message(id).await {
        Ok(()) => told.push(id),
        Err(e) => {
          failed = Some(e);
          break;
        }
      }
    }
    if !told.is_empty() {
      let name = username.to_string();
      self
        .db
        .write(move |conn| store::acknowledged(conn, &name, &told))
        .await
        .map_err(internal)?;
    }
    match failed {
      Some(error) => Err(unsent(error)),
      None => Ok(()),
    }
  }

  pub(super) async fn conversations(
    &self,
    query: ConversationListQuery,
  ) -> Result<Vec<Conversation>, ServiceError> {
    self
      .db
      .read(move |conn| store::list(conn, &query))
      .await
      .map_err(internal)
  }

  pub(super) async fn conversation(
    &self,
    username: &str,
    include_messages: bool,
  ) -> Result<Conversation, ServiceError> {
    let name = username.to_string();
    let found = self
      .db
      .read(move |conn| {
        let Some(mut conversation) = store::conversation(conn, &name)? else {
          return Ok(None);
        };
        if include_messages {
          conversation.messages = Some(store::messages(conn, &name, None, None, WINDOW, false)?);
        }
        Ok(Some(conversation))
      })
      .await
      .map_err(internal)?;
    found.ok_or_else(|| no_conversation(username))
  }

  pub(super) async fn conversation_messages(
    &self,
    username: &str,
    query: ConversationMessagesQuery,
  ) -> Result<Vec<PrivateMessage>, ServiceError> {
    let name = username.to_string();
    self
      .db
      .read(move |conn| {
        if !store::exists(conn, &name)? {
          return Ok(None);
        }
        let page = store::messages(
          conn,
          &name,
          query.before,
          query.after,
          query.limit,
          query.un_acknowledged_only,
        )?;
        Ok(Some(page))
      })
      .await
      .map_err(internal)?
      .ok_or_else(|| no_conversation(username))
  }

  /// Sends a private message someone wrote to `username`, as [`Messaging::send`] does.
  pub(super) async fn send_private(
    &self,
    username: &str,
    message: String,
  ) -> Result<(), ServiceError> {
    self.send(username, message, false).await
  }

  /// Sends a private message to `username`, on one line, and opens the conversation and stores
  /// what was sent once the server took it, marked when it is the `auto_reply` sent while we
  /// are away; a user blocked from messages is refused, as is a text of line breaks alone. It
  /// runs to its end, so a message the server took is stored even when the request is dropped.
  pub(super) async fn send(
    &self,
    username: &str,
    message: String,
    auto_reply: bool,
  ) -> Result<(), ServiceError> {
    let username = username.to_string();
    self
      .to_the_end(move |this| async move { this.send_now(&username, message, auto_reply).await })
      .await?
  }

  async fn send_now(
    &self,
    username: &str,
    message: String,
    auto_reply: bool,
  ) -> Result<(), ServiceError> {
    if self.users.is_blocked(username, None, BlockScope::Messages) {
      return Err(ServiceError::forbidden("The user is blocked"));
    }
    let message = one_line(&message);
    if message.is_empty() {
      return Err(ServiceError::bad_request("The message is empty"));
    }
    self
      .client()
      .users()
      .message(username, &message)
      .await
      .map_err(unsent)?;
    // the conversation opens once the server took the message
    let name = username.to_string();
    let active = self.active.clone();
    let sent = self
      .db
      .write(move |conn| {
        let now = Utc::now();
        let tx = conn.transaction()?;
        store::activate(&tx, &name)?;
        let sent = store::sent(&tx, &name, &message, auto_reply, now)?;
        tx.commit()?;
        lock(&active).insert(name);
        Ok(sent)
      })
      .await
      .map_err(|e| {
        warn!(username, error = %e, "private message sent but not stored");
        internal(e)
      })?;
    debug!(username, local_id = sent.local_id, "private message sent");
    self
      .live
      .publish(LiveFrame::ConversationsMessage(ConversationMessage {
        username: username.to_string(),
        message: sent,
      }));
    self.conversation_changed(username, None).await;
    self.users.touch(username, Touch::MessageOut).await;
    self.watch_peer(username);
    Ok(())
  }

  /// Whether there is a conversation with `username`, else its 404.
  async fn existing(&self, username: &str) -> Result<(), ServiceError> {
    let name = username.to_string();
    if self
      .db
      .read(move |conn| store::exists(conn, &name))
      .await
      .map_err(internal)?
    {
      Ok(())
    } else {
      Err(no_conversation(username))
    }
  }

  pub(super) async fn acknowledge_all(&self, username: &str) -> Result<(), ServiceError> {
    self.existing(username).await?;
    let name = username.to_string();
    let ids = self
      .db
      .read(move |conn| store::unacknowledged(conn, &name))
      .await
      .map_err(internal)?;
    let told = self.acknowledge_ids(username, &ids).await;
    self.conversation_changed(username, None).await;
    told
  }

  pub(super) async fn acknowledge(&self, username: &str, id: u32) -> Result<(), ServiceError> {
    let name = username.to_string();
    if !self
      .db
      .read(move |conn| store::has_message(conn, &name, id))
      .await
      .map_err(internal)?
    {
      return Err(ServiceError::not_found(format!(
        "There is no message {id} from {username}"
      )));
    }
    let told = self.acknowledge_ids(username, &[id]).await;
    self.conversation_changed(username, None).await;
    told
  }

  /// Acknowledges a conversation and closes it; with `purge` its messages are deleted.
  pub(super) async fn close(&self, username: &str, purge: bool) -> Result<(), ServiceError> {
    self.acknowledge_all(username).await?;
    self.closed(username, purge).await
  }

  /// Closes the conversation with `username` and deletes its messages, for a user forgotten:
  /// what can be acknowledged is, and the server delivers the rest again at the next login.
  pub async fn purge(&self, username: &str) -> Result<(), ServiceError> {
    if let Err(e) = self.acknowledge_all(username).await {
      if e.status() == http::StatusCode::NOT_FOUND {
        return Ok(());
      }
      debug!(username, error = ?e, "messages of a forgotten user not acknowledged");
    }
    self.closed(username, true).await
  }

  async fn closed(&self, username: &str, purge: bool) -> Result<(), ServiceError> {
    let name = username.to_string();
    let active = self.active.clone();
    self
      .db
      .write(move |conn| {
        store::close(conn, &name, purge)?;
        lock(&active).remove(&name);
        Ok(())
      })
      .await
      .map_err(internal)?;
    debug!(username, purge, "conversation closed");
    self.conversation_changed(username, None).await;
    Ok(())
  }

  pub(super) async fn export_conversation(
    &self,
    username: &str,
    format: ExportFormat,
  ) -> Result<Response<Streamed>, ServiceError> {
    self.existing(username).await?;
    let name = username.to_string();
    let messages = self
      .db
      .read(move |conn| store::all(conn, &name))
      .await
      .map_err(internal)?;
    // with no account configured, our own messages are written without an author
    let us = self.us().unwrap_or_default();
    export::conversation(username, &us, &messages, format)
  }

  pub(super) async fn set_conversation_notify(
    &self,
    username: &str,
    notify: NotifyLevel,
  ) -> Result<(), ServiceError> {
    let name = username.to_string();
    self
      .db
      .write(move |conn| store::set_notify(conn, &name, notify))
      .await
      .map_err(internal)?;
    self.conversation_changed(username, None).await;
    Ok(())
  }

  pub(super) async fn set_draft(&self, username: &str, draft: String) -> Result<(), ServiceError> {
    let name = username.to_string();
    self
      .db
      .write(move |conn| store::set_draft(conn, &name, &draft))
      .await
      .map_err(internal)
  }
}

#[cfg(test)]
mod tests {
  use std::sync::{Mutex, mpsc};
  use std::time::SystemTime;

  use api_types::users::MessageCounts;
  use chrono::{DateTime, Utc};
  use http::StatusCode;
  use reseek_shares::db::{Database, Location};
  use reseek_shares::lock;
  use reseek_users::UserService;
  use rusqlite::Connection;
  use tokio::sync::oneshot;

  use super::one_line;
  use crate::harness::{Harness, messaging, messaging_reading};
  use crate::{SCHEMA, message_figures};

  // the clock stands still, so the user touch writer, which gathers for a second, never writes
  #[tokio::test(start_paused = true)]
  async fn a_users_summary_counts_a_message_once_it_is_stored() {
    let harness = messaging("").await;
    let message = |id| soulseek_client::PrivateMessage {
      id,
      timestamp: SystemTime::now(),
      username: "alice".into(),
      message: format!("hello {id}"),
      replayed: false,
    };
    let summary = || async { harness.users.summary("alice").await.unwrap() };
    harness.messaging.received(message(1)).await;
    assert_eq!(summary().await.unread_messages, 1);
    harness.messaging.received(message(2)).await;
    let after = summary().await;
    assert_eq!(after.unread_messages, 2);
    assert_eq!(after.figures.messages.inbound, 2);
  }

  /// A user whose next read of their message figures a test holds once it has read.
  struct Held {
    username: &'static str,
    /// told when the read has read
    has_read: oneshot::Sender<()>,
    /// what the read then waits for
    go_on: mpsc::Receiver<()>,
  }

  static HELD: Mutex<Vec<Held>> = Mutex::new(Vec::new());

  /// The engine's read of a user's message figures, which waits after it read for the test
  /// holding that user.
  fn held_figures(
    conn: &Connection,
    username: &str,
  ) -> rusqlite::Result<(MessageCounts, Option<DateTime<Utc>>)> {
    let read = message_figures(conn, username);
    let held = {
      let mut held = lock(&HELD);
      let at = held.iter().position(|held| held.username == username);
      at.map(|at| held.swap_remove(at))
    };
    if let Some(held) = held {
      held.has_read.send(()).expect("the test waits for the read");
      held.go_on.recv().expect("the test lets the read go on");
    }
    read
  }

  /// A message from `username` stored while `reading`, a read of theirs that takes their
  /// figures, has read them and not kept them yet; their summary after counts the message.
  async fn a_message_stored_during_a_figure_read_is_counted_after_it(
    username: &'static str,
    reading: impl AsyncFnOnce(&Harness),
  ) {
    // in a file, as the daemon's is: reads have connections of their own there, so a message
    // is stored while one of them is held
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&SCHEMA, &Location::on_disk(dir.path()))
      .await
      .unwrap();
    let harness = messaging_reading("", db.clone(), held_figures).await;
    let message = soulseek_client::PrivateMessage {
      id: 1,
      timestamp: SystemTime::now(),
      username: username.into(),
      message: "hello".into(),
      replayed: false,
    };
    let (has_read, got_there) = oneshot::channel();
    let (go_on, resume) = mpsc::channel();
    lock(&HELD).push(Held {
      username,
      has_read,
      go_on: resume,
    });
    let storing = async {
      got_there.await.unwrap();
      let stored = harness.messaging.received(message);
      // the held read goes on once the message is in the database, which is before the store
      // asks for the user's figures to be forgotten
      let waited = async {
        loop {
          let read = db.read(move |conn| message_figures(conn, username));
          if read.await.unwrap().0.inbound == 1 {
            break;
          }
        }
        go_on.send(()).unwrap();
      };
      tokio::join!(stored, waited);
    };
    tokio::join!(reading(&harness), storing);
    let summary = harness.users.summary(username).await.unwrap();
    assert_eq!(summary.unread_messages, 1);
  }

  // the clock stands still, so the user touch writer never writes. each test has a user of its
  // own, since the held reads are found by user
  #[tokio::test(start_paused = true)]
  async fn figures_a_profile_read_before_a_message_was_stored_are_not_kept_after_it() {
    let profile = async |harness: &Harness| {
      harness.users.profile("alice", false).await.unwrap();
    };
    a_message_stored_during_a_figure_read_is_counted_after_it("alice", profile).await;
  }

  #[tokio::test(start_paused = true)]
  async fn a_summary_built_before_a_message_was_stored_is_not_kept_after_it() {
    let summary = async |harness: &Harness| {
      harness.users.summary("bob").await.unwrap();
    };
    a_message_stored_during_a_figure_read_is_counted_after_it("bob", summary).await;
  }

  #[tokio::test]
  async fn a_message_the_server_did_not_take_opens_no_conversation() {
    let harness = messaging("").await;
    let messaging = &harness.messaging;
    let sent = messaging.send_private("alice", "hello".into()).await;
    assert_eq!(
      sent.unwrap_err().status(),
      StatusCode::CONFLICT,
      "not logged in"
    );
    let read = messaging.conversation("alice", true).await;
    assert_eq!(read.unwrap_err().status(), StatusCode::NOT_FOUND);
  }

  #[test]
  fn a_private_message_goes_on_one_line() {
    assert_eq!(one_line("one\ntwo"), "one two");
    assert_eq!(one_line("one\r\ntwo"), "one two");
    assert_eq!(one_line("one\n\r\n\ntwo\rthree"), "one two three");
    assert_eq!(one_line("\nkept  apart  "), " kept  apart");
    assert_eq!(one_line("trailing \n\r\n"), "trailing");
    assert_eq!(one_line("\n\r\n"), "");
  }
}
