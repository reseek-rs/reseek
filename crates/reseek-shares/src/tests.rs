//! The engine as a whole: scanning at startup and loading the index again, the scan pending
//! after an option change, watched changes, and the indexes of relay agents.

use soulseek_client::soulseek_proto;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cascade::{Cascade, Layers, Watcher};
use serde::{Deserialize, Serialize};
use soulseek_proto::SearchQuery;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::testing::eventually;

/// The options of the tests: a `[shares]` section alone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
struct Config {
  /// Shared directories.
  shares: options::Shares,
}

fn shares_of(config: &Config) -> &options::Shares {
  &config.shares
}

/// whether no load or scan holds the scan slot
fn idle(shares: &Shares) -> bool {
  !lock(&shares.status).phase.holds_slot()
}

/// Ends the scan a test took the slot for as canceled, and frees the slot.
fn free_slot(shares: &Shares) {
  shares.hold(Edge::ScanEnded(ScanResult::Canceled));
  shares.hold(Edge::Release);
}

/// An engine opened on the configuration file in `dir`, with what it says of its state.
struct Engine {
  /// holds `config.toml` and the cache directory
  dir: tempfile::TempDir,
  config: Watcher<Config>,
  shares: Arc<Shares>,
  state: watch::Receiver<SharesState>,
  /// keeps nothing across a stop
  volatile: bool,
}

impl Engine {
  /// The share state the engine last told.
  fn state(&self) -> SharesState {
    self.state.borrow().clone()
  }

  fn cache(&self) -> PathBuf {
    self.dir.path().join("cache")
  }

  /// Another engine on the same directory and configuration, as after a restart, with `quiet`
  /// as the time a changed path must be quiet; it is stopped with `shutdown`.
  async fn again(&self, shutdown: CancellationToken, quiet: Duration) -> Arc<Shares> {
    self.again_in(&self.cache(), shutdown, quiet).await
  }

  /// [`Engine::again`], keeping nothing across a stop when `volatile`.
  async fn again_as(&self, volatile: bool) -> Arc<Shares> {
    let (mut setup, _) = setup(self.dir.path(), &self.cache());
    setup.volatile = volatile;
    Shares::open_with(
      &self.config,
      shares_of,
      setup,
      CancellationToken::new(),
      QUIET,
    )
    .await
    .unwrap()
  }

  /// [`Engine::again`] with its index in the cache directory `cache`.
  async fn again_in(
    &self,
    cache: &Path,
    shutdown: CancellationToken,
    quiet: Duration,
  ) -> Arc<Shares> {
    let (mut setup, _) = setup(self.dir.path(), cache);
    setup.volatile = self.volatile;
    Shares::open_with(&self.config, shares_of, setup, shutdown, quiet)
      .await
      .unwrap()
  }

  /// [`Engine::again`] with `scans` told of every scan, with what it says of its state.
  async fn again_hooked(&self, scans: ScanHook) -> (Arc<Shares>, watch::Receiver<SharesState>) {
    let (mut setup, state) = setup(self.dir.path(), &self.cache());
    setup.scans = scans;
    setup.volatile = self.volatile;
    let shares = Shares::open_with(
      &self.config,
      shares_of,
      setup,
      CancellationToken::new(),
      QUIET,
    )
    .await
    .unwrap();
    (shares, state)
  }

  /// Rewrites the configuration file to `text` and loads it.
  async fn reconfigure(&self, text: &str) {
    std::fs::write(self.dir.path().join("config.toml"), text).unwrap();
    self.config.reload().await.unwrap();
  }
}

/// What an engine in `dir` with its index in `cache` starts with, and where it tells its state.
fn setup(dir: &Path, cache: &Path) -> (Setup, watch::Receiver<SharesState>) {
  std::fs::create_dir_all(cache).unwrap();
  let (told, state) =
    watch::channel(Phase::default().to_api(false, Vec::new(), SharedCounts::default()));
  let setup = Setup {
    cache: cache.to_path_buf(),
    backups: dir.join("backups"),
    downloads: dir.join("downloads"),
    scan_at_startup: true,
    force_scan: false,
    volatile: false,
    case_sensitive: false,
    rescan_on_schedule: true,
    browse_caches: true,
    scans: Box::new(|_| Box::pin(async {})),
    publish: Box::new(move |shares| {
      told.send_replace(shares);
    }),
  };
  (setup, state)
}

/// An engine whose configuration is `text`, once its startup load or scan is done.
async fn engine(text: &str) -> Engine {
  engine_as(text, false).await
}

/// [`engine`], keeping nothing across a stop when `volatile`.
async fn engine_as(text: &str, volatile: bool) -> Engine {
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(dir.path().join("config.toml"), text).unwrap();
  let config = Watcher::new(Layers::<Config>::new().files(dir.path(), ["config.toml"])).unwrap();
  let (mut setup, state) = setup(dir.path(), &dir.path().join("cache"));
  setup.volatile = volatile;
  let shares = Shares::open(&config, shares_of, setup, CancellationToken::new())
    .await
    .unwrap();
  shares.initialized().await;
  Engine {
    dir,
    config,
    shares,
    state,
    volatile,
  }
}

/// A configuration sharing `dir/music` as `Music`, excluding `dir/music/private`.
fn config(dir: &Path) -> String {
  let music = dir.join("music");
  std::fs::create_dir_all(music.join("Album")).unwrap();
  std::fs::create_dir_all(music.join("private")).unwrap();
  std::fs::write(music.join("Album/01.mp3"), "one").unwrap();
  std::fs::write(music.join("private/p.mp3"), "p").unwrap();
  format!(
    "[shares]\ndirectories = [\"[Music]{}\", \"!{}\"]\n",
    music.display(),
    music.join("private").display()
  )
}

async fn shared_engine() -> (tempfile::TempDir, Engine) {
  let files = tempfile::tempdir().unwrap();
  let engine = engine(&config(files.path())).await;
  (files, engine)
}

async fn names(shares: &Shares, term: &str) -> Vec<String> {
  names_seen(shares, term, &View::everything()).await
}

/// The files a search for `term` finds that `view` sees.
async fn names_seen(shares: &Shares, term: &str, view: &View) -> Vec<String> {
  let query = SearchQuery {
    terms: vec![term.to_string()],
    exclusions: Vec::new(),
  };
  shares
    .search(&query, None, view)
    .await
    .into_iter()
    .map(|f| f.filename.as_str().to_string())
    .collect()
}

#[test]
fn traversal_is_a_whole_dot_segment() {
  for path in ["foo/../bar", "..", "./x", "/..", ".\\b", "a/."] {
    assert!(traverses(path), "{path}");
  }
  for path in ["foo..bar", ".hidden", "a/..b/c.", "/a/b"] {
    assert!(!traverses(path), "{path}");
  }
}

#[tokio::test]
async fn the_startup_scan_fills_the_index() {
  let (_files, engine) = shared_engine().await;
  let state = engine.state();
  assert!(state.ready && !state.scanning && !state.scan_pending);
  assert_eq!(state.hosts.as_deref(), Some(&["local".to_string()][..]));
  assert_eq!((state.directories, state.files), (2, 1));
  let shares = &engine.shares;
  let listed = shares.local_shares();
  assert_eq!(listed[0].alias, "private");
  assert!(listed[0].is_excluded);
  assert_eq!(listed[0].directories, None);
  assert_eq!(listed[1].alias, "Music");
  assert_eq!(
    listed[1].directories,
    Some(2),
    "the share's own directory counts"
  );
  let contents = shares.share_contents("Music".to_string()).await.unwrap();
  assert_eq!(contents[0].name.as_str(), "Music");
  assert_eq!(contents[1].name.as_str(), "Music\\Album");
  assert_eq!(contents[1].files[0].filename.as_str(), "01.mp3");
  assert_eq!(names(shares, "album").await, ["Music\\Album\\01.mp3"]);
  let found = shares
    .resolve_file("Music\\Album\\01.mp3", &View::everything())
    .await
    .unwrap();
  assert_eq!(found.unwrap().size, 3);
  assert_eq!(
    *shares.shared_counts().borrow(),
    SharedCounts {
      directories: 2,
      files: 1
    }
  );
  assert!(shares.browse_cache(&View::everything()).exists());
}

