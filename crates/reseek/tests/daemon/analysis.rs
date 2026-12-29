//! The analysis calls against the in-memory daemon: a downloaded file analyzed by its path and
//! by its download, its report, its spectrogram and its waveform, the event and the frame raised
//! once, files outside the roots refused, unreadable files reported rather than failed, the
//! user's judgment kept across a restart and a batch larger than the queue run whole. What the
//! analyzer reads in a file is tested where the analyzer is made: a test here checks what the
//! daemon does with a reading.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use api_types::events::{Event, EventType};
use api_types::files::FileRoot;
use api_types::transfers::TransferOutcome;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use choon::fixtures::{Bitrate, music, pink, write_mp3};
use reseek::testing::{TRUSTED, TestApp, app, request};
use reseek_files::FileTarget;
use reseek_shares::testing::{PATIENCE, eventually};
use reseek_transfer_records::state::State;
use reseek_transfer_records::{Record, store as transfers};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use uuid::Uuid;

/// One analysis at a time, so a test knows which files wait.
const ONE_WORKER: &str = "[analysis]\nworkers = 1\n";

/// The analysis route of the file `relative` under the downloads directory.
fn route(relative: &str) -> String {
  format!(
    "/api/v0/files/downloads/files/{}/analysis",
    URL_SAFE_NO_PAD.encode(relative)
  )
}

/// Writes an MP3 of generated music at `relative` under the downloads directory. The music is
/// made and encoded once, and every file is a copy of it. A lossy file skips the analyzer's
/// frame grid scan, which costs seconds of a processor for each lossless file.
fn music_file(app: &TestApp, relative: &str) {
  static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
  let bytes = BYTES.get_or_init(|| {
    let dir = tempfile::tempdir().unwrap();
    let encoded = dir.path().join("music.mp3");
    write_mp3(&music(1, 44_100, pink), Bitrate::Kbps128, &encoded);
    std::fs::read(encoded).unwrap()
  });
  let path = app.state.paths.downloads.join(relative);
  std::fs::create_dir_all(path.parent().unwrap()).unwrap();
  std::fs::write(path, bytes).unwrap();
}

/// The JSON header of a binary answer and the bytes after it.
fn framed(body: &[u8]) -> (Value, &[u8]) {
  let length = u32::from_le_bytes(body[..4].try_into().unwrap()) as usize;
  let header = serde_json::from_slice(&body[4..4 + length]).unwrap();
  (header, &body[4 + length..])
}

/// How many files the analysis directory holds.
fn kept(app: &TestApp) -> usize {
  std::fs::read_dir(app.state.paths.data.join("analysis"))
    .unwrap()
    .count()
}

/// Waits until no analysis is queued or running; the test app scans no shares, so the queue holds
/// only what the test asked for.
async fn settled(app: &TestApp) {
  eventually("the analyses finished", async || {
    let (status, queue) = app.call("GET", "/api/v0/analysis/queue", None).await;
    assert_eq!(status, 200);
    queue["entries"].as_array().unwrap().is_empty() && queue["backlog"] == 0
  })
  .await;
}

/// The ids of the jobs that end from now on, as `JobFinished` tells them.
fn job_ends(app: &TestApp) -> mpsc::UnboundedReceiver<Uuid> {
  let (sender, ends) = mpsc::unbounded_channel();
  app
    .state
    .events
    .subscribe("job-ends", Some(EventType::JobFinished), move |record| {
      if let Event::JobFinished(job) = &record.event {
        sender.send(job.id).unwrap();
      }
      async { Ok(()) }
    });
  ends
}

/// Waits until the job `job` has ended.
async fn ended(ends: &mut mpsc::UnboundedReceiver<Uuid>, job: &str) {
  let job: Uuid = job.parse().unwrap();
  let waited = tokio::time::timeout(PATIENCE, async {
    while ends.recv().await.unwrap() != job {}
  });
  waited.await.expect("the job ended");
}

/// The relative path of the file `hold_the_worker` keeps running.
const HELD: &str = "held.mp3";

