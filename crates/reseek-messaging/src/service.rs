//! The messaging calls of the API, each answered by the engine's own method of the same name.

use api_types::Page;
use api_types::messaging::conversations::{
  Conversation, ConversationHistory, ConversationListQuery, ConversationMessagesQuery,
};
use api_types::messaging::rooms::{
  JoinRoom, JoinedRoom, Room, RoomHistory, RoomHistoryList, RoomInfo, RoomMessagesQuery,
  RoomTicker, RoomUser,
};
use api_types::messaging::{
  ChatPin, ChatPins, ExportFormat, MessageHit, MessageSearchQuery, NotifyLevel,
};
use api_types::state::OwnStatus;
use async_trait::async_trait;
use http::Response;
use reseek_core::body::Streamed;
use reseek_core::error::ServiceError;

use super::Messaging;
use crate::{Joined, MessagingService};

#[async_trait]
impl MessagingService for Messaging {
  async fn conversations(
    &self,
    query: ConversationListQuery,
  ) -> Result<Vec<Conversation>, ServiceError> {
    Messaging::conversations(self, query).await
  }

  async fn conversation(
    &self,
    username: &str,
    include_messages: bool,
  ) -> Result<Conversation, ServiceError> {
    Messaging::conversation(self, username, include_messages).await
  }

  async fn conversation_messages(
    &self,
    username: &str,
    query: ConversationMessagesQuery,
  ) -> Result<ConversationHistory, ServiceError> {
    Messaging::conversation_messages(self, username, query).await
  }

  async fn send_private(&self, username: &str, message: String) -> Result<(), ServiceError> {
    Messaging::send_private(self, username, message).await
  }

  async fn acknowledge_all(&self, username: &str) -> Result<(), ServiceError> {
    Messaging::acknowledge_all(self, username).await
  }

  async fn acknowledge(&self, username: &str, id: u32) -> Result<(), ServiceError> {
    Messaging::acknowledge(self, username, id).await
  }

  async fn close(&self, username: &str, purge: bool) -> Result<(), ServiceError> {
    Messaging::close(self, username, purge).await
  }

  async fn export_conversation(
    &self,
    username: &str,
    format: ExportFormat,
  ) -> Result<Response<Streamed>, ServiceError> {
    Messaging::export_conversation(self, username, format).await
  }

  async fn set_conversation_notify(
    &self,
    username: &str,
    notify: NotifyLevel,
  ) -> Result<(), ServiceError> {
    Messaging::set_conversation_notify(self, username, notify).await
  }

  async fn set_draft(&self, username: &str, draft: String) -> Result<(), ServiceError> {
    Messaging::set_draft(self, username, draft).await
  }

  async fn pins(&self) -> Result<ChatPins, ServiceError> {
    Messaging::pins(self).await
  }

  async fn set_pins(&self, pins: Vec<ChatPin>) -> Result<ChatPins, ServiceError> {
    Messaging::set_pins(self, pins).await
  }

  async fn joined_rooms(&self) -> Result<Vec<JoinedRoom>, ServiceError> {
    Messaging::joined_rooms(self).await
  }

  async fn room(&self, room: &str) -> Result<Room, ServiceError> {
    Messaging::room(self, room).await
  }

  async fn room_users(&self, room: &str) -> Result<Vec<RoomUser>, ServiceError> {
    Messaging::room_users(self, room)
  }

  async fn room_messages(
    &self,
    room: &str,
    query: RoomMessagesQuery,
  ) -> Result<RoomHistory, ServiceError> {
    Messaging::room_messages(self, room, query).await
  }

  async fn join(&self, request: JoinRoom) -> Result<Joined, ServiceError> {
    Messaging::join(self, request).await
  }

  async fn leave(&self, room: &str) -> Result<(), ServiceError> {
    Messaging::leave(self, room).await
  }

  async fn send_room(&self, room: &str, message: String) -> Result<(), ServiceError> {
    Messaging::send_room(self, room, message).await
  }

  async fn set_ticker(&self, room: &str, ticker: String) -> Result<(), ServiceError> {
    Messaging::set_ticker(self, room, ticker).await
  }

  async fn tickers(&self, room: &str) -> Result<Vec<RoomTicker>, ServiceError> {
    Messaging::tickers(self, room)
  }

  async fn add_member(&self, room: &str, username: &str) -> Result<(), ServiceError> {
    Messaging::add_member(self, room, username).await
  }

  async fn remove_member(&self, room: &str, username: &str) -> Result<(), ServiceError> {
    Messaging::remove_member(self, room, username).await
  }

  async fn add_operator(&self, room: &str, username: &str) -> Result<(), ServiceError> {
    Messaging::add_operator(self, room, username).await
  }

  async fn remove_operator(&self, room: &str, username: &str) -> Result<(), ServiceError> {
    Messaging::remove_operator(self, room, username).await
  }

  async fn drop_membership(&self, room: &str) -> Result<(), ServiceError> {
    Messaging::drop_membership(self, room).await
  }

  async fn drop_ownership(&self, room: &str) -> Result<(), ServiceError> {
    Messaging::drop_ownership(self, room).await
  }

  async fn available_rooms(&self) -> Result<Vec<RoomInfo>, ServiceError> {
    Messaging::available_rooms(self).await
  }

  async fn mark_read(&self, room: &str, local_id: i64) -> Result<(), ServiceError> {
    Messaging::mark_read(self, room, local_id).await
  }

  async fn set_room_notify(&self, room: &str, notify: NotifyLevel) -> Result<(), ServiceError> {
    Messaging::set_room_notify(self, room, notify).await
  }

  async fn room_history(&self, room: Option<String>) -> Result<RoomHistoryList, ServiceError> {
    Messaging::room_history(self, room).await
  }

  async fn stored_messages(
    &self,
    room: &str,
    query: RoomMessagesQuery,
  ) -> Result<RoomHistory, ServiceError> {
    Messaging::stored_messages(self, room, query).await
  }

  async fn delete_history(&self, room: &str) -> Result<(), ServiceError> {
    Messaging::delete_history(self, room).await
  }

  async fn export_room(
    &self,
    room: &str,
    format: ExportFormat,
  ) -> Result<Response<Streamed>, ServiceError> {
    Messaging::export_room(self, room, format).await
  }

  async fn search(&self, query: MessageSearchQuery) -> Result<Page<MessageHit>, ServiceError> {
    Messaging::search(self, query).await
  }

  async fn set_status(&self, status: OwnStatus, by: &str) -> Result<(), ServiceError> {
    Messaging::set_status(self, status, by).await
  }
}
