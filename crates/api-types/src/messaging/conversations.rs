//! Private conversations: the conversation, its messages, the push frames about them, and the
//! bodies and queries of the conversation calls.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::messaging::NotifyLevel;

/// Which way a private message went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MessageDirection {
  /// from the peer to us
  In,
  /// from us to the peer
  Out,
}

/// One private message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PrivateMessage {
  /// the message's id in this daemon, increasing in the order messages were stored
  pub local_id: i64,
  /// the id the server gave an inbound message, null for an outbound one, which the server
  /// gives no id
  pub id: Option<u32>,
  /// inbound: when the server says it was sent, to the second; outbound: when we sent it
  pub timestamp: DateTime<Utc>,
  /// the peer, whichever way the message went
  #[schema(example = "alice")]
  pub username: String,
  /// which way it went
  pub direction: MessageDirection,
  /// the text, verbatim
  pub message: String,
  /// inbound: the server was told we read it; outbound: always true
  pub is_acknowledged: bool,
  /// inbound: first delivered from the server's offline store, so it was sent while we were not
  /// logged in; outbound: always false
  pub was_replayed: bool,
  /// outbound: sent on its own, as the answer to the first message from the peer while we were
  /// away; inbound: always false
  pub auto_reply: bool,
}

/// A private conversation with one peer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
  /// the peer
  #[schema(example = "alice")]
  pub username: String,
  /// false once the conversation was closed; the next message either way opens it again
  pub is_active: bool,
  /// the conversation holds the server's own notices, which cannot be answered and never
  /// count as unread
  pub is_server_notice: bool,
  /// inbound messages not acknowledged
  pub un_acknowledged_message_count: u32,
  /// `unAcknowledgedMessageCount` is above zero
  pub has_un_acknowledged_messages: bool,
  /// which messages notify
  pub notify: NotifyLevel,
  /// the unsent text the UI saved for the conversation, empty when none
  pub draft: String,
  /// the newest message either way, null when none is stored
  pub last_message: Option<PrivateMessage>,
  /// the newest messages, oldest first; null in lists and frames and unless asked for
  pub messages: Option<Vec<PrivateMessage>>,
}

/// The state of our conversation with a user, as a user profile shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConversationSummary {
  /// the conversation is open
  pub is_active: bool,
  /// inbound messages not acknowledged
  pub un_acknowledged_message_count: u32,
}

/// The query of `GET /conversations`. Conversations are listed by username.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct ConversationListQuery {
  /// also list closed conversations
  #[serde(default)]
  pub include_inactive: bool,
  /// list only conversations with unacknowledged messages
  #[serde(default)]
  pub unacknowledged_only: bool,
  /// also list the conversation holding the server's notices
  #[serde(default)]
  pub include_server: bool,
}

fn default_true() -> bool {
  true
}

/// The query of `GET /conversations/{username}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct ConversationQuery {
  /// include the newest 100 messages
  #[serde(default = "default_true")]
  #[param(default = true)]
  pub include_messages: bool,
}

/// Returns 100, the `limit` of a page of private messages that leaves it out.
fn default_message_limit() -> u32 {
  100
}

/// The query of `GET /conversations/{username}/messages`, which returns a page of messages
/// oldest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct ConversationMessagesQuery {
  /// only unacknowledged messages
  #[serde(default)]
  pub unacknowledged_only: bool,
  /// only messages stored before the one with this `localId`, the newest when left out
  pub before_local_id: Option<i64>,
  /// only messages stored after the one with this `localId`, the page then holding the oldest
  /// of them
  pub after_local_id: Option<i64>,
  /// how many messages the page holds at most
  #[serde(default = "default_message_limit")]
  #[param(minimum = 1, maximum = 1000, default = default_message_limit)]
  pub limit: u32,
}

/// One page of a conversation's messages, the reply of `GET /conversations/{username}/messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConversationHistory {
  /// the messages, oldest first
  pub messages: Vec<PrivateMessage>,
  /// older messages exist, or with `afterLocalId` newer ones
  pub has_more: bool,
}

/// The query of `DELETE /conversations/{username}`, which acknowledges every message and
/// closes the conversation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct CloseConversationQuery {
  /// also delete the stored messages
  #[serde(default)]
  pub purge: bool,
}

/// The unsent text of a conversation, the body of `PUT /conversations/{username}/draft`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConversationDraft {
  /// the text, at most 4 KiB
  pub draft: String,
}

/// A private message was stored, inbound or sent, the data of a `conversations.message`
/// frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConversationMessage {
  /// the peer
  pub username: String,
  /// the message
  pub message: PrivateMessage,
}

/// A conversation was opened, acknowledged or closed, the data of a `conversations.update`
/// frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConversationUpdate {
  /// the conversation, without its messages
  pub conversation: Conversation,
  /// the message the server delivered again, unread once more, when that is what changed: a
  /// client that holds it shows it unread, and does not announce it as new
  pub redelivered: Option<PrivateMessage>,
}