/// Takes the one worker with a file of no job, so every file queued until `release` waits.
async fn hold_the_worker(app: &TestApp) -> Uuid {
  music_file(app, HELD);
  let target = FileTarget::File {
    root: FileRoot::Downloads,
    path: HELD.to_string(),
  };
  app.state.analysis.hold_worker(&target).await
}

/// Frees the worker `hold_the_worker` took as `part`.
fn release(app: &TestApp, part: Uuid) {
  app.state.analysis.release_worker(part);
}

/// Counts the `FileAnalysisComplete` events raised.
fn count_events(app: &TestApp) -> Arc<AtomicUsize> {
  let count = Arc::new(AtomicUsize::new(0));
  let counted = count.clone();
  app.state.events.subscribe(
    "analysis-test",
    Some(EventType::FileAnalysisComplete),
    move |_| {
      counted.fetch_add(1, Ordering::SeqCst);
      async { Ok(()) }
    },
  );
  count
}

#[tokio::test]
async fn a_download_is_analyzed_reported_drawn_and_announced_once() {
  let app = app(TRUSTED, &[]).await;
  music_file(&app, "Album/01.mp3");
  let mut record = Record::download("alice", "@@share\\Album\\01.mp3", 3);
  record.state = State::Completed(TransferOutcome::Succeeded);
  let local = app.state.paths.downloads.join("Album/01.mp3");
  record.local_path = Some(local.to_string_lossy().into_owned());
  let id = record.id;
  let inserted = record.clone();
  app
    .state
    .transfers
    .write(move |conn| transfers::insert(conn, &inserted))
    .await
    .unwrap();
  let events = count_events(&app);
  let mut stream = app
    .stream_from(
      "127.0.0.1:1",
      request("GET", "/api/v0/live?topics=transfers", None),
    )
    .await;
  assert_eq!(stream.next().await.unwrap().event, "hello");

  let (status, created) = app.call("POST", &route("Album/01.mp3"), None).await;
  assert_eq!(status, 202, "{created}");
  assert!(created["jobId"].is_string());
  let (status, _) = app.call("POST", &route("Album/01.mp3"), None).await;
  assert_eq!(status, 409, "queued, running or analyzed already");
  let frames = stream.until("files.analysis").await;
  let queued = frames
    .iter()
    .find(|frame| frame.event == "files.analysisQueued")
    .unwrap_or_else(|| panic!("no frame said the file was queued: {frames:?}"));
  assert_eq!(queued.data["root"], "downloads");
  assert_eq!(queued.data["relativePath"], "Album/01.mp3");
  assert_eq!(queued.data["transferId"], json!(id));
  let frame = &frames.last().unwrap().data;
  assert_eq!(frame["transferId"], json!(id));
  let verdict = frame["verdict"].clone();
  assert!(verdict.is_string(), "{frame}");
  settled(&app).await;

  let (status, report) = app.call("GET", &route("Album/01.mp3"), None).await;
  assert_eq!(status, 200, "{report}");
  assert_eq!(report["verdict"], verdict, "the frame's");
  assert_eq!(report["path"], local.to_string_lossy().as_ref());
  // named as the files endpoints and the transfers name it, for a client to find its rows by
  assert_eq!(report["root"], "downloads");
  assert_eq!(report["relativePath"], "Album/01.mp3");
  assert_eq!(report["transferId"], json!(id));
  assert_eq!(report["override"], Value::Null);
  let url = report["spectrogramUrl"].as_str().unwrap();
  assert_eq!(url, format!("{}/spectrogram", route("Album/01.mp3")));
  let layout = &report["spectrogram"];
  assert_eq!(layout["bins"], 512);
  assert_eq!(
    layout["scale"], "log",
    "the option's until a viewer picks one"
  );
  let by_download = format!("/api/v0/transfers/downloads/{id}/analysis?windows=false");
  let (status, same) = app.call("GET", &by_download, None).await;
  assert_eq!(status, 200);
  assert_eq!(same["windows"], Value::Null);
  assert_eq!(same["analyzedAt"], report["analyzedAt"]);
  let (_, listed) = app.call("GET", "/api/v0/analysis", None).await;
  let listed = &listed["items"];
  assert_eq!(listed[0]["relativePath"], "Album/01.mp3");
  assert_eq!(listed[0]["transferId"], json!(id));
  assert_eq!(listed[0]["verdict"], verdict);

  let overview = app.send(request("GET", url, None)).await;
  assert_eq!(overview.status, 200);
  assert_eq!(overview.headers["content-type"], "application/octet-stream");
  let (_, columns) = framed(&overview.body);
  assert!(columns.iter().any(|b| *b > 128), "music is loud somewhere");
  // a viewer that has it already is told so
  let tag = overview.headers["etag"].to_str().unwrap().to_string();
  let mut again = request("GET", url, None);
  again
    .headers_mut()
    .insert("if-none-match", tag.parse().unwrap());
  let again = app.send(again).await;
  assert_eq!(again.status, 304);
  assert!(again.body.is_empty());
  let tile = app
    .send(request("GET", &format!("{url}?tile=0"), None))
    .await;
  assert_eq!(tile.status, 200);
  assert_ne!(tile.headers["etag"].to_str().unwrap(), tag);
  let past = app
    .send(request("GET", &format!("{url}?tile=9"), None))
    .await;
  assert_eq!(past.status, 404);
  let waveform = format!("/api/v0/transfers/downloads/{id}/analysis/waveform");
  let waveform = app.send(request("GET", &waveform, None)).await;
  assert_eq!(waveform.status, 200);
  let (header, peaks) = framed(&waveform.body);
  assert_eq!(peaks.len(), header["peaks"].as_u64().unwrap() as usize * 2);
  let spectra = format!("{}/spectra", route("Album/01.mp3"));
  let spectra = app.send(request("GET", &spectra, None)).await;
  let (header, _) = framed(&spectra.body);
  assert_eq!(
    header["windows"],
    report["windows"].as_array().unwrap().len()
  );

  assert_eq!(events.load(Ordering::SeqCst), 1);
  let (status, _) = app.call("POST", &route("Album/01.mp3"), None).await;
  assert_eq!(status, 409, "the report is current");
  let (status, _) = app
    .call(
      "POST",
      &format!("/api/v0/transfers/downloads/{id}/analysis?force=true"),
      None,
    )
    .await;
  assert_eq!(status, 202);
  settled(&app).await;
  // the event subscriber runs on its own task
  eventually("the second analysis announced", async || {
    events.load(Ordering::SeqCst) >= 2
  })
  .await;
  assert_eq!(events.load(Ordering::SeqCst), 2, "once per analysis");
}

