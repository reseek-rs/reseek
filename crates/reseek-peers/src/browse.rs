//! Our share listing for a peer that browses us, streamed from the browse cache the shares keep
//! so a large listing is neither built nor held in memory per request, and the contents of one
//! shared directory for a peer that asks for a folder. Both are what the peer's user sees of
//! our shares, which depends on whether they are our buddy and ask from the address the server
//! reports for them.

use soulseek_client::soulseek_proto;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use api_types::activity::ActivityKind;
use api_types::users::blocking::BlockScope;
use reseek_shares::LogLimiter;
use reseek_shares::{lock, traverses};
use soulseek_client::handler::{BrowseReply, EncodedFrame};
use soulseek_proto::RemoteFilename;
use soulseek_proto::peer::{BrowseResponse, Directory};
use tracing::{debug, error, trace, warn};

use super::{Edges, blocked_asking, suspicious};
use reseek_shares::View;
use reseek_telemetry::millis;

/// Browses that found the cache missing, which repeat while it cannot be written.
static UNCACHED: LogLimiter = LogLimiter::new();
/// Browse cache writes that failed on a browse.
static UNWRITTEN: LogLimiter = LogLimiter::new();
/// Browse cache reads that failed.
static UNREAD: LogLimiter = LogLimiter::new();
/// Folder requests the index could not answer.
static UNLISTED: LogLimiter = LogLimiter::new();

/// A peer browses us: a blocked user sees an empty share, anyone else the shares they see.
pub async fn browse(edges: &Edges, username: &str, endpoint: SocketAddr) -> BrowseReply {
  let metrics = &edges.telemetry.metrics().browse;
  metrics.requests_received.inc();
  if blocked_asking(edges, username, endpoint, BlockScope::Browse).await {
    return BrowseReply::Response(empty_listing());
  }
  edges.activity.record(Some(username), ActivityKind::Browse);
  let started = Instant::now();
  let sees = edges.users.sees_from(username, endpoint.ip()).await;
  let reply = listing(edges, &edges.shares.view(&sees)).await;
  let elapsed = millis(started);
  metrics.response_latency.observe(elapsed);
  metrics.response_latency_current.update(elapsed);
  metrics.responses_sent.inc();
  debug!(username, "Sent browse response");
  reply
}

/// Our share listing as `view` sees it, from its browse cache. A cache that is missing, or was
/// read before a relay agent last came or went, is written first; a cache that can be neither
/// read nor written gives an empty listing.
async fn listing(edges: &Edges, view: &View) -> BrowseReply {
  if let Ok(reply) = current(edges, view).await {
    return reply;
  }
  let _rewriting = edges.rebuilding.hold(view).await;
  // a browse that waited for the lock finds the cache the one before it wrote
  match current(edges, view).await {
    Ok(reply) => return reply,
    Err(Unwritten::Missing) => {
      if let Some(suppressed) = UNCACHED.allow() {
        warn!(suppressed, "Browse response not cached. Rebuilding...");
      }
    }
    Err(Unwritten::Behind) => {
      debug!("browse cache of the view not written yet or since an agent came or went; writing it")
    }
  }
  let opened = match edges.shares.rebuild_browse_cache(view).await {
    Ok(opened) => opened,
    Err(e) => {
      if let Some(suppressed) = UNWRITTEN.allow() {
        error!(error = %e, suppressed, "Error caching browse response");
      }
      return BrowseReply::Response(empty_listing());
    }
  };
  match framed(opened.file).await {
    Ok(frame) => BrowseReply::Encoded(frame),
    Err(e) => unread(&opened.path, &e),
  }
}

/// The views whose browse cache a browse is writing or waits to write, each with its own lock.
#[derive(Default)]
pub(crate) struct Rewrites(pub(crate) Mutex<HashMap<View, Rewrite>>);

/// A view's lock and how many browses hold or wait for it, counted under the map's lock.
#[derive(Default)]
pub(crate) struct Rewrite {
  lock: Arc<tokio::sync::Mutex<()>>,
  browses: usize,
}

impl Rewrites {
  /// Waits until no other browse writes the cache of `view`, then holds it until the returned
  /// value is dropped.
  pub(crate) async fn hold(&self, view: &View) -> Rewriting<'_> {
    let held = {
      let mut views = lock(&self.0);
      let rewrite = views.entry(view.clone()).or_default();
      rewrite.browses += 1;
      rewrite.lock.clone()
    };
    // made before the wait, so a browse dropped while it waits still counts itself out
    let mut rewriting = Rewriting {
      rewrites: self,
      view: view.clone(),
      guard: None,
    };
    rewriting.guard = Some(held.lock_owned().await);
    rewriting
  }
}