#[tokio::test]
async fn a_share_hidden_from_a_user_is_answered_as_one_we_do_not_have() {
  let (files, engine) = shared_engine().await;
  let shares = &engine.shares;
  let text = format!(
    "{}[shares.visible_to]\nmusic = [\"buddies\"]\n",
    config(files.path())
  );
  engine.reconfigure(&text).await;
  eventually("shares.shared_counts().borrow().files == 0", async || {
    shares.shared_counts().borrow().files == 0
  })
  .await;
  let everyone = shares.view(&BTreeSet::new());
  let buddies = shares.view(&BTreeSet::from(["buddies".to_string()]));
  assert!(names_seen(shares, "album", &everyone).await.is_empty());
  assert_eq!(
    names_seen(shares, "album", &buddies).await,
    ["Music\\Album\\01.mp3"]
  );
  let listed = |folder: Vec<Directory>| -> Vec<(String, usize)> {
    folder
      .iter()
      .map(|d| (d.name.as_str().to_string(), d.files.len()))
      .collect()
  };
  let hidden = shares.folder("bob", "Music\\Album", &everyone).await;
  let unknown = shares.folder("bob", "Elsewhere", &buddies).await;
  assert_eq!(listed(hidden.unwrap()), [("Music\\Album".to_string(), 0)]);
  assert_eq!(listed(unknown.unwrap()), [("Elsewhere".to_string(), 0)]);
  let seen = shares.folder("bob", "Music\\Album", &buddies).await;
  assert_eq!(listed(seen.unwrap()), [("Music\\Album".to_string(), 1)]);
  let file = "Music\\Album\\01.mp3";
  assert!(
    shares
      .resolve_file(file, &everyone)
      .await
      .unwrap()
      .is_none()
  );
  assert!(shares.resolve_file(file, &buddies).await.unwrap().is_some());
  let browsed = async |view: &View| {
    shares.rebuild_browse_cache(view).await.unwrap();
    let bytes = std::fs::read(shares.browse_cache(view)).unwrap();
    let soulseek_proto::PeerMessage::BrowseResponse(listing) =
      soulseek_proto::PeerMessage::decode(&bytes).unwrap()
    else {
      panic!("not a browse response");
    };
    listing.directories.len()
  };
  assert_eq!(browsed(&everyone).await, 0);
  assert_eq!(browsed(&buddies).await, 2);
  assert_eq!(
    shares.local_shares()[1].visible_to.as_deref(),
    Some(&["buddies".to_string()][..])
  );

  // who sees the share changes: the views kept are forgotten and their files removed, so none
  // is rewritten for a peer that may no longer have it, nor read stale once one has it again
  let written = shares.browse_cache(&everyone);
  let text = format!(
    "{}[shares.visible_to]\nmusic = [\"family\"]\n",
    config(files.path())
  );
  engine.reconfigure(&text).await;
  eventually("!written.exists()", async || !written.exists()).await;
  assert!(lock(&shares.browse_views).kept.is_empty());
  assert_ne!(shares.browse_cache(&everyone), written);
  assert!(shares.browse_cache(&View::everything()).exists());
}

/// A browse cache written for a view of a generation that is forgotten before the file is put in
/// place is never put in place, whether the older generations' files were already removed or
/// the removal waits for the placement to end.
#[tokio::test]
async fn a_browse_cache_of_a_forgotten_generation_is_not_left_behind() {
  let (files, engine) = shared_engine().await;
  let shares = &engine.shares;
  let text = format!(
    "{}[shares.visible_to]\nmusic = [\"buddies\"]\n",
    config(files.path())
  );
  engine.reconfigure(&text).await;
  eventually("shares.shared_counts().borrow().files == 0", async || {
    shares.shared_counts().borrow().files == 0
  })
  .await;
  let everyone = shares.view(&BTreeSet::new());
  let older = |name: &str| shares.cache.join(format!("browse.0-{name}.cache"));

  // the removal of the older generations ran before the file was put in place
  let file = shares.browse_cache(&everyone);
  let written = shares.write_browse_cache(&everyone, &file).await.unwrap();
  std::fs::write(older("removed"), "x").unwrap();
  shares.forget_browse_views();
  eventually("!older('removed').exists()", async || {
    !older("removed").exists()
  })
  .await;
  let (opened, placed) = shares.place_browse_cache(&everyone, written).await.unwrap();
  assert!(!placed);
  assert!(!file.exists());
  assert!(
    opened.file.metadata().await.unwrap().len() > 0,
    "what was written is read"
  );
  let opened_name = opened.path.file_name().unwrap().to_string_lossy();
  assert!(
    opened_name.starts_with("browse.cache.tmp-"),
    "named as the unplaced file it opened, not {opened_name}"
  );

  // a placement in progress as the generation moves on is put in place, then removed
  let file = shares.browse_cache(&everyone);
  let placing = shares.browse_placing.lock().await;
  shares.forget_browse_views();
  std::fs::write(&file, "placed").unwrap();
  tokio::time::sleep(Duration::from_millis(200)).await;
  assert!(file.exists(), "the removal waits for the placement");
  drop(placing);
  eventually("!file.exists()", async || !file.exists()).await;
}

/// A browse whose cache is being written as who sees what changes still gets the listing it
/// asked for, though the file was written for a generation forgotten meanwhile.
#[tokio::test]
async fn a_browse_rebuilt_across_a_visibility_change_gets_its_listing() {
  let (files, engine) = shared_engine().await;
  let shares = &engine.shares;
  let text = format!(
    "{}[shares.visible_to]\nmusic = [\"buddies\"]\n",
    config(files.path())
  );
  engine.reconfigure(&text).await;
  eventually("shares.shared_counts().borrow().files == 0", async || {
    shares.shared_counts().borrow().files == 0
  })
  .await;
  let everyone = shares.view(&BTreeSet::new());
  let unfinished = || {
    std::fs::read_dir(&shares.cache).unwrap().any(|entry| {
      entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with("browse.cache.tmp-")
    })
  };
  let placing = shares.browse_placing.lock().await;
  let (rebuilt, ()) = tokio::join!(shares.rebuild_browse_cache(&everyone), async {
    // the listing is written, and waits to be put in place, as the change comes
    eventually("unfinished()", async || unfinished()).await;
    shares.forget_browse_views();
    drop(placing);
  });
  let mut bytes = Vec::new();
  tokio::io::AsyncReadExt::read_to_end(&mut rebuilt.unwrap().file, &mut bytes)
    .await
    .unwrap();
  assert!(matches!(
    soulseek_proto::PeerMessage::decode(&bytes),
    Ok(soulseek_proto::PeerMessage::BrowseResponse(_))
  ));
}

#[tokio::test]
async fn a_scan_is_one_at_a_time_and_only_a_running_one_cancels() {
  let (_files, engine) = shared_engine().await;
  let shares = &engine.shares;
  eventually("idle(shares)", async || idle(shares)).await;
  let held = shares.take_slot(Edge::Scan).unwrap();
  assert_eq!(
    shares.scan(false, ScanOrigin::Asked),
    Err(ScanConflict::Running)
  );
  assert_eq!(shares.cancel_scan(), Ok(()));
  assert!(held.is_cancelled());
  free_slot(shares);
  assert_eq!(shares.cancel_scan(), Err(ScanConflict::NotRunning));
  assert_eq!(shares.scan(true, ScanOrigin::Asked), Ok(()));
  eventually("idle(shares)", async || idle(shares)).await;
  assert!(engine.state().ready);
}