#[cfg(unix)]
#[tokio::test]
async fn a_file_outside_the_roots_is_refused() {
  let app = app(TRUSTED, &[]).await;
  let elsewhere = tempfile::tempdir().unwrap();
  let outside = elsewhere.path().join("x.flac");
  std::fs::write(&outside, b"outside").unwrap();
  let downloads = &app.state.paths.downloads;
  std::fs::create_dir_all(downloads).unwrap();
  std::os::unix::fs::symlink(&outside, downloads.join("link.flac")).unwrap();
  let (status, body) = app.call("POST", &route("link.flac"), None).await;
  assert_eq!(status, 403, "{body}");
  let (status, _) = app.call("GET", &route("link.flac"), None).await;
  assert_eq!(status, 403);
  let escape = format!(
    "/api/v0/files/downloads/files/{}/analysis",
    URL_SAFE_NO_PAD.encode("../x.flac")
  );
  let (status, _) = app.call("POST", &escape, None).await;
  assert_eq!(status, 400);
  let (status, _) = app.call("POST", &route("missing.flac"), None).await;
  assert_eq!(status, 404);
}

#[tokio::test]
async fn unreadable_files_are_reported_inconclusive_not_failed() {
  let app = app(TRUSTED, &[]).await;
  let downloads = app.state.paths.downloads.clone();
  std::fs::create_dir_all(&downloads).unwrap();
  std::fs::write(downloads.join("noise.flac"), b"this is not audio at all").unwrap();
  std::fs::write(downloads.join("empty.wav"), b"").unwrap();
  for name in ["noise.flac", "empty.wav"] {
    let (status, _) = app.call("POST", &route(name), None).await;
    assert_eq!(status, 202, "{name}");
  }
  settled(&app).await;
  for name in ["noise.flac", "empty.wav"] {
    let (status, report) = app.call("GET", &route(name), None).await;
    assert_eq!(status, 200, "{name}: {report}");
    assert_eq!(report["verdict"], "inconclusive", "{name}");
    assert!(
      !report["limitations"].as_array().unwrap().is_empty(),
      "{name}: {report}"
    );
  }
  let (_, noise) = app.call("GET", &route("noise.flac"), None).await;
  assert_eq!(noise["claimed"]["codec"], "unknown");
  assert_eq!(noise["spectrogram"], Value::Null);
  let pictures = format!("{}/spectrogram", route("noise.flac"));
  let (status, _) = app.call("GET", &pictures, None).await;
  assert_eq!(status, 404);
}

