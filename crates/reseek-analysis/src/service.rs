//! Audio analysis of downloaded files: the spectrum reading, the spectrogram and the user's
//! judgment.

use api_types::Page;
use api_types::analysis::{
  AnalysisBatchQueued, AnalysisJobCreated, AnalysisListQuery, AnalysisQueue, AnalysisReportQuery,
  AnalysisUpload, AudioAnalysis, SetAnalysisOverride, WindowSpectrum,
};
use api_types::auth::Principal;
use async_trait::async_trait;
use bytes::Bytes;
use futures_util::stream::BoxStream;
use http::{HeaderMap, Response};
use reseek_core::body::Streamed;
use uuid::Uuid;

use reseek_core::error::ServiceError;
use reseek_files::FileTarget;

const DOMAIN: &str = "analysis";

/// A piece of a report's pictures a viewer loads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
  /// the spectrogram's overview, or the tile at full detail
  Spectrogram(Option<u32>),
  /// the waveform's overview, or the tile at full detail
  Waveform(Option<u32>),
  /// every window's spectrum
  Spectra,
}

/// Running analyses, their reports and spectrograms, and the user's own verdict.
#[async_trait]
// the default bodies answer 503 without looking at their arguments
#[allow(unused_variables)]
pub trait AnalysisService: Send + Sync {
  /// Queues an analysis of a file, again with `force` when it has one. One queued or running
  /// for the file already is a conflict.
  async fn run(&self, target: FileTarget, force: bool) -> Result<AnalysisJobCreated, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Takes a file a browser uploads for analysis, named `name`, into the analysis cache; 413 past
  /// the upload limit. `coming` is how many bytes the request says it carries, 0 when it does not
  /// say; a body whose client stopped sending ends with `io::ErrorKind::TimedOut`, answered 408.
  async fn upload(
    &self,
    by: &str,
    name: &str,
    coming: u64,
    body: BoxStream<'static, std::io::Result<Bytes>>,
  ) -> Result<AnalysisUpload, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Queues the files of a batch in their order, each named with its place in the batch. What
  /// the queue has no room for is kept and joins it as it drains.
  async fn run_batch(
    &self,
    files: Vec<(u32, FileTarget)>,
  ) -> Result<AnalysisBatchQueued, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// A file's report, with its per-window readings when asked for and its spectrogram layout
  /// on the scale asked for; 404 before the first analysis finishes.
  async fn report(
    &self,
    target: FileTarget,
    query: AnalysisReportQuery,
  ) -> Result<AudioAnalysis, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// A piece of a file's spectrogram or waveform as the whole response, or 304 when the
  /// request's headers show the caller has it already.
  async fn piece(
    &self,
    target: FileTarget,
    piece: Piece,
    headers: &HeaderMap,
  ) -> Result<Response<Streamed>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Records the user's verdict on a file, which the report shows in place of the reading.
  async fn set_override(
    &self,
    by: &Principal,
    target: FileTarget,
    verdict: SetAnalysisOverride,
  ) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Takes the user's verdict on a file away.
  async fn clear_override(&self, target: FileTarget) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// The reports, without their windows.
  async fn list(&self, query: AnalysisListQuery) -> Result<Page<AudioAnalysis>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// The analyses queued and running, and how many more files wait than are listed.
  async fn jobs(&self) -> Result<AnalysisQueue, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Cancels every waiting and paused file of every analysis job; the files being analyzed go
  /// on.
  async fn clear_jobs(&self) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Takes a queued analysis off the queue or stops a running one; 404 when there is no such
  /// job.
  async fn cancel_job(&self, id: Uuid) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// The spectrum of one window of a file's report; 404 when there is no such window or it is
  /// no longer kept.
  async fn window(&self, target: FileTarget, index: u32) -> Result<WindowSpectrum, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }
}