#[tokio::test]
async fn a_cancel_after_the_scan_ended_while_its_end_is_told_is_no_conflict() {
  let (_files, engine) = shared_engine().await;
  let shares = &engine.shares;
  eventually("idle(shares)", async || idle(shares)).await;
  shares.take_slot(Edge::Scan).unwrap();
  shares.hold(Edge::ScanEnded(ScanResult::Completed(
    SharedCounts::default(),
  )));
  assert_eq!(
    shares.cancel_scan(),
    Ok(()),
    "the scan still holds the slot, as a scan asked for now is told"
  );
  assert_eq!(
    shares.scan(false, ScanOrigin::Asked),
    Err(ScanConflict::Running)
  );
  shares.hold(Edge::Release);
  assert_eq!(shares.cancel_scan(), Err(ScanConflict::NotRunning));
}

#[tokio::test]
async fn a_scan_asked_for_while_the_index_loads_is_the_one_that_follows_it() {
  let (_files, engine) = shared_engine().await;
  let shares = &engine.shares;
  eventually("idle(shares)", async || idle(shares)).await;
  let cancel = shares.take_slot(Edge::Load).unwrap();
  assert_eq!(shares.scan(false, ScanOrigin::Asked), Ok(()));
  assert!(
    !engine.state().ready,
    "nothing is served while the index loads"
  );
  assert!(
    engine.state().scanning,
    "the load shows as the start of its scan"
  );
  assert_eq!(shares.scan(true, ScanOrigin::Asked), Ok(()));
  assert_eq!(shares.scan(false, ScanOrigin::Asked), Ok(()));
  let left = shares.hold(Edge::Loaded(None));
  assert!(
    matches!(left, Phase::Loading { force: true, .. }),
    "a forced ask is kept for the scan after the load"
  );
  assert_eq!(
    shares.scan(false, ScanOrigin::Asked),
    Err(ScanConflict::Running),
    "once that scan runs, it is the one in progress"
  );
  assert_eq!(shares.cancel_scan(), Ok(()));
  assert!(cancel.is_cancelled());
  free_slot(shares);
}

#[tokio::test]
async fn a_forced_scan_asked_for_during_the_startup_load_is_the_scan_after_it() {
  let (files, engine) = shared_engine().await;
  let notices = Arc::new(std::sync::Mutex::new(Vec::new()));
  let heard = notices.clone();
  let (again, _) = engine
    .again_hooked(Box::new(move |notice| {
      lock(&heard).push(notice);
      Box::pin(async {})
    }))
    .await;
  // the startup load runs on a task of its own, which this one lets go on a step at a time
  while !matches!(lock(&again.status).phase, Phase::Loading { .. }) {
    tokio::task::yield_now().await;
  }
  assert_eq!(again.scan(true, ScanOrigin::Asked), Ok(()));
  again.initialized().await;
  eventually("idle(&again)", async || idle(&again)).await;
  assert_eq!(
    lock(&notices).first(),
    Some(&ScanNotice::Started {
      force: true,
      origin: ScanOrigin::Asked
    }),
    "the scan after the load is the one asked for"
  );
  drop(files);
}

#[tokio::test]
async fn a_scan_requested_while_one_runs_stays_pending_after_it() {
  let (_files, engine) = shared_engine().await;
  let shares = &engine.shares;
  eventually("idle(shares)", async || idle(shares)).await;
  // a scan that has written its row when a drift from the disk is reported, then completes
  const STARTED: i64 = i64::MAX - 1;
  shares.take_slot(Edge::Scan).unwrap();
  shares
    .db
    .write(|conn| repository::insert_scan(conn, STARTED, "{}"))
    .await
    .unwrap();
  shares.request_scan().await.unwrap();
  shares
    .db
    .write(|conn| repository::end_scan(conn, STARTED, STARTED))
    .await
    .unwrap();
  shares.settle_pending(shares.filled_from()).await;
  shares.hold(Edge::ScanEnded(ScanResult::Completed(
    SharedCounts::default(),
  )));
  shares.hold(Edge::Release);
  assert!(
    engine.state().scan_pending,
    "the scan may have read the file before it drifted"
  );
}

#[tokio::test]
async fn filters_only_reordered_or_repeated_mark_no_scan_pending() {
  let (_files, engine) = shared_engine().await;
  let shares = &engine.shares;
  eventually("idle(shares)", async || idle(shares)).await;
  let mut options = engine.config.current().values.shares.clone();
  options.filters = vec!["a$".into(), "b$".into()];
  shares.apply_options(&options);
  // a scan would clear what the first change marked
  lock(&shares.status).scan_pending = false;
  shares.publish();
  options.filters = vec!["b$".into(), "a$".into(), "b$".into()];
  shares.apply_options(&options);
  assert!(!engine.state().scan_pending);
  options.filters = vec!["b$".into()];
  shares.apply_options(&options);
  assert!(engine.state().scan_pending);
}

#[tokio::test]
async fn a_removed_share_marks_a_scan_pending_and_is_no_longer_watched() {
  let files = tempfile::tempdir().unwrap();
  let other = files.path().join("other");
  std::fs::create_dir_all(&other).unwrap();
  let base = config(files.path());
  let both = base.replace(
    "directories = [",
    &format!("directories = [\"[Other]{}\", ", other.display()),
  );
  let engine = engine(&both).await;
  let shares = engine.shares.clone();
  eventually(
    "idle(&shares) && lock(&shares.watches).is_some()",
    async || idle(&shares) && lock(&shares.watches).is_some(),
  )
  .await;
  let watched = |shares: &Shares| {
    lock(&shares.watches)
      .as_ref()
      .map(|w| w.roots.clone())
      .unwrap_or_default()
  };
  assert!(watched(&shares).contains(&other));
  engine.reconfigure(&base).await;
  eventually("engine.state().scan_pending", async || {
    engine.state().scan_pending
  })
  .await;
  assert!(
    !watched(&shares).contains(&other),
    "a removed share's watch is dropped at once"
  );
  assert_eq!(shares.listed().iter().filter(|s| !s.excluded).count(), 1);
}

/// What the index holds as the attributes of `Music\Album\01.mp3`.
async fn attributes(shares: &Shares) -> String {
  shares
    .db
    .read(|conn| {
      conn.query_row(
        "SELECT attributeJson FROM files WHERE maskedFilename = 'Music\\Album\\01.mp3'",
        [],
        |row| row.get::<_, String>(0),
      )
    })
    .await
    .unwrap()
}

/// Attributes no read of `01.mp3` gives, so a row that still has them was reused.
const MARKER: &str = r#"[{"type":"BitRate","value":12345}]"#;