#[tokio::test]
async fn the_judgment_is_kept_across_a_restart_and_beside_a_new_analysis() {
  let app = app(TRUSTED, &[]).await;
  music_file(&app, "a.mp3");
  let judgment = format!("{}/override", route("a.mp3"));
  let fake = json!({ "verdict": "fake", "note": "sounds like 128k" });
  let (status, _) = app.call("PUT", &judgment, Some(fake.clone())).await;
  assert_eq!(status, 404, "nothing to judge before an analysis");
  app.call("POST", &route("a.mp3"), None).await;
  settled(&app).await;
  let (_, read) = app.call("GET", &route("a.mp3"), None).await;
  let (status, _) = app.call("PUT", &judgment, Some(fake)).await;
  assert_eq!(status, 204);

  let app = app.restarted(&[]).await;
  let (_, report) = app.call("GET", &route("a.mp3"), None).await;
  assert!(read["verdict"].is_string(), "{read}");
  assert_eq!(
    report["verdict"], read["verdict"],
    "the reading stays beside it"
  );
  assert_eq!(report["override"]["verdict"], "fake");
  assert_eq!(report["override"]["note"], "sounds like 128k");
  assert!(report["override"]["by"].is_string());
  let (_, listed) = app.call("GET", "/api/v0/analysis", None).await;
  let listed = &listed["items"];
  assert_eq!(listed[0]["override"]["verdict"], "fake");
  assert_eq!(listed[0]["windows"], Value::Null);

  app
    .call("POST", &format!("{}?force=true", route("a.mp3")), None)
    .await;
  settled(&app).await;
  let (_, report) = app.call("GET", &route("a.mp3"), None).await;
  assert_eq!(
    report["override"]["verdict"], "fake",
    "a new analysis keeps it"
  );

  let (status, _) = app.call("DELETE", &judgment, None).await;
  assert_eq!(status, 204);
  let (_, report) = app.call("GET", &route("a.mp3"), None).await;
  assert_eq!(report["override"], Value::Null);
}

