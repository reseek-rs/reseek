//! The transfer calls: downloads and uploads.

use api_types::Page;
use api_types::transfers::{
  BulkRequest, BulkResult, CancelQuery, EnqueueDownloadJobRequest, EnqueueDownloadJobResponse,
  IncludeRemovedQuery, QueuePosition, Transfer, TransferDirection, TransferListQuery,
  TransferQuery, UploadQueueStatus, UploadsQuery, UserTransfers,
};
use uuid::Uuid;

use super::{Client, Result, Route, done, json};

/// The route of a direction's transfers.
fn transfers(direction: TransferDirection) -> Route {
  match direction {
    TransferDirection::Download => Route::new("transfers/downloads"),
    TransferDirection::Upload => Route::new("transfers/uploads"),
  }
}

/// The route of one transfer.
fn transfer(direction: TransferDirection, id: Uuid) -> Route {
  transfers(direction).segment(&id.to_string())
}

impl Client {
  /// `GET /transfers/downloads/by-user`: every download, grouped.
  pub async fn downloads(&self, include_removed: bool) -> Result<Vec<UserTransfers>> {
    let route = transfers(TransferDirection::Download)
      .then("by-user")
      .query(&IncludeRemovedQuery { include_removed })?;
    json(self.get(route)).await
  }

  /// `GET /transfers/uploads/by-user`: every upload, grouped.
  pub async fn uploads(&self, query: &UploadsQuery) -> Result<Vec<UserTransfers>> {
    let route = transfers(TransferDirection::Upload)
      .then("by-user")
      .query(query)?;
    json(self.get(route)).await
  }

  /// `GET /transfers/{downloads,uploads}`: a page of one direction's transfers.
  pub async fn transfer_list(
    &self,
    direction: TransferDirection,
    query: &TransferListQuery,
  ) -> Result<Page<Transfer>> {
    json(self.get(transfers(direction).query(query)?)).await
  }

  /// `GET /transfers/{downloads,uploads}/{id}`: one transfer.
  pub async fn transfer(
    &self,
    direction: TransferDirection,
    id: Uuid,
    include_history: bool,
  ) -> Result<Transfer> {
    let route = transfer(direction, id).query(&TransferQuery { include_history })?;
    json(self.get(route)).await
  }

  /// `DELETE /transfers/{downloads,uploads}/{id}`: cancels a transfer, and removes it with
  /// `remove`.
  pub async fn cancel_transfer(
    &self,
    direction: TransferDirection,
    id: Uuid,
    remove: bool,
  ) -> Result<()> {
    let route = transfer(direction, id).query(&CancelQuery { remove })?;
    done(self.delete(route)).await
  }

  /// `DELETE /transfers/{downloads,uploads}/completed`: removes every completed transfer of a
  /// direction.
  pub async fn remove_completed(&self, direction: TransferDirection) -> Result<()> {
    done(self.delete(transfers(direction).then("completed"))).await
  }

  /// `POST /transfers/{downloads,uploads}/bulk`: one action on several transfers.
  pub async fn bulk(
    &self,
    direction: TransferDirection,
    request: &BulkRequest,
  ) -> Result<BulkResult> {
    json(self.post(transfers(direction).then("bulk")).json(request)).await
  }

  /// `GET /transfers/downloads/{id}/position`: a queued download's place in the peer's queue.
  pub async fn place_in_queue(&self, id: Uuid) -> Result<QueuePosition> {
    let route = transfer(TransferDirection::Download, id).then("position");
    json(self.get(route)).await
  }

  /// `POST /transfers/downloads/jobs`: enqueues files as one download job, in groups of files
  /// from one user each.
  pub async fn enqueue_download_job(
    &self,
    request: &EnqueueDownloadJobRequest,
  ) -> Result<EnqueueDownloadJobResponse> {
    let route = transfers(TransferDirection::Download).then("jobs");
    json(self.post(route).json(request)).await
  }

  /// `GET /transfers/uploads/{id}/why`: why a queued upload waits.
  pub async fn upload_queue_status(&self, id: Uuid) -> Result<UploadQueueStatus> {
    let route = transfer(TransferDirection::Upload, id).then("why");
    json(self.get(route)).await
  }

  /// `POST /transfers/uploads/{id}/bump`: moves a queued upload to the front.
  pub async fn bump_upload(&self, id: Uuid) -> Result<()> {
    let route = transfer(TransferDirection::Upload, id).then("bump");
    done(self.post(route)).await
  }
}