/// Puts [`MARKER`] in place of the attributes of `Music\Album\01.mp3`.
async fn mark_attributes(shares: &Shares) {
  shares
    .db
    .write(|conn| {
      conn.execute(
        "UPDATE files SET attributeJson = ?1 WHERE maskedFilename = 'Music\\Album\\01.mp3'",
        [MARKER],
      )
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn an_index_that_fails_to_load_is_scanned_again_without_reusing_rows() {
  let (files, engine) = shared_engine().await;
  let shares = engine.shares.clone();
  eventually("idle(&shares)", async || idle(&shares)).await;
  mark_attributes(&shares).await;
  shares
    .db
    .write(|conn| repository::mark_latest_suspect(conn))
    .await
    .unwrap();
  storage::back_up(&shares.db, &storage::backup_path(&engine.cache()))
    .await
    .unwrap();
  let again = engine.again(CancellationToken::new(), QUIET).await;
  again.initialized().await;
  assert_ne!(attributes(&again).await, MARKER);
  drop(files);
}

/// On a first start there is no backup to load and after a change of the share options the
/// backup is out of date, neither of which is an error; a backup that is there but cannot be
/// read is warned about. Each is scanned over.
#[test]
fn a_missing_or_outdated_backup_is_told_and_an_unreadable_one_warned_about() {
  let runtime = tokio::runtime::Builder::new_current_thread()
    .enable_all()
    .build()
    .unwrap();
  let files = tempfile::tempdir().unwrap();
  let (engine, first) = crate::testing::logged(|| runtime.block_on(engine(&config(files.path()))));
  assert!(!first.contains("WARN"), "{first}");
  assert!(first.contains("Share cache backup is missing"), "{first}");
  let (_, changed) = crate::testing::logged(|| {
    runtime.block_on(async {
      let more = files.path().join("more");
      std::fs::create_dir_all(&more).unwrap();
      let text = format!("[shares]\ndirectories = [\"{}\"]\n", more.display());
      engine.reconfigure(&text).await;
      let again = engine.again(CancellationToken::new(), QUIET).await;
      again.initialized().await;
    })
  });
  assert!(!changed.contains("WARN"), "{changed}");
  assert!(
    changed.contains("Share options changed since previous scan"),
    "{changed}"
  );
  std::fs::write(storage::backup_path(&engine.cache()), "not a database").unwrap();
  let (_, unreadable) = crate::testing::logged(|| {
    runtime.block_on(async {
      let again = engine.again(CancellationToken::new(), QUIET).await;
      again.initialized().await;
    })
  });
  assert!(
    unreadable
      .lines()
      .any(|line| line.contains("WARN") && line.contains("corrupt or out of date")),
    "{unreadable}"
  );
}

#[tokio::test]
async fn a_restart_loads_the_backup_and_scans_once() {
  let (files, engine) = shared_engine().await;
  assert!(storage::backup_path(&engine.cache()).exists());
  let again = engine.again(CancellationToken::new(), QUIET).await;
  again.initialized().await;
  assert!(
    !idle(&again),
    "the scan after loading runs in the background"
  );
  eventually("idle(&again)", async || idle(&again)).await;
  let scans: i64 = again
    .db
    .read(|conn| conn.query_row("SELECT COUNT(*) FROM scans", [], |row| row.get(0)))
    .await
    .unwrap();
  assert_eq!(scans, 2, "the loaded scan and the one after loading");
  assert_eq!(names(&again, "album").await, ["Music\\Album\\01.mp3"]);
  drop(files);
}

#[tokio::test]
async fn the_loads_change_is_told_once_the_loaded_index_is_served_and_counted() {
  let (files, engine) = shared_engine().await;
  let again = engine.again(CancellationToken::new(), QUIET).await;
  let mut changes = again.changes();
  changes.changed().await.unwrap();
  assert!(
    again.index_filled(),
    "a relay agent uploads the index it is told of"
  );
  let counted: u32 = again.local_shares().iter().filter_map(|s| s.files).sum();
  assert_eq!(counted, 1, "and counted");
  again.initialized().await;
  eventually("idle(&again)", async || idle(&again)).await;

  // what an agent reads of the engine to know whether it has an index to upload
  let cancel = again.take_slot(Edge::Load).unwrap();
  assert!(again.loading_or_scanning() && !again.index_filled());
  let totals = SharedCounts {
    directories: 2,
    files: 1,
  };
  again.hold(Edge::Loaded(Some(totals)));
  assert!(again.loading_or_scanning() && again.index_filled());
  free_slot(&again);
  assert!(!again.loading_or_scanning() && again.index_filled());
  drop(cancel);
  let _cancel = again.take_slot(Edge::Load).unwrap();
  again.hold(Edge::Loaded(None));
  assert!(
    again.loading_or_scanning() && !again.index_filled(),
    "a scan after a load that failed fills the index anew"
  );
  free_slot(&again);
  drop(files);
}

/// Makes an index the one the release before the scan state column wrote: its scans table as
/// the first migration made it, with the same rows, and no later migration recorded.
const BEFORE_SCAN_STATE: &str = "ALTER TABLE scans RENAME TO scans_now;
  CREATE TABLE scans (
    timestamp INTEGER PRIMARY KEY,
    options TEXT NOT NULL,
    \"end\" INTEGER DEFAULT NULL,
    suspect INTEGER NOT NULL DEFAULT 0
  );
  INSERT INTO scans SELECT timestamp, options, \"end\", suspect FROM scans_now;
  DROP TABLE scans_now;
  CREATE INDEX idx_scans_timestamp ON scans(timestamp DESC);
  DELETE FROM schema_migrations WHERE version > 1;";

#[tokio::test]
async fn a_backup_from_before_a_migration_is_migrated_and_loaded() {
  let (files, engine) = shared_engine().await;
  let backup = storage::backup_path(&engine.cache());
  rusqlite::Connection::open(&backup)
    .unwrap()
    .execute_batch(BEFORE_SCAN_STATE)
    .unwrap();
  let again = engine.again(CancellationToken::new(), QUIET).await;
  again.initialized().await;
  assert!(
    !idle(&again),
    "the backup was loaded and the scan after loading runs, not a full scan in its place"
  );
  eventually("idle(&again)", async || idle(&again)).await;
  let scans: i64 = again
    .db
    .read(|conn| conn.query_row("SELECT COUNT(*) FROM scans", [], |row| row.get(0)))
    .await
    .unwrap();
  assert_eq!(scans, 2, "the loaded scan and the one after loading");
  drop(files);
}

/// A backup whose recorded checksum of migration `version` differs from this program's, as
/// after a migration file was changed once it ran: the start that finds it scans a fresh index,
/// and the start after that loads the backup the scan wrote.
async fn a_backup_that_does_not_migrate_is_scanned_over_and_replaced(version: u32) {
  let (files, engine) = shared_engine().await;
  let backup = storage::backup_path(&engine.cache());
  let conn = rusqlite::Connection::open(&backup).unwrap();
  if version == 1 {
    conn.execute_batch(BEFORE_SCAN_STATE).unwrap();
  }
  conn
    .execute(
      "UPDATE schema_migrations SET checksum = 'changed' WHERE version = ?1",
      [version],
    )
    .unwrap();
  drop(conn);

  let (stop, scans) = (CancellationToken::new(), async |shares: &Shares| -> i64 {
    shares
      .db
      .read(|conn| conn.query_row("SELECT COUNT(*) FROM scans", [], |row| row.get(0)))
      .await
      .unwrap()
  });
  let repaired = engine.again(stop.clone(), QUIET).await;
  repaired.initialized().await;
  assert!(
    matches!(
      lock(&repaired.status).phase,
      Phase::Idle {
        served: Some(_),
        ended: Some(phase::Ended::Completed)
      }
    ),
    "the repair scan filled a fresh index"
  );
  assert_eq!(scans(&repaired).await, 1, "nothing of the backup was kept");
  stop.cancel();

  let next = engine.again(CancellationToken::new(), QUIET).await;
  next.initialized().await;
  assert!(!idle(&next), "the backup the repair wrote was loaded");
  eventually("idle(&next)", async || idle(&next)).await;
  assert_eq!(
    scans(&next).await,
    2,
    "the repair scan and the one after loading"
  );
  drop(files);
}

#[tokio::test]
async fn a_backup_whose_first_migration_differs_is_scanned_over_and_replaced() {
  a_backup_that_does_not_migrate_is_scanned_over_and_replaced(1).await;
}

#[tokio::test]
async fn a_backup_whose_last_migration_differs_is_scanned_over_and_replaced() {
  a_backup_that_does_not_migrate_is_scanned_over_and_replaced(storage::schema_version()).await;
}

#[tokio::test]
async fn a_scan_holding_the_slot_at_startup_is_not_overwritten_by_a_load() {
  let (files, engine) = shared_engine().await;
  let again = engine.again(CancellationToken::new(), QUIET).await;
  // a scan asked for over the API before the startup load ran
  let held = again.take_slot(Edge::Scan).unwrap();
  again.initialized().await;
  assert!(
    matches!(
      lock(&again.status).phase,
      Phase::Scanning { before: None, .. }
    ),
    "the index is left to the scan that holds the slot"
  );
  assert!(!held.is_cancelled());
  free_slot(&again);
  drop(files);
}

#[tokio::test]
async fn watched_changes_are_applied_by_what_is_on_disk() {
  let (files, engine) = shared_engine().await;
  let shutdown = CancellationToken::new();
  let shares = engine
    .again_in(
      &files.path().join("cache"),
      shutdown.clone(),
      Duration::from_millis(100),
    )
    .await;
  shares.initialized().await;
  // the watches are in place again once the scan after loading is done
  eventually(
    "idle(&shares) && lock(&shares.watches).is_some()",
    async || idle(&shares) && lock(&shares.watches).is_some(),
  )
  .await;
  let album = files.path().join("music/Album");
  std::fs::write(album.join("02.mp3"), "two").unwrap();
  eventually(
    "names(&shares, '02') == ['Music\\Album\\02.mp3']",
    async || names(&shares, "02").await == ["Music\\Album\\02.mp3"],
  )
  .await;
  std::fs::rename(album.join("02.mp3"), album.join("03.mp3")).unwrap();
  eventually("02 gone and 03 found", async || {
    names(&shares, "02").await.is_empty() && names(&shares, "03").await.len() == 1
  })
  .await;
  let disc = files.path().join("music/Disc 2");
  std::fs::create_dir_all(disc.join("Inner")).unwrap();
  std::fs::write(disc.join("Inner/04.mp3"), "four").unwrap();
  eventually(
    "names(&shares, '04') == ['Music\\Disc 2\\Inner\\04.mp3']",
    async || names(&shares, "04").await == ["Music\\Disc 2\\Inner\\04.mp3"],
  )
  .await;
  std::fs::write(files.path().join("music/private/q.mp3"), "q").unwrap();
  std::fs::remove_dir_all(&disc).unwrap();
  eventually("names(&shares, '04').is_empty()", async || {
    names(&shares, "04").await.is_empty()
  })
  .await;
  assert!(
    names(&shares, "q").await.is_empty(),
    "an excluded directory stays out"
  );
  eventually("idle with two files served", async || {
    let status = lock(&shares.status);
    matches!(status.phase, Phase::Idle { served: Some(served), .. } if served.files == 2)
  })
  .await;
  shutdown.cancel();
}

#[tokio::test]
async fn a_startup_scan_leaves_a_held_slot_to_its_scan() {
  let (files, engine) = shared_engine().await;
  let shares = engine.shares.clone();
  eventually("idle(&shares)", async || idle(&shares)).await;
  let held = shares.take_slot(Edge::Scan).unwrap();
  assert!(shares.scan_at_startup(false).await);
  assert!(
    lock(&shares.status)
      .phase
      .cancel()
      .is_some_and(|cancel| !cancel.is_cancelled()),
    "the slot is still the first scan's"
  );
  assert!(shares.take_slot(Edge::Scan).is_none());
  drop(held);
  free_slot(&shares);
  drop(files);
}

#[tokio::test]
async fn lost_events_rescan_the_directory_and_drop_what_is_gone() {
  let (files, engine) = shared_engine().await;
  let shares = engine.shares.clone();
  eventually("idle(&shares)", async || idle(&shares)).await;
  let album = files.path().join("music/Album");
  std::fs::remove_file(album.join("01.mp3")).unwrap();
  std::fs::write(album.join("02.mp3"), "two").unwrap();
  let settings = Arc::new(shares.scan_settings());
  let roots = vec![files.path().join("music")];
  watcher::apply(
    &shares,
    &settings,
    &roots,
    &CancellationToken::new(),
    vec![(album, watcher::Need::Rescan)],
  )
  .await
  .unwrap();
  assert!(
    names(&shares, "01").await.is_empty(),
    "what is gone is pruned"
  );
  assert_eq!(names(&shares, "02").await, ["Music\\Album\\02.mp3"]);
  drop(files);
}

#[tokio::test]
async fn changes_lost_for_a_share_scan_it_once_the_losses_stop() {
  let (files, engine) = shared_engine().await;
  let started = Arc::new(std::sync::Mutex::new(Vec::new()));
  let told = started.clone();
  let (shares, _) = engine
    .again_hooked(Box::new(move |notice| {
      if let ScanNotice::Started { origin, .. } = notice {
        lock(&told).push(origin);
      }
      Box::pin(async {})
    }))
    .await;
  shares.initialized().await;
  eventually(
    "idle(&shares) && !lock(&shares.status).scan_pending",
    async || idle(&shares) && !lock(&shares.status).scan_pending,
  )
  .await;
  let (sender, receiver) = tokio::sync::mpsc::channel(8);
  tokio::spawn(watcher::apply_changes(
    shares.clone(),
    Arc::new(shares.scan_settings()),
    vec![files.path().join("music")],
    CancellationToken::new(),
    receiver,
  ));
  let lost =
    || Ok(notify::Event::new(notify::EventKind::Other).set_flag(notify::event::Flag::Rescan));
  // losses closer together than the quiet time, as while a large copy goes on
  for _ in 0..3 {
    sender.send(lost()).await.unwrap();
    tokio::time::sleep(QUIET * 2 / 5).await;
  }
  assert!(
    lock(&shares.status).scan_pending,
    "the index is marked drifted at once"
  );
  tokio::time::sleep(QUIET / 4).await;
  assert!(
    !lock(&started).contains(&ScanOrigin::Missed),
    "no scan before the shares are quiet"
  );
  eventually("lock(&started).contains(&ScanOrigin::Missed)", async || {
    lock(&started).contains(&ScanOrigin::Missed)
  })
  .await;
  eventually("idle(&shares)", async || idle(&shares)).await;
  assert_eq!(
    lock(&started)
      .iter()
      .filter(|origin| **origin == ScanOrigin::Missed)
      .count(),
    1
  );
  drop(sender);
  drop(files);
}

#[tokio::test]
async fn a_faulted_scan_keeps_the_served_index_ready_and_marks_a_scan_pending() {
  let (files, engine) = shared_engine().await;
  let shares = engine.shares.clone();
  eventually("idle(&shares)", async || idle(&shares)).await;
  let before = engine.state();
  assert!(before.ready);
  shares.take_slot(Edge::Scan).unwrap();
  assert!(
    !engine.state().ready,
    "a scan serves nothing of its own yet"
  );
  shares.faulted("the index refused a write");
  let shown = engine.state();
  assert!(shown.ready, "the index is still served");
  assert!(shown.faulted && shown.scan_pending && !shown.scanning);
  assert_eq!(shown.files, before.files);
  shares.hold(Edge::Release);
  drop(files);
}

#[tokio::test]
async fn the_retention_check_rescans_only_without_a_recent_trusted_scan() {
  let files = tempfile::tempdir().unwrap();
  let config = config(files.path()).replace(
    "[shares]\n",
    "[shares.cache]\nretention = \"1h\"\n[shares]\n",
  );
  let engine = engine(&config).await;
  let shares = engine.shares.clone();
  eventually("idle(&shares)", async || idle(&shares)).await;
  assert!(!shares.retention_tick().await, "the startup scan is recent");
  shares
    .db
    .write(|conn| repository::mark_latest_suspect(conn))
    .await
    .unwrap();
  assert!(
    shares.retention_tick().await,
    "a suspect scan is no trusted one"
  );
  eventually("idle(&shares)", async || idle(&shares)).await;
}

#[tokio::test]
async fn changes_waiting_for_quiet_are_applied_when_the_watches_are_replaced() {
  let (files, engine) = shared_engine().await;
  let shares = engine
    .again_in(
      &files.path().join("cache"),
      CancellationToken::new(),
      Duration::from_secs(600),
    )
    .await;
  shares.initialized().await;
  eventually(
    "idle(&shares) && lock(&shares.watches).is_some()",
    async || idle(&shares) && lock(&shares.watches).is_some(),
  )
  .await;
  std::fs::write(files.path().join("music/Album/05.mp3"), "five").unwrap();
  // the notification needs a moment to reach the watcher before the watches are replaced
  tokio::time::sleep(Duration::from_millis(300)).await;
  let settings = Arc::new(shares.scan_settings());
  shares.watch_shares(settings).await;
  eventually(
    "names(&shares, '05') == ['Music\\Album\\05.mp3']",
    async || names(&shares, "05").await == ["Music\\Album\\05.mp3"],
  )
  .await;
  drop(files);
}

#[tokio::test]
async fn a_change_seen_before_an_exclusion_is_not_shared_after_the_rescan() {
  let files = tempfile::tempdir().unwrap();
  let excluding = config(files.path());
  let music = files.path().join("music");
  let open = format!("[shares]\ndirectories = [\"[Music]{}\"]\n", music.display());
  let engine = engine(&open).await;
  let shares = engine
    .again_in(
      &files.path().join("cache"),
      CancellationToken::new(),
      Duration::from_secs(600),
    )
    .await;
  shares.initialized().await;
  eventually(
    "idle(&shares) && lock(&shares.watches).is_some()",
    async || idle(&shares) && lock(&shares.watches).is_some(),
  )
  .await;
  assert_eq!(names(&shares, "p").await, ["Music\\private\\p.mp3"]);
  std::fs::write(music.join("private/q.mp3"), "q").unwrap();
  // the notification needs a moment to reach the watcher before the options change
  tokio::time::sleep(Duration::from_millis(300)).await;
  engine.reconfigure(&excluding).await;
  eventually("lock(&shares.status).scan_pending", async || {
    lock(&shares.status).scan_pending
  })
  .await;
  shares.scan(false, ScanOrigin::Asked).unwrap();
  eventually("idle and watching, no scan pending", async || {
    idle(&shares) && lock(&shares.watches).is_some() && !lock(&shares.status).scan_pending
  })
  .await;
  // watches dropped rather than retired apply what they saw in a task of their own
  tokio::time::sleep(Duration::from_millis(300)).await;
  assert!(names(&shares, "p").await.is_empty());
  assert!(
    names(&shares, "q").await.is_empty(),
    "the change waiting for quiet was seen under the options before"
  );
  drop(files);
}

#[tokio::test]
async fn a_canceled_scan_leaves_the_engine_idle_at_full_progress() {
  let (files, engine) = shared_engine().await;
  let shares = engine.shares.clone();
  eventually("idle(&shares)", async || idle(&shares)).await;
  let cancel = shares.take_slot(Edge::Scan).unwrap();
  cancel.cancel();
  assert!(!shares.run_scan(false, ScanOrigin::Asked, cancel).await);
  let shown = engine.state();
  assert!(shown.cancelled && shown.scan_pending && !shown.scanning);
  assert_eq!(shown.scan_progress, 1.0);
  assert!(shown.ready, "the index is still served");
  drop(files);
}

/// Adds `dir/other`, holding one file, to the directories `shares` shares as `Other`, beside
/// those `config` lists.
fn add_other(shares: &Shares, config: &Watcher<Config>, files: &Path) {
  let other = files.join("other");
  std::fs::create_dir_all(&other).unwrap();
  std::fs::write(other.join("x.mp3"), "x").unwrap();
  let mut options = config.current().values.shares.clone();
  options
    .directories
    .push(format!("[Other]{}", other.display()));
  shares.apply_options(&options);
}

/// The counts of the configured share `alias`.
fn counts(shares: &Shares, alias: &str) -> (Option<u32>, Option<u32>) {
  let listed = shares.listed();
  let share = listed.iter().find(|s| s.alias == alias).unwrap();
  (share.directories, share.files)
}

#[tokio::test]
async fn a_share_added_since_the_last_scan_is_not_counted_by_watched_changes() {
  let (files, engine) = shared_engine().await;
  let shares = engine.shares.clone();
  eventually("idle(&shares)", async || idle(&shares)).await;
  add_other(&engine.shares, &engine.config, files.path());
  let album = files.path().join("music/Album");
  std::fs::write(album.join("02.mp3"), "two").unwrap();
  watcher::apply(
    &shares,
    &shares.filled_from(),
    &[files.path().join("music")],
    &CancellationToken::new(),
    vec![(album.join("02.mp3"), watcher::Need::Change)],
  )
  .await
  .unwrap();
  assert_eq!(counts(&shares, "Music"), (Some(2), Some(2)));
  assert_eq!(
    counts(&shares, "Other"),
    (None, None),
    "no scan has covered it"
  );
}

#[tokio::test]
async fn options_changed_while_a_scan_runs_stay_pending_and_uncounted() {
  let (files, engine) = shared_engine().await;
  let started = Arc::new(std::sync::atomic::AtomicUsize::new(0));
  let told = started.clone();
  let (shares, state) = engine
    .again_hooked(Box::new(move |notice| {
      if matches!(notice, ScanNotice::Started { .. }) {
        told.fetch_add(1, Ordering::AcqRel);
      }
      Box::pin(async {})
    }))
    .await;
  shares.initialized().await;
  eventually("idle(&shares)", async || idle(&shares)).await;
  // the scan has made its settings and waits for the writer while the options change; it
  // makes them as the hook returns, before it next waits
  let (release, held) = std::sync::mpsc::channel::<()>();
  let (taken, writer_taken) = tokio::sync::oneshot::channel();
  let hold = {
    let db = shares.db.clone();
    tokio::spawn(async move {
      db.write(move |_| {
        taken.send(()).unwrap();
        held.recv().unwrap();
        Ok(())
      })
      .await
    })
  };
  writer_taken.await.unwrap();
  shares.scan(false, ScanOrigin::Asked).unwrap();
  // the startup's scan after the load, then this one
  eventually("started.load(Ordering::Acquire) == 2", async || {
    started.load(Ordering::Acquire) == 2
  })
  .await;
  add_other(&shares, &engine.config, files.path());
  release.send(()).unwrap();
  hold.await.unwrap().unwrap();
  eventually("idle(&shares)", async || idle(&shares)).await;
  let shown = state.borrow().clone();
  assert!(shown.ready && !shown.scanning);
  assert!(shown.scan_pending, "the scan did not cover the share added");
  assert_eq!(counts(&shares, "Other"), (None, None));
  assert_eq!(counts(&shares, "Music"), (Some(2), Some(1)));
  shares.scan(false, ScanOrigin::Asked).unwrap();
  eventually("idle(&shares)", async || idle(&shares)).await;
  assert!(!state.borrow().scan_pending);
  assert_eq!(counts(&shares, "Other"), (Some(1), Some(1)));
}

#[tokio::test]
async fn the_scan_after_the_load_covers_the_shares_as_configured_when_it_starts() {
  let (files, engine) = shared_engine().await;
  let (open, gate) = watch::channel(false);
  let (again, _) = engine
    .again_hooked(Box::new(move |notice| {
      let mut gate = gate.clone();
      Box::pin(async move {
        if matches!(notice, ScanNotice::Started { .. }) {
          gate.wait_for(|open| *open).await.unwrap();
        }
      })
    }))
    .await;
  again.initialized().await;
  // the index is loaded, and the scan that follows waits on the hook to start
  add_other(&again, &engine.config, files.path());
  open.send_replace(true);
  eventually("idle(&again)", async || idle(&again)).await;
  assert_eq!(counts(&again, "Other"), (Some(1), Some(1)));
  assert!(
    !lock(&again.status).scan_pending,
    "the scan covered the share added"
  );
}

#[tokio::test]
async fn a_scan_stopped_before_it_ended_fails_and_frees_the_slot_unless_the_engine_stops() {
  let (files, engine) = shared_engine().await;
  // the hook never returns from a scan's start with `stall`, from its end with `stall_end`
  let (stall, stall_end) = (
    Arc::new(AtomicBool::new(false)),
    Arc::new(AtomicBool::new(false)),
  );
  let notices = Arc::new(std::sync::Mutex::new(Vec::new()));
  let (stalls, stalls_end, heard) = (stall.clone(), stall_end.clone(), notices.clone());
  let (again, _) = engine
    .again_hooked(Box::new(move |notice| {
      let stalled = match notice {
        ScanNotice::Started { .. } => stalls.load(Ordering::Acquire),
        ScanNotice::Ended(_) => stalls_end.load(Ordering::Acquire),
      };
      lock(&heard).push(notice);
      Box::pin(async move {
        if stalled {
          std::future::pending::<()>().await;
        }
      })
    }))
    .await;
  again.initialized().await;
  eventually("idle(&again)", async || idle(&again)).await;
  stall.store(true, Ordering::Release);
  let cancel = again.take_slot(Edge::Scan).unwrap();
  let scan = tokio::spawn({
    let again = again.clone();
    async move { again.run_scan(false, ScanOrigin::Asked, cancel).await }
  });
  // the scan after the load started and ended; this one started and never goes on
  eventually("lock(&notices).len() == 3", async || {
    lock(&notices).len() == 3
  })
  .await;
  scan.abort();
  eventually("idle(&again)", async || idle(&again)).await;
  assert!(matches!(
    lock(&notices).last(),
    Some(ScanNotice::Ended(ScanEnded::Failed(_)))
  ));
  assert!(matches!(
    lock(&again.status).phase,
    Phase::Idle {
      served: Some(_),
      ended: Some(phase::Ended::Failed)
    }
  ));
  stall.store(false, Ordering::Release);
  assert_eq!(again.scan(false, ScanOrigin::Asked), Ok(()));
  eventually("idle(&again)", async || idle(&again)).await;

  // dropped while the hook hears of the end, the slot is freed and the end not told again
  stall_end.store(true, Ordering::Release);
  let told = lock(&notices).len();
  let cancel = again.take_slot(Edge::Scan).unwrap();
  let scan = tokio::spawn({
    let again = again.clone();
    async move { again.run_scan(false, ScanOrigin::Asked, cancel).await }
  });
  eventually("lock(&notices).len() == told + 2", async || {
    lock(&notices).len() == told + 2
  })
  .await;
  scan.abort();
  assert!(scan.await.unwrap_err().is_cancelled());
  assert!(idle(&again));
  assert_eq!(lock(&notices).len(), told + 2, "one end told");
  stall_end.store(false, Ordering::Release);

  // a stop drops a scan the same way, which is no failure and tells the hook nothing
  stall.store(true, Ordering::Release);
  let told = lock(&notices).len();
  let cancel = again.take_slot(Edge::Scan).unwrap();
  let scan = tokio::spawn({
    let again = again.clone();
    async move { again.run_scan(false, ScanOrigin::Asked, cancel).await }
  });
  eventually("lock(&notices).len() == told + 1", async || {
    lock(&notices).len() == told + 1
  })
  .await;
  again.shutdown.cancel();
  scan.abort();
  assert!(scan.await.unwrap_err().is_cancelled());
  assert!(matches!(lock(&again.status).phase, Phase::Scanning { .. }));
  assert_eq!(lock(&notices).len(), told + 1);
  drop(files);
}

/// The state of the scan `shares` records as started at `started_at`.
async fn scan_state(shares: &Shares, started_at: i64) -> String {
  shares
    .db
    .read(move |conn| {
      conn.query_row(
        "SELECT state FROM scans WHERE timestamp = ?1",
        [started_at],
        |row| row.get(0),
      )
    })
    .await
    .unwrap()
}

/// A stop cuts off the scan after one that finished, in an engine whose configuration ends in
/// `extra`: the next start ends its row as failed and loads the index, reusing its rows.
async fn a_scan_cut_off_by_a_stop_is_ended_and_the_index_before_it_loaded(extra: &str) {
  let files = tempfile::tempdir().unwrap();
  let engine = engine(&(config(files.path()) + extra)).await;
  let shares = &engine.shares;
  eventually("idle(shares)", async || idle(shares)).await;
  mark_attributes(shares).await;
  let finished = shares
    .db
    .read(repository::latest_scan)
    .await
    .unwrap()
    .unwrap();
  let cut = finished.started_at + 1;
  if shares.in_memory {
    // what the next start finds is the backup
    let backup = storage::backup_path(&engine.cache());
    storage::back_up(&shares.db, &backup).await.unwrap();
    rusqlite::Connection::open(&backup)
      .unwrap()
      .execute(
        "INSERT INTO scans (timestamp, options) VALUES (?1, ?2)",
        rusqlite::params![cut, finished.options],
      )
      .unwrap();
  } else {
    let options = finished.options.clone();
    shares
      .db
      .write(move |conn| repository::insert_scan(conn, cut, &options))
      .await
      .unwrap();
  }
  let again = engine.again(CancellationToken::new(), QUIET).await;
  again.initialized().await;
  eventually("idle(&again)", async || idle(&again)).await;
  assert_eq!(scan_state(&again, cut).await, "failed");
  assert_eq!(
    attributes(&again).await,
    MARKER,
    "loaded and scanned again reusing its rows, not scanned over"
  );
}

#[tokio::test]
async fn a_scan_cut_off_by_a_stop_leaves_the_backup_before_it_loaded() {
  a_scan_cut_off_by_a_stop_is_ended_and_the_index_before_it_loaded("").await;
}

#[tokio::test]
async fn a_scan_cut_off_by_a_stop_leaves_the_index_on_disk_before_it_loaded() {
  a_scan_cut_off_by_a_stop_is_ended_and_the_index_before_it_loaded(
    "[shares.cache]\nstorage_mode = \"disk\"\n",
  )
  .await;
}

#[tokio::test]
async fn an_agents_index_is_served_beside_the_local_one_until_it_goes() {
  serves_an_agent("", false).await;
}

#[tokio::test]
async fn an_agents_index_on_disk_is_served_the_same() {
  serves_an_agent("[shares.cache]\nstorage_mode = \"disk\"\n", false).await;
}

#[tokio::test]
async fn a_volatile_index_serves_an_agent_and_keeps_it_for_no_later_start() {
  serves_an_agent("", true).await;
}

/// An agent's engine sharing `music` with `Other/02.flac` beside the album, with its index
/// dumped to `dump.db` among its files and the shares it lists.
struct Agent {
  files: tempfile::TempDir,
  engine: Engine,
  dump: PathBuf,
  listed: Vec<api_types::shares::Share>,
}

async fn agent_dump() -> Agent {
  let (files, engine) = shared_engine().await;
  std::fs::create_dir_all(files.path().join("music/Other")).unwrap();
  std::fs::write(files.path().join("music/Other/02.flac"), "agent").unwrap();
  engine.shares.scan(false, ScanOrigin::Asked).unwrap();
  eventually(
    "idle(&engine.shares) && engine.state().files == 2",
    async || idle(&engine.shares) && engine.state().files == 2,
  )
  .await;
  let dump = files.path().join("dump.db");
  engine.shares.dump(&dump).await.unwrap();
  let listed = engine.shares.local_shares();
  Agent {
    files,
    engine,
    dump,
    listed,
  }
}

/// A controller whose configuration ends in `extra`, keeping nothing across a stop when
/// `volatile`, loads, serves and drops an agent's index.
async fn serves_an_agent(extra: &str, volatile: bool) {
  let files = tempfile::tempdir().unwrap();
  let controller = engine_as(&(config(files.path()) + extra), volatile).await;
  let kept = usize::from(!volatile);
  // the agent's index is another engine's dump, with a share of its own
  let Agent {
    files: _agent_files,
    engine: agent,
    dump,
    listed,
  } = agent_dump().await;

  let shares = &controller.shares;
  let counted = shares
    .load_host("nas", listed.clone(), &dump)
    .await
    .unwrap();
  assert_eq!((counted.directories, counted.files), (3, 2));
  assert_eq!(
    dump.exists(),
    volatile,
    "the upload is the kept file, or left to its caller when volatile"
  );
  let state = controller.state();
  assert_eq!(
    state.hosts.as_deref(),
    Some(&["local".to_string(), "nas".to_string()][..])
  );
  assert_eq!((state.directories, state.files), (5, 3));
  assert_eq!(shares.shared_counts().borrow().files, 3);
  assert_eq!(
    names(shares, "flac").await,
    ["Music\\Other\\02.flac"],
    "the agent's files are searched"
  );
  let found = shares
    .resolve_file("Music\\Other\\02.flac", &View::everything())
    .await
    .unwrap()
    .unwrap();
  assert_eq!((found.host.as_str(), found.size), ("nas", 5));
  let local = shares
    .resolve_file("Music\\Album\\01.mp3", &View::everything())
    .await
    .unwrap()
    .unwrap();
  assert_eq!(
    local.host, "local",
    "a file both hosts have is the local one"
  );
  let browsed = shares.browse().await.unwrap();
  let album = browsed
    .iter()
    .find(|d| d.name.as_str() == "Music\\Album")
    .unwrap();
  assert_eq!(
    album.files.len(),
    2,
    "a directory both hosts have lists both files"
  );
  let by_host = shares.agent_shares();
  assert_eq!(by_host[0].0, "nas");
  assert_eq!(by_host[0].1[0].alias, listed[0].alias);

  std::fs::write(&dump, b"not a database").unwrap();
  let refused = shares
    .load_host("nas", listed.clone(), &dump)
    .await
    .unwrap_err();
  assert!(matches!(refused, HostError::Invalid(_)), "{refused}");
  assert_eq!(
    names(shares, "flac").await.len(),
    1,
    "a refused upload keeps the host"
  );
  let agent_files = || {
    let mut files: Vec<String> = std::fs::read_dir(controller.cache())
      .unwrap()
      .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
      .filter(|name| name.starts_with("shares.nas."))
      .collect();
    files.sort();
    files
  };
  let first = agent_files();
  assert_eq!(first.len(), kept, "{first:?}");
  agent
    .shares
    .dump(&dump.with_extension("again"))
    .await
    .unwrap();
  shares
    .load_host("nas", listed.clone(), &dump.with_extension("again"))
    .await
    .unwrap();
  assert_eq!(names(shares, "flac").await.len(), 1);
  eventually("the agent files rewritten", async || {
    let now = agent_files();
    now.len() == kept && (volatile || now != first)
  })
  .await;

  assert!(shares.remove_host("nas"));
  assert!(!shares.remove_host("nas"));
  assert!(names(shares, "flac").await.is_empty());
  assert_eq!(shares.shared_counts().borrow().files, 1);
  assert_eq!(
    controller.state().hosts.as_deref(),
    Some(&["local".to_string()][..])
  );

  // the index of the agent that left still tells which files were its, unless the view hides
  // them, and unless volatile is kept on disk for the next start
  let theirs = "Music\\Other\\02.flac";
  let everything = View::everything();
  assert_eq!(shares.away_holding(theirs, &everything).await, ["nas"]);
  assert!(
    shares
      .away_holding("Music\\Other\\never.flac", &everything)
      .await
      .is_empty()
  );
  let hiding = View::of(
    &options::Shares {
      visible_to: [("Music".to_string(), vec!["family".to_string()])].into(),
      ..options::Shares::default()
    },
    &std::collections::BTreeSet::new(),
  );
  assert!(shares.away_holding(theirs, &hiding).await.is_empty());
  assert_eq!(agent_files().len(), kept);
  let restarted = controller.again(CancellationToken::new(), QUIET).await;
  let found = restarted.away_holding(theirs, &everything).await;
  if volatile {
    assert!(found.is_empty(), "nothing is kept across a volatile stop");
  } else {
    assert_eq!(found, ["nas"], "kept across a stop");
    // a volatile start takes no index an earlier start kept, and deletes it
    let volatile = controller.again_as(true).await;
    assert!(volatile.away_holding(theirs, &everything).await.is_empty());
    eventually("agent_files().is_empty()", async || {
      agent_files().is_empty()
    })
    .await;
  }
  assert_eq!(restarted.forget_away("nas"), !volatile);
  assert!(shares.forget_away("nas"));
  assert!(!shares.forget_away("nas"));
}

/// The directory names the browse cache of `view` lists.
fn cached_directories(shares: &Shares, view: &View) -> Vec<String> {
  let bytes = std::fs::read(shares.browse_cache(view)).unwrap();
  let soulseek_proto::PeerMessage::BrowseResponse(listing) =
    soulseek_proto::PeerMessage::decode(&bytes).unwrap()
  else {
    panic!("not a browse response");
  };
  listing
    .directories
    .iter()
    .map(|d| d.name.as_str().to_string())
    .collect()
}

#[tokio::test]
async fn a_browse_cache_read_before_an_agent_changed_never_replaces_one_read_after() {
  let (_files, controller) = shared_engine().await;
  let agent = agent_dump().await;
  let shares = &controller.shares;
  let everything = View::everything();
  let file = shares.browse_cache(&everything);
  let other = "Music\\Other".to_string();
  assert!(shares.current_browse_cache(&everything).is_some());

  // a refresh reads the shares, the agent connects, the rewrite after the settle lands first
  let before = shares.write_browse_cache(&everything, &file).await.unwrap();
  shares
    .load_host("nas", agent.listed.clone(), &agent.dump)
    .await
    .unwrap();
  assert_eq!(
    shares.current_browse_cache(&everything),
    None,
    "the cache is behind the agent"
  );
  let after = shares.write_browse_cache(&everything, &file).await.unwrap();
  assert!(
    shares
      .place_browse_cache(&everything, after)
      .await
      .unwrap()
      .1
  );
  let (_, placed) = shares
    .place_browse_cache(&everything, before)
    .await
    .unwrap();
  assert!(cached_directories(shares, &everything).contains(&other));
  assert!(!placed, "the earlier read is discarded");
  assert_eq!(shares.current_browse_cache(&everything), Some(file.clone()));

  // a refresh reads the shares, the agent drops, the earlier read lands first: it stays behind
  // until the rewrite after the settle
  let before = shares.write_browse_cache(&everything, &file).await.unwrap();
  assert!(shares.remove_host("nas"));
  assert!(
    shares
      .place_browse_cache(&everything, before)
      .await
      .unwrap()
      .1
  );
  assert!(cached_directories(shares, &everything).contains(&other));
  assert_eq!(shares.current_browse_cache(&everything), None);
  eventually(
    "shares.current_browse_cache(&everything).is_some()",
    async || shares.current_browse_cache(&everything).is_some(),
  )
  .await;
  assert!(!cached_directories(shares, &everything).contains(&other));

  let unfinished: Vec<String> = std::fs::read_dir(controller.cache())
    .unwrap()
    .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
    .filter(|name| name.starts_with("browse.cache.tmp-"))
    .collect();
  assert!(unfinished.is_empty(), "{unfinished:?}");
}