#[tokio::test]
async fn a_report_and_its_judgment_outlive_the_file() {
  let app = app(TRUSTED, &[]).await;
  music_file(&app, "Album/02.mp3");
  let mut record = Record::download("alice", "@@share\\Album\\02.mp3", 3);
  record.state = State::Completed(TransferOutcome::Succeeded);
  let local = app.state.paths.downloads.join("Album/02.mp3");
  record.local_path = Some(local.to_string_lossy().into_owned());
  let id = record.id;
  app
    .state
    .transfers
    .write(move |conn| transfers::insert(conn, &record))
    .await
    .unwrap();
  let by_download = format!("/api/v0/transfers/downloads/{id}/analysis");
  app.call("POST", &by_download, None).await;
  settled(&app).await;
  let fake = json!({ "verdict": "fake", "note": "a transcode" });
  let (status, _) = app
    .call("PUT", &format!("{by_download}/override"), Some(fake))
    .await;
  assert_eq!(status, 204);

  std::fs::remove_file(&local).unwrap();
  let (status, report) = app.call("GET", &by_download, None).await;
  assert_eq!(status, 200, "{report}");
  assert_eq!(report["override"]["verdict"], "fake");
  let limitations = report["limitations"].as_array().unwrap();
  assert!(
    limitations.contains(&json!("The file is no longer there")),
    "{report}"
  );
  let (status, _) = app.call("GET", &route("Album/02.mp3"), None).await;
  assert_eq!(status, 200, "by its path too");
  let image = app
    .send(request("GET", &format!("{by_download}/spectrogram"), None))
    .await;
  assert_eq!(image.status, 200);
  let legit = json!({ "verdict": "legit" });
  let (status, _) = app
    .call("PUT", &format!("{by_download}/override"), Some(legit))
    .await;
  assert_eq!(status, 204);
  let (status, _) = app
    .call("DELETE", &format!("{by_download}/override"), None)
    .await;
  assert_eq!(status, 204);
  let (status, _) = app
    .call("POST", &format!("{by_download}?force=true"), None)
    .await;
  assert_eq!(status, 404, "a file that is gone cannot be analyzed again");
}

#[tokio::test]
async fn spectrograms_beyond_the_cache_limit_go_least_recently_viewed_first() {
  let app = app(&format!("remote_configuration = true\n{TRUSTED}"), &[]).await;
  for name in ["a.mp3", "b.mp3", "c.mp3"] {
    music_file(&app, name);
  }
  for name in ["a.mp3", "b.mp3"] {
    app.call("POST", &route(name), None).await;
    settled(&app).await;
  }
  assert_eq!(kept(&app), 2);
  let spectrogram = |name: &str| format!("{}/spectrogram", route(name));
  assert_eq!(
    app
      .send(request("GET", &spectrogram("a.mp3"), None))
      .await
      .status,
    200
  );

  // lowering the limit removes at once, and the one viewed last stays
  let lowered = json!({ "set": { "analysis.cache_max_bytes": "1B" } });
  let (status, body) = app.call("PATCH", "/api/v0/options", Some(lowered)).await;
  assert_eq!(status, 200, "{body}");
  eventually("kept(&app) == 1", async || kept(&app) == 1).await;
  assert_eq!(kept(&app), 1, "the most recently viewed kept");
  let (status, gone) = app.call("GET", &spectrogram("b.mp3"), None).await;
  assert_eq!(status, 404, "{gone}");

  // a new analysis over the limit removes the least recently viewed
  app.call("POST", &route("c.mp3"), None).await;
  settled(&app).await;
  assert_eq!(kept(&app), 1, "the newest report's file");
  assert_eq!(app.call("GET", &spectrogram("a.mp3"), None).await.0, 404);
  assert_eq!(
    app
      .send(request("GET", &spectrogram("c.mp3"), None))
      .await
      .status,
    200
  );
}