/// A browse holding or waiting for a view's lock; the view is forgotten once no browse does.
pub(crate) struct Rewriting<'a> {
  rewrites: &'a Rewrites,
  view: View,
  guard: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl Drop for Rewriting<'_> {
  fn drop(&mut self) {
    drop(self.guard.take());
    let mut views = lock(&self.rewrites.0);
    let rewrite = views
      .get_mut(&self.view)
      .expect("a view stays in the map while a browse counted in it lives");
    rewrite.browses -= 1;
    if rewrite.browses == 0 {
      views.remove(&self.view);
    }
  }
}

/// Why a browse cache is to be written before it is sent.
enum Unwritten {
  /// the shares say it is current, but its file is gone
  Missing,
  /// it is not written for this view, or not since an agent came or went
  Behind,
}

/// The browse cache of `view` as the reply to a browse when it is current; a cache that cannot
/// be read gives an empty listing.
async fn current(edges: &Edges, view: &View) -> Result<BrowseReply, Unwritten> {
  let file = edges
    .shares
    .current_browse_cache(view)
    .ok_or(Unwritten::Behind)?;
  match cached(&file).await {
    Ok(frame) => Ok(BrowseReply::Encoded(frame)),
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Unwritten::Missing),
    Err(e) => Ok(unread(&file, &e)),
  }
}

/// The browse cache `file` as a frame read from it while it is sent. The file is replaced
/// whole, never written in place, so the one opened here stays complete.
async fn cached(file: &Path) -> std::io::Result<EncodedFrame> {
  framed(tokio::fs::File::open(file).await?).await
}

/// The browse cache `opened` as a frame read from it while it is sent.
async fn framed(opened: tokio::fs::File) -> std::io::Result<EncodedFrame> {
  let len = opened.metadata().await?.len();
  Ok(EncodedFrame::new(len, opened))
}

/// The empty listing sent when the browse cache at `file` could not be read for `error`.
fn unread(file: &Path, error: &std::io::Error) -> BrowseReply {
  if let Some(suppressed) = UNREAD.allow() {
    warn!(path = %file.display(), %error, suppressed, "browse cache not read; an empty share sent");
  }
  BrowseReply::Response(empty_listing())
}

fn empty_listing() -> BrowseResponse {
  BrowseResponse {
    directories: Vec::new(),
    locked_directories: Vec::new(),
  }
}

/// A peer asks for the contents of `directory`: a name with a `.` or `..` part gets no
/// directories, a blocked user the directory empty.
pub async fn directory_contents(
  edges: &Edges,
  username: &str,
  endpoint: SocketAddr,
  directory: &RemoteFilename,
) -> Option<Vec<Directory>> {
  if traverses(directory.as_str()) {
    suspicious(username, "folder", directory.as_str());
    return Some(Vec::new());
  }
  if blocked_asking(edges, username, endpoint, BlockScope::Browse).await {
    return Some(vec![Directory {
      name: directory.clone(),
      files: Vec::new(),
    }]);
  }
  folder(edges, username, endpoint, directory).await
}

/// The shared directory `directory` and every directory below it, each with its own files; a
/// directory we do not share, or that `username` asking from `endpoint` does not see, comes back
/// empty. `None`, and no answer, when the index cannot be read.
async fn folder(
  edges: &Edges,
  username: &str,
  endpoint: SocketAddr,
  directory: &RemoteFilename,
) -> Option<Vec<Directory>> {
  let sees = edges.users.sees_from(username, endpoint.ip()).await;
  let view = edges.shares.view(&sees);
  match edges
    .shares
    .folder(username, directory.as_str(), &view)
    .await
  {
    Ok(directories) => {
      trace!(username, %directory, directories = directories.len(), "folder contents found");
      Some(directories)
    }
    Err(e) => {
      if let Some(suppressed) = UNLISTED.allow() {
        warn!(username, %directory, error = %e, suppressed, "Failed to resolve directory contents");
      }
      None
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
  async fn a_view_is_forgotten_when_two_browses_of_it_end_together() {
    let rewrites = Arc::new(Rewrites::default());
    for round in 0..20_000 {
      let both = [(); 2].map(|()| {
        let rewrites = rewrites.clone();
        tokio::spawn(async move { drop(rewrites.hold(&View::everything()).await) })
      });
      for browse in both {
        browse.await.unwrap();
      }
      assert!(lock(&rewrites.0).is_empty(), "left behind in round {round}");
    }
  }
}
