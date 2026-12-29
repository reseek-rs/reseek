//! The transfers calls of the API: the download calls go to the download engine, the upload
//! calls to the upload engine.

use std::sync::Arc;

use api_types::Page;
use api_types::transfers::{
  BulkRequest, BulkResult, DebugTransfers, EnqueueDownloadJobRequest, EnqueueDownloadJobResponse,
  Transfer, TransferListQuery, UploadQueueStatus, UploadsQuery, UserTransfers,
};
use async_trait::async_trait;
use uuid::Uuid;

use reseek_core::error::ServiceError;
use reseek_downloads::Downloads;
use reseek_transfer_records::TransferService;
use reseek_uploads::Uploads;

/// Both engines, behind the transfers calls.
pub struct Transfers {
  /// the download engine
  pub downloads: Arc<Downloads>,
  /// the upload engine
  pub uploads: Arc<Uploads>,
}

#[async_trait]
impl TransferService for Transfers {
  async fn downloads(&self, include_removed: bool) -> Result<Vec<UserTransfers>, ServiceError> {
    self.downloads.downloads(include_removed).await
  }

  async fn download_list(&self, query: TransferListQuery) -> Result<Page<Transfer>, ServiceError> {
    self.downloads.download_list(query).await
  }

  async fn download(&self, id: Uuid, include_history: bool) -> Result<Transfer, ServiceError> {
    TransferService::download(&*self.downloads, id, include_history).await
  }

  async fn place_in_queue(&self, id: Uuid) -> Result<Option<u32>, ServiceError> {
    TransferService::place_in_queue(&*self.downloads, id).await
  }

  async fn enqueue_job(
    &self,
    request: EnqueueDownloadJobRequest,
  ) -> Result<EnqueueDownloadJobResponse, ServiceError> {
    self.downloads.enqueue_job(request).await
  }

  async fn cancel_download(&self, id: Uuid, remove: bool) -> Result<(), ServiceError> {
    self.downloads.cancel_download(id, remove).await
  }

  async fn remove_completed_downloads(&self) -> Result<(), ServiceError> {
    self.downloads.remove_completed_downloads().await
  }

  async fn bulk_downloads(&self, request: BulkRequest) -> Result<BulkResult, ServiceError> {
    self.downloads.bulk_downloads(request).await
  }

  async fn uploads(&self, query: UploadsQuery) -> Result<Vec<UserTransfers>, ServiceError> {
    self.uploads.uploads(query).await
  }

  async fn upload_list(&self, query: TransferListQuery) -> Result<Page<Transfer>, ServiceError> {
    self.uploads.upload_list(query).await
  }

  async fn upload(&self, id: Uuid, include_history: bool) -> Result<Transfer, ServiceError> {
    self.uploads.upload(id, include_history).await
  }

  async fn cancel_upload(&self, id: Uuid, remove: bool) -> Result<(), ServiceError> {
    self.uploads.cancel_upload(id, remove).await
  }

  async fn remove_completed_uploads(&self) -> Result<(), ServiceError> {
    self.uploads.remove_completed_uploads().await
  }

  async fn bulk_uploads(&self, request: BulkRequest) -> Result<BulkResult, ServiceError> {
    self.uploads.bulk_uploads(request).await
  }

  async fn upload_queue_status(&self, id: Uuid) -> Result<UploadQueueStatus, ServiceError> {
    self.uploads.upload_queue_status(id).await
  }

  async fn bump(&self, id: Uuid) -> Result<(), ServiceError> {
    self.uploads.bump(id).await
  }

  async fn client_transfers(&self) -> Result<DebugTransfers, ServiceError> {
    self.downloads.client_transfers().await
  }
}