#[tokio::test]
async fn a_queued_analysis_can_be_canceled_and_a_window_read() {
  let app = app(&format!("{TRUSTED}{ONE_WORKER}"), &[]).await;
  for name in ["a.mp3", "b.mp3", "c.mp3"] {
    music_file(&app, name);
  }
  let held = hold_the_worker(&app).await;
  let mut ids = Vec::new();
  for name in ["a.mp3", "b.mp3", "c.mp3"] {
    let (status, created) = app.call("POST", &route(name), None).await;
    assert_eq!(status, 202);
    ids.push(created["jobId"].as_str().unwrap().to_string());
  }
  let (status, _) = app
    .call(
      "DELETE",
      &format!("/api/v0/analysis/queue/{}", ids[2]),
      None,
    )
    .await;
  assert_eq!(status, 204);
  let (_, queue) = app.call("GET", "/api/v0/analysis/queue", None).await;
  let entries = &queue["entries"];
  let listed: Vec<&str> = entries
    .as_array()
    .unwrap()
    .iter()
    .map(|j| j["relativePath"].as_str().unwrap())
    .collect();
  assert_eq!(
    listed,
    [HELD, "a.mp3", "b.mp3"],
    "the canceled job's file left the queue: {entries}"
  );
  // a file in the queue is named as the request named it, so any client can find it
  let waiting = entries
    .as_array()
    .unwrap()
    .iter()
    .find(|j| j["relativePath"] == "b.mp3")
    .unwrap();
  assert_eq!(waiting["root"], "downloads");
  assert_eq!(waiting["state"], "queued");
  let unknown = format!("/api/v0/analysis/queue/{}", uuid::Uuid::new_v4());
  assert_eq!(app.call("DELETE", &unknown, None).await.0, 404);
  release(&app, held);
  settled(&app).await;
  let (status, _) = app.call("GET", &route("c.mp3"), None).await;
  assert_eq!(status, 404, "the canceled file was not analyzed");

  let (status, window) = app
    .call("GET", &format!("{}/windows/3", route("a.mp3")), None)
    .await;
  assert_eq!(status, 200, "{window}");
  let (_, report) = app.call("GET", &route("a.mp3"), None).await;
  assert!(window["startSeconds"].is_number(), "{window}");
  assert_eq!(window["startSeconds"], report["windows"][3]["startSeconds"]);
  assert_eq!(window["hz"].as_array().unwrap().len(), 512);
  assert_eq!(window["db"].as_array().unwrap().len(), 512);
  // linear bins, lowest first, to the top of the band
  let hz = |i: usize| window["hz"][i].as_f64().unwrap();
  assert!((hz(0) - 21.5).abs() < 0.1, "{}", hz(0));
  assert!((hz(511) - 22_028.5).abs() < 0.1, "{}", hz(511));
  let (status, _) = app
    .call("GET", &format!("{}/windows/999", route("a.mp3")), None)
    .await;
  assert_eq!(status, 404);
}

#[tokio::test]
async fn a_report_from_an_older_version_lists_as_stale_keeps_its_judgment_and_is_replaced() {
  let app = app(TRUSTED, &[]).await;
  music_file(&app, "a.mp3");
  app.call("POST", &route("a.mp3"), None).await;
  settled(&app).await;
  let judgment = json!({ "verdict": "fake", "note": "sounds like 128k" });
  let judged = format!("{}/override", route("a.mp3"));
  assert_eq!(app.call("PUT", &judged, Some(judgment)).await.0, 204);
  // the report as an older version stored it, numbered as an older shape
  let stored = rusqlite::Connection::open(app.state.paths.data.join("analysis.db")).unwrap();
  stored
    .execute("UPDATE reports SET format = format - 1", [])
    .unwrap();

  let (status, listed) = app
    .call("GET", "/api/v0/analysis?offset=0&limit=500", None)
    .await;
  assert_eq!(status, 200, "{listed}");
  let entry = &listed["items"][0];
  assert_eq!(entry["stale"], true);
  assert_eq!(entry["relativePath"], "a.mp3");
  assert_eq!(entry["override"]["note"], "sounds like 128k");
  let (status, report) = app.call("GET", &route("a.mp3"), None).await;
  assert_eq!(status, 200, "{report}");
  assert_eq!(report["stale"], true);
  assert_eq!(report["override"]["verdict"], "fake");
  assert_eq!(report["spectrogram"], Value::Null);
  let pictures = format!("{}/spectrogram", route("a.mp3"));
  assert_eq!(app.send(request("GET", &pictures, None)).await.status, 404);

  // analyzing again needs no force: a stale report is no reading of the file
  let (status, created) = app.call("POST", &route("a.mp3"), None).await;
  assert_eq!(status, 202, "{created}");
  settled(&app).await;
  let (_, report) = app.call("GET", &route("a.mp3"), None).await;
  assert_eq!(report["stale"], false);
  assert!(report["spectrogram"]["durationSeconds"].is_number());
  assert_eq!(
    report["override"]["note"], "sounds like 128k",
    "the judgment stays"
  );
}

