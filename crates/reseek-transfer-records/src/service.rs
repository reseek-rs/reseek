//! The API's transfer calls, which the download and upload engines each answer part of. A call
//! neither answers is unavailable.

use api_types::Page;
use api_types::transfers::{
  BulkRequest, BulkResult, DebugTransfers, EnqueueDownloadJobRequest, EnqueueDownloadJobResponse,
  Transfer, TransferListQuery, UploadQueueStatus, UploadsQuery, UserResponse,
};
use async_trait::async_trait;
use reseek_core::error::ServiceError;
use uuid::Uuid;

const DOMAIN: &str = "transfers";

/// Listing, enqueueing, canceling and removing transfers. Every call that takes a username and
/// an id finds the transfer by both, and answers 404 when no transfer of that direction has
/// them.
#[async_trait]
// the default bodies answer 503 without looking at their arguments
#[allow(unused_variables)]
pub trait TransferService: Send + Sync {
  /// Every download, grouped by user and remote directory.
  async fn downloads(&self, include_removed: bool) -> Result<Vec<UserResponse>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// A page of downloads, flat.
  async fn download_list(&self, query: TransferListQuery) -> Result<Page<Transfer>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// The downloads from one user not removed, grouped by remote directory; 404 when there are
  /// none.
  async fn user_downloads(&self, username: &str) -> Result<UserResponse, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// One download, with the states it went through when asked for.
  async fn download(
    &self,
    username: &str,
    id: Uuid,
    include_history: bool,
  ) -> Result<Transfer, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Asks the peer where a queued download is in its queue, records the answer and returns it.
  /// A download its peer has not queued is a conflict, and a peer that does not answer in the
  /// connection's inactivity timeout a 504.
  async fn place_in_queue(&self, username: &str, id: Uuid) -> Result<Option<u32>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Enqueues the groups of `request` as one download job and says what came of each. A group
  /// whose user is offline or blocked by the configuration is refused with a 404, one whose
  /// user is blocked from downloads through the API with a conflict, and the others are
  /// enqueued still. `request` has passed the API's checks; two enqueues already running is a
  /// 429.
  async fn enqueue_job(
    &self,
    request: EnqueueDownloadJobRequest,
  ) -> Result<EnqueueDownloadJobResponse, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Cancels a download and, with `remove`, removes it from the listings once it has
  /// completed.
  async fn cancel_download(
    &self,
    username: &str,
    id: Uuid,
    remove: bool,
  ) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Removes every completed download from the listings.
  async fn remove_completed_downloads(&self) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Applies one action to several downloads.
  async fn bulk_downloads(&self, request: BulkRequest) -> Result<BulkResult, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Every upload in `query`'s range, grouped by user and remote directory.
  async fn uploads(&self, query: UploadsQuery) -> Result<Vec<UserResponse>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// A page of uploads, flat.
  async fn upload_list(&self, query: TransferListQuery) -> Result<Page<Transfer>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// The uploads to one user not removed, grouped by remote directory, with no directories
  /// when there are none.
  async fn user_uploads(&self, username: &str) -> Result<UserResponse, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// One upload, with the states it went through when asked for.
  async fn upload(
    &self,
    username: &str,
    id: Uuid,
    include_history: bool,
  ) -> Result<Transfer, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Cancels an upload and, with `remove`, removes it from the listings once it has completed.
  async fn cancel_upload(
    &self,
    username: &str,
    id: Uuid,
    remove: bool,
  ) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Removes every completed upload from the listings.
  async fn remove_completed_uploads(&self) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Applies one action to several uploads.
  async fn bulk_uploads(&self, request: BulkRequest) -> Result<BulkResult, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Why a queued upload waits, worked out without changing the queue.
  async fn upload_queue_status(
    &self,
    username: &str,
    id: Uuid,
  ) -> Result<UploadQueueStatus, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Moves a queued upload to the front of its group's queue until the group next starts an
  /// upload; one that started already or is not in the queue is a conflict.
  async fn bump(&self, username: &str, id: Uuid) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// The Soulseek client's own records of the transfers it runs, for diagnosis.
  async fn client_transfers(&self) -> Result<DebugTransfers, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }
}
