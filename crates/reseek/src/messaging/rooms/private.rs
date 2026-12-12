//! Changing a private room: adding and removing members and operators, and giving up our
//! membership or our ownership. The server says yes by announcing the change, and a change it
//! does not announce in time may still have been made. Giving up ownership it does not answer
//! at all.

use soulseek_client::Error as ClientError;
use tracing::{debug, warn};

use super::not_in;
use crate::error::ServiceError;
use crate::messaging::Messaging;
use crate::messaging::conversations::unsent;

/// The answer to a change of a private room that came to no confirmation; `action` names it in
/// the log.
fn unconfirmed(room: &str, action: &str, error: ClientError) -> ServiceError {
  if error.is_timeout() {
    warn!(room, action, error = %error, "private room change not confirmed in time");
    return ServiceError::gateway_timeout(
      "The server did not confirm the change in time; it may still have happened",
    )
    .logged();
  }
  unsent(error)
}

impl Messaging {
  /// Whether we belong to the private room `room` or are in it, else its 404.
  fn belongs(&self, room: &str) -> Result<(), ServiceError> {
    let tracker = self.rooms.tracker();
    if tracker.get(room).is_some() || tracker.private(room).is_some() {
      Ok(())
    } else {
      Err(not_in(room))
    }
  }

  pub(in crate::messaging) async fn add_member(
    &self,
    room: &str,
    username: &str,
  ) -> Result<(), ServiceError> {
    self.belongs(room)?;
    self
      .client()
      .rooms()
      .add_member(room, username)
      .await
      .map_err(|e| unconfirmed(room, "add member", e))?;
    debug!(room, username, "member added to a private room");
    Ok(())
  }

  pub(in crate::messaging) async fn remove_member(
    &self,
    room: &str,
    username: &str,
  ) -> Result<(), ServiceError> {
    self.belongs(room)?;
    self
      .client()
      .rooms()
      .remove_member(room, username)
      .await
      .map_err(|e| unconfirmed(room, "remove member", e))?;
    debug!(room, username, "member removed from a private room");
    Ok(())
  }

  pub(in crate::messaging) async fn add_operator(
    &self,
    room: &str,
    username: &str,
  ) -> Result<(), ServiceError> {
    self.belongs(room)?;
    self
      .client()
      .rooms()
      .add_operator(room, username)
      .await
      .map_err(|e| unconfirmed(room, "add operator", e))?;
    debug!(room, username, "operator added to a private room");
    Ok(())
  }

  pub(in crate::messaging) async fn remove_operator(
    &self,
    room: &str,
    username: &str,
  ) -> Result<(), ServiceError> {
    self.belongs(room)?;
    self
      .client()
      .rooms()
      .remove_operator(room, username)
      .await
      .map_err(|e| unconfirmed(room, "remove operator", e))?;
    debug!(room, username, "operator removed from a private room");
    Ok(())
  }

  pub(in crate::messaging) async fn drop_membership(&self, room: &str) -> Result<(), ServiceError> {
    self.belongs(room)?;
    self
      .client()
      .rooms()
      .give_up_membership(room)
      .await
      .map_err(|e| unconfirmed(room, "drop membership", e))?;
    self.dropped(room).await;
    Ok(())
  }

  /// Gives up our private room `room` and leaves it, since the server makes it a public room
  /// without an owner and keeps us in a room we no longer own. Only a join says who owns a room,
  /// so one not joined as its owner is refused. It runs to its end, so a request dropped once
  /// the server is told leaves no room we gave up still shown as ours.
  pub(in crate::messaging) async fn drop_ownership(&self, room: &str) -> Result<(), ServiceError> {
    let room = room.to_string();
    self
      .to_the_end(move |this| async move { this.give_up(&room).await })
      .await?
  }

  async fn give_up(&self, room: &str) -> Result<(), ServiceError> {
    self.belongs(room)?;
    let client = self.client();
    let us = super::own_username(client, &format!("give up private room {room}"))
      .map_err(super::refused)?;
    let owner = self
      .rooms
      .tracker()
      .private(room)
      .and_then(|p| p.owner.clone());
    if owner.as_deref() != Some(us.as_str()) {
      return Err(ServiceError::forbidden(format!(
        "The room {room} is not ours to give up"
      )));
    }
    client
      .rooms()
      .give_up_ownership(room)
      .await
      .map_err(unsent)?;
    let joined = self.rooms.tracker().get(room).is_some_and(|r| r.joined);
    // ownership is given up either way; a leave that fails leaves the server with us in a public
    // room we no longer show, which the next join of it leaves and joins again
    if joined && let Err(e) = client.rooms().leave(room).await {
      warn!(room, error = %e, "room given up but not left");
    }
    self.dropped(room).await;
    Ok(())
  }

  /// We no longer belong to the private room `room`, so we are not in it, it is not joined
  /// again after a start, and the server's room list is asked for anew.
  pub(super) async fn dropped(&self, room: &str) {
    self.rooms.tracker().drop_private(room);
    self.rooms_changed();
    self.forget_room_list().await;
    self.note_left(room).await;
    self.push_rooms().await;
  }
}