#[tokio::test]
async fn a_batch_is_one_job_whose_files_are_analyzed_in_turn_and_kept_by_name() {
  let app = app(&format!("{TRUSTED}{ONE_WORKER}"), &[]).await;
  let names: Vec<String> = (0..6).map(|n| format!("batch/{n:02}.mp3")).collect();
  for name in &names {
    music_file(&app, name);
  }
  let mut ends = job_ends(&app);
  let file = |path: &str| json!({ "kind": "file", "root": "downloads", "path": path });
  let files: Vec<Value> = [file("../escape.mp3"), file("batch/missing.mp3")]
    .into_iter()
    .chain(names.iter().map(|name| file(name)))
    .chain([file(&names[0])])
    .collect();
  let (status, answer) = app
    .call(
      "POST",
      "/api/v0/analysis/batch",
      Some(json!({ "files": files })),
    )
    .await;
  assert_eq!(status, 202, "{answer}");
  assert_eq!(answer["queued"], 6, "{answer}");
  assert_eq!(
    answer["current"], 1,
    "a file named twice is queued once: {answer}"
  );
  let refused: Vec<u64> = answer["refused"]
    .as_array()
    .unwrap()
    .iter()
    .map(|refusal| refusal["index"].as_u64().unwrap())
    .collect();
  assert_eq!(refused, [0, 1], "{answer}");
  let job = answer["jobId"].as_str().unwrap().to_string();

  ended(&mut ends, &job).await;
  for name in &names {
    let (status, report) = app.call("GET", &route(name), None).await;
    assert_eq!(status, 200, "{name} was not analyzed: {report}");
  }
  let (_, detail) = app.call("GET", &format!("/api/v0/jobs/{job}"), None).await;
  assert_eq!(detail["job"]["name"], "Analyze batch", "{detail}");
  assert_eq!(detail["job"]["ending"], "succeeded", "{detail}");
  assert_eq!(detail["job"]["counts"]["succeeded"], 6, "{detail}");
  let parts: Vec<&str> = detail["parts"]
    .as_array()
    .unwrap()
    .iter()
    .map(|part| part["name"].as_str().unwrap())
    .collect();
  assert_eq!(
    parts,
    ["00.mp3", "01.mp3", "02.mp3", "03.mp3", "04.mp3", "05.mp3"]
  );
}

#[tokio::test]
async fn clearing_the_queue_cancels_the_waiting_files_and_the_running_one_goes_on() {
  let app = app(&format!("{TRUSTED}{ONE_WORKER}"), &[]).await;
  let names: Vec<String> = (0..20).map(|n| format!("batch/{n:02}.mp3")).collect();
  for name in &names {
    music_file(&app, name);
  }
  let files: Vec<Value> = names
    .iter()
    .map(|path| json!({ "kind": "file", "root": "downloads", "path": path }))
    .collect();
  let mut ends = job_ends(&app);
  let (status, answer) = app
    .call(
      "POST",
      "/api/v0/analysis/batch",
      Some(json!({ "files": files })),
    )
    .await;
  assert_eq!(status, 202, "{answer}");
  let (status, _) = app.call("DELETE", "/api/v0/analysis/queue", None).await;
  assert_eq!(status, 204);
  let (_, queue) = app.call("GET", "/api/v0/analysis/queue", None).await;
  assert_eq!(queue["backlog"], 0, "{queue}");
  let entries = queue["entries"].as_array().unwrap();
  assert!(
    entries.iter().all(|entry| entry["state"] == "running"),
    "only the running analysis goes on: {queue}"
  );
  let job = answer["jobId"].as_str().unwrap();
  ended(&mut ends, job).await;
  let (status, _) = app.call("GET", &route(names.last().unwrap()), None).await;
  assert_eq!(status, 404, "a waiting file was not analyzed");
  let (_, detail) = app.call("GET", &format!("/api/v0/jobs/{job}"), None).await;
  let counts = &detail["job"]["counts"];
  assert_eq!(detail["job"]["state"], "ended", "{detail}");
  assert_eq!(
    counts["canceled"].as_u64().unwrap() + counts["succeeded"].as_u64().unwrap(),
    20,
    "{detail}"
  );
}
