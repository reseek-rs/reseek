//! The upload calls of the API, answered by the engine: the listings, one upload with what it
//! waits for, bumping it, canceling and removing.

use api_types::Page;
use api_types::live::LiveFrame;
use api_types::transfers::{
  BulkAction, BulkFailure, BulkRequest, BulkResult, Transfer, TransferDirection, TransferListQuery,
  UploadQueueStatus, UploadsQuery, UserResponse,
};
use async_trait::async_trait;
use chrono::Utc;
use tracing::info;
use uuid::Uuid;

use super::Uploads;
use super::limits;
use super::queue::Bumped;
use reseek_core::error::ServiceError;
use reseek_transfer_records::TransferService;
use reseek_transfer_records::listing::{self, Range};
use reseek_transfer_records::{removal, store, unreadable};

const UPLOAD: TransferDirection = TransferDirection::Upload;

fn internal(error: impl std::fmt::Display) -> ServiceError {
  ServiceError::internal(error)
}

#[async_trait]
impl TransferService for Uploads {
  async fn uploads(&self, query: UploadsQuery) -> Result<Vec<UserResponse>, ServiceError> {
    let range = Range {
      include_removed: query.include_removed,
      since: query.since,
      until: query.until,
      limit: query.limit,
    };
    listing::grouped_in(&self.db, UPLOAD, range)
      .await
      .map_err(internal)
  }

  async fn upload_list(&self, query: TransferListQuery) -> Result<Page<Transfer>, ServiceError> {
    listing::page(&self.db, UPLOAD, query)
      .await
      .map_err(internal)
  }

  async fn user_uploads(&self, username: &str) -> Result<UserResponse, ServiceError> {
    let listed = listing::grouped(&self.db, UPLOAD, false, Some(username.to_string()))
      .await
      .map_err(internal)?;
    Ok(listed.into_iter().next().unwrap_or_else(|| UserResponse {
      username: username.to_string(),
      directories: Vec::new(),
    }))
  }

  async fn upload(
    &self,
    username: &str,
    id: Uuid,
    include_history: bool,
  ) -> Result<Transfer, ServiceError> {
    listing::one(&self.db, UPLOAD, username, id, include_history)
      .await
      .map_err(internal)?
      .ok_or_else(|| super::not_found(username, id))
  }

  async fn cancel_upload(
    &self,
    username: &str,
    id: Uuid,
    remove: bool,
  ) -> Result<(), ServiceError> {
    self.cancel(username, id, remove).await
  }

  async fn remove_completed_uploads(&self) -> Result<(), ServiceError> {
    let removed = removal::remove_completed(&self.db, UPLOAD)
      .await
      .map_err(internal)?;
    removal::push(&self.live, UPLOAD, &removed);
    Ok(())
  }

  async fn bulk_uploads(&self, request: BulkRequest) -> Result<BulkResult, ServiceError> {
    let ids = request.ids.clone();
    let found = self
      .db
      .read(move |conn| {
        ids
          .into_iter()
          .map(|id| match store::get(conn, id) {
            Ok(record) => Ok((id, Ok(record))),
            // one row that cannot be read fails only itself
            Err(e) if unreadable(&e) => Ok((id, Err(e.to_string()))),
            Err(e) => Err(e),
          })
          .collect::<rusqlite::Result<Vec<_>>>()
      })
      .await
      .map_err(internal)?;
    let mut result = BulkResult {
      ok: Vec::new(),
      failed: Vec::new(),
    };
    let failed = |id: Uuid, error: &str| BulkFailure {
      id,
      error: error.to_string(),
    };
    for (id, record) in found {
      let record = match record {
        Ok(Some(record)) if record.direction == UPLOAD => record,
        Ok(_) => {
          result.failed.push(failed(id, &format!("no upload {id}")));
          continue;
        }
        Err(error) => {
          let error = format!("the upload cannot be read: {error}");
          result.failed.push(failed(id, &error));
          continue;
        }
      };
      let outcome = match request.action {
        BulkAction::Retry => Err(failed(
          id,
          "an upload is not retried; its peer asks for the file again",
        )),
        BulkAction::Pause | BulkAction::Resume => {
          Err(failed(id, "an upload is not paused; cancel it instead"))
        }
        BulkAction::Cancel if record.is_completed() => Err(failed(id, "the upload has completed")),
        BulkAction::Cancel | BulkAction::Remove => {
          let remove = request.action == BulkAction::Remove;
          self
            .cancel(&record.username, id, remove)
            .await
            .map_err(|e| failed(id, e.message()))
        }
      };
      match outcome {
        Ok(()) => result.ok.push(id),
        Err(failure) => result.failed.push(failure),
      }
    }
    Ok(result)
  }

  async fn upload_queue_status(
    &self,
    username: &str,
    id: Uuid,
  ) -> Result<UploadQueueStatus, ServiceError> {
    self.record_of(username, id).await?;
    let standing = self
      .queue
      .standing(id)
      .unwrap_or_else(|| self.queue.overview(username));
    let now = Utc::now();
    let name = username.to_string();
    let figures = self
      .db
      .read(move |conn| limits::statistics(conn, &name, now))
      .await
      .map_err(internal)?;
    let options = self.config.current();
    Ok(UploadQueueStatus {
      position: standing.place,
      limits: limits::usage(
        &options.values,
        &self.users.placement(username).limits,
        &figures,
      ),
      group: standing.group,
      group_slots_used: standing.group_slots_used,
      group_slots: standing.group_slots,
      global_slots_used: standing.global_slots_used,
      global_slots: standing.global_slots,
      user_active: standing.user_active,
    })
  }

  async fn bump(&self, username: &str, id: Uuid) -> Result<(), ServiceError> {
    let record = self.record_of(username, id).await?;
    match self.queue.bump(id) {
      Bumped::Waiting => {
        info!(username, %id, "upload put in front of its group");
        self
          .live
          .publish(LiveFrame::TransfersUpdated(Box::new(record.transfer())));
        Ok(())
      }
      Bumped::NotWaiting => Err(ServiceError::conflict(
        "The upload is not waiting in the queue",
        None,
      )),
    }
  }
}
