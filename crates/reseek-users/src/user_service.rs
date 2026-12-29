//! Other users: what the network says about them, and the directory of users we know.

use api_types::Page;
use api_types::profile::Interests;
use api_types::transfers::Transfer;
use api_types::users::{
  BrowseProgress, BrowseResponse, BuddyChange, CachedUser, Directory, GroupList,
  StatisticsSnapshot, UserActivityPage, UserActivityQuery, UserEndpoint, UserInfo, UserListQuery,
  UserProfile, UserStatus, UserSummary, UserTransfersQuery,
};
use async_trait::async_trait;
use http::Response;
use reseek_core::body::Streamed;

use reseek_core::error::ServiceError;

const DOMAIN: &str = "users";

/// Asking the server and peers about users, and the users directory with what we keep about
/// each user. A user who is offline, and one who is blocked from it, is a 404 with the same
/// message.
#[async_trait]
// the default bodies answer 503 without looking at their arguments
#[allow(unused_variables)]
pub trait UserService: Send + Sync {
  /// The address the server gives for a user.
  async fn endpoint(&self, username: &str) -> Result<UserEndpoint, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Everything a user shares, asked of the user.
  async fn browse(&self, username: &str) -> Result<BrowseResponse, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// How far the running or just finished browse of a user got; 404 when there is none.
  async fn browse_status(&self, username: &str) -> Result<BrowseProgress, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// The contents of one of a user's directories, named exactly as their browse gave it, asked
  /// of the user. The answer may hold its subdirectories as well.
  async fn directory(
    &self,
    username: &str,
    directory: String,
  ) -> Result<Vec<Directory>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// A user's description, picture and upload slots, asked of the user.
  async fn info(&self, username: &str) -> Result<UserInfo, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// A user's presence, asked of the server.
  async fn status(&self, username: &str) -> Result<UserStatus, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// A user's share and speed figures, asked of the server.
  async fn statistics(&self, username: &str) -> Result<StatisticsSnapshot, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// What a user likes and hates, asked of the server.
  async fn interests(&self, username: &str) -> Result<Interests, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Asks the server to report a user's presence and figures as they change.
  async fn watch(&self, username: &str) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Stops watching a user; a conflict while the user has uploads that have not completed.
  async fn unwatch(&self, username: &str) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// The users being watched.
  async fn watched(&self) -> Result<Vec<String>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// What is remembered of the users seen since the start.
  async fn cache(&self) -> Result<Vec<CachedUser>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// A page of the users directory.
  async fn list(&self, query: UserListQuery) -> Result<Page<UserSummary>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// What is stored about a user, without asking the network.
  async fn summary(&self, username: &str) -> Result<UserSummary, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// A user's profile, refreshed from the network first when asked; 404 only for a user we do
  /// not know and the server says does not exist.
  async fn profile(&self, username: &str, refresh: bool) -> Result<UserProfile, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// A user's stored picture as the whole response, with its type and caching headers.
  async fn picture(&self, username: &str) -> Result<Response<Streamed>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Replaces our notes on a user.
  async fn set_notes(&self, username: &str, notes: String) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Puts a user in exactly the groups named: groups of the configuration other than
  /// default, and any we put them in already. Another name is refused.
  async fn set_groups(&self, username: &str, groups: Vec<String>) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Every group, with how many users the directory knows in it.
  async fn groups(&self) -> Result<GroupList, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Moves everyone we put in a group into another group of the configuration other than default,
  /// and says how many moved.
  async fn move_members(&self, from: &str, to: &str) -> Result<u64, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Takes everyone we put in a group out of it, and says how many there were.
  async fn let_go_members(&self, group: &str) -> Result<u64, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Makes a user our buddy, or changes how; a field the change leaves out keeps its value.
  /// Our own account is a conflict.
  async fn set_buddy(&self, username: &str, change: BuddyChange) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Takes a user off our buddy list.
  async fn remove_buddy(&self, username: &str) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Mutes a user's notifications, or unmutes them.
  async fn set_muted(&self, username: &str, muted: bool) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// A page of a user's transfers, in the order asked for, removed ones included.
  async fn transfers(
    &self,
    username: &str,
    query: UserTransfersQuery,
  ) -> Result<Page<Transfer>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// A page of what happened with a user, newest first: their transfers, our private messages
  /// with them by day, and their blocks and unblocks.
  async fn activity(
    &self,
    username: &str,
    query: UserActivityQuery,
  ) -> Result<UserActivityPage, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Forgets a user and their block; with `purge` also removes their finished transfers from
  /// the listings, the API route having stopped the unfinished ones first, and deletes the
  /// conversation with them.
  async fn remove(&self, username: &str, purge: bool) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }
}
