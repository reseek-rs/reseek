//! The country of an address, from the database `users.country_database` names: one downloaded
//! from a URL into the data directory, or a file read where it is. The whole database is held in
//! memory, so a lookup reads no disk. A database is checked whole before it answers, and one that
//! cannot be had leaves the one before it in place.

use std::io::{Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cascade::Watcher;
use chrono::{DateTime, Months, NaiveDate, Utc};
use flate2::read::MultiGzDecoder;
use maxminddb::{LookupResult, MaxMindDbError, Reader, WithinOptions, path};
use reqwest::{StatusCode, Url};
use reseek_config::{CountryDatabase, Options};
use reseek_core::{outbound, version};
use reseek_shares::lock;
use sha2::{Digest, Sha256};
use tracing::{debug, info, trace, warn};

/// The directory under the data directory that holds the downloaded database and nothing else.
const DIRECTORY: &str = "country";

/// How long after a failure the database is tried again.
const RETRY: Duration = Duration::from_secs(3600);

/// The largest database taken, packed or not, as it is held in memory. DB-IP Lite's is about 8 MB
/// unpacked.
const LARGEST: usize = 256 * 1024 * 1024;

/// How gzip data starts.
const GZIP: [u8; 3] = [0x1f, 0x8b, 0x08];

/// The country database.
pub struct Countries {
  config: Watcher<Options>,
  /// where a downloaded database is kept
  directory: PathBuf,
  http: reqwest::Client,
  loaded: Mutex<Option<Arc<Loaded>>>,
  /// how many databases were loaded
  loads: AtomicU64,
  /// the source that failed last and when, none once a source did not
  failed: Mutex<Option<(CountryDatabase, DateTime<Utc>)>>,
}

/// A database in memory.
struct Loaded {
  /// the option it was loaded for
  source: CountryDatabase,
  /// when it was downloaded, or read when it is a file
  refreshed_at: DateTime<Utc>,
  reader: Reader<Arc<[u8]>>,
}

impl Countries {
  /// The database the configuration names, read from disk: the file, or the last download when
  /// there is one. Nothing is downloaded, and a database that cannot be read is logged and gives
  /// no country. Fails when no HTTP client can be made.
  pub async fn open(config: Watcher<Options>, data: &Path) -> Result<Arc<Self>, String> {
    let countries = Arc::new(Self {
      config,
      directory: data.join(DIRECTORY),
      http: outbound::download_client().await?,
      loaded: Mutex::default(),
      loads: AtomicU64::new(0),
      failed: Mutex::default(),
    });
    match countries.source() {
      CountryDatabase::Off => {}
      CountryDatabase::Url(url) => {
        countries.load_download(url).await;
      }
      CountryDatabase::File(_) => {
        // the failure is logged and kept for the retry
        let _ = countries.refresh().await;
      }
    }
    Ok(countries)
  }

  /// The country of `address` as ISO 3166-1 alpha-2; none when the database does not say, and
  /// always while it is off or none is loaded yet.
  pub fn of(&self, address: IpAddr) -> Option<String> {
    if self.config.current().values.users.country_database == CountryDatabase::Off {
      return None;
    }
    let loaded = lock(&self.loaded).clone()?;
    country(&loaded.reader, address)
  }

  /// How many databases were loaded so far. What was worked out from [`Self::of`] at one count may
  /// not hold at the next.
  pub(crate) fn loads(&self) -> u64 {
    self.loads.load(Ordering::Acquire)
  }

  /// When the database the configuration names was last downloaded or read; none when it is not
  /// the one that answers, as after the option changed.
  pub fn refreshed_at(&self) -> Option<DateTime<Utc>> {
    let loaded = self.loaded_from(&self.source())?;
    Some(loaded.refreshed_at)
  }

  /// When the database the configuration names is to be tried again after it failed; none when it
  /// did not fail last.
  pub fn retry_at(&self) -> Option<DateTime<Utc>> {
    let source = self.source();
    lock(&self.failed)
      .as_ref()
      .filter(|(failed, _)| *failed == source)
      .map(|(_, at)| *at + RETRY)
  }

  /// Gets the database the configuration names again, a URL by downloading it, and has it answer
  /// from then on; gives what it is in words, none when it is off. A URL named since the last call
  /// is read from its last download when there is one, and [`Self::refreshed_at`] then says how old
  /// that is. A failure is logged and leaves the database before it, in memory and on disk.
  ///
  /// Callers run one call at a time, as the schedule does: two would write the same file.
  pub async fn refresh(&self) -> Result<Option<String>, String> {
    let source = self.source();
    if let CountryDatabase::Url(url) = &source
      && self.loaded_from(&source).is_none()
      && let Some(summary) = self.load_download(url.clone()).await
    {
      *lock(&self.failed) = None;
      return Ok(Some(summary));
    }
    let reader = match &source {
      CountryDatabase::Off => return Ok(None),
      CountryDatabase::File(path) => {
        let path = path.clone();
        blocking(move || opened(read(&path)?.into())).await
      }
      CountryDatabase::Url(url) => self.download(url, Utc::now().date_naive()).await,
    };
    match reader {
      Ok(reader) => {
        *lock(&self.failed) = None;
        Ok(Some(self.load(source, Utc::now(), reader)))
      }
      Err(e) => {
        warn!(
          from = place(&source),
          error = e,
          "country database not loaded; trying again in an hour"
        );
        *lock(&self.failed) = Some((source, Utc::now()));
        Err(e)
      }
    }
  }

  fn source(&self) -> CountryDatabase {
    self.config.current().values.users.country_database.clone()
  }

  /// The database in memory, none when it is not the one of `source`.
  fn loaded_from(&self, source: &CountryDatabase) -> Option<Arc<Loaded>> {
    lock(&self.loaded)
      .clone()
      .filter(|loaded| loaded.source == *source)
  }

  /// Has `reader` answer; gives what it is in words.
  fn load(
    &self,
    source: CountryDatabase,
    refreshed_at: DateTime<Utc>,
    reader: Reader<Arc<[u8]>>,
  ) -> String {
    let metadata = reader.metadata();
    let kind = metadata.database_type.clone();
    let built = i64::try_from(metadata.build_epoch)
      .ok()
      .and_then(|seconds| DateTime::from_timestamp(seconds, 0));
    let summary = match built {
      Some(built) => format!("{kind} of {}", built.date_naive()),
      None => kind,
    };
    info!(
      from = place(&source),
      database = summary,
      "country database loaded"
    );
    *lock(&self.loaded) = Some(Arc::new(Loaded {
      source,
      refreshed_at,
      reader,
    }));
    // after the database is in place, so whoever sees the count is answered from it
    self.loads.fetch_add(1, Ordering::Release);
    summary
  }

  /// Loads the last download of `url` and gives what it is in words, none when there is none that
  /// can be read.
  async fn load_download(&self, url: String) -> Option<String> {
    let file = self.kept(&url);
    let read = blocking(move || {
      let modified = match std::fs::metadata(&file).and_then(|metadata| metadata.modified()) {
        Ok(modified) => modified,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", file.display())),
      };
      Ok(Some((modified, opened(read(&file)?.into())?)))
    });
    match read.await {
      Ok(Some((modified, reader))) => {
        // a time in the future would put the next download off by as much
        let refreshed_at = DateTime::<Utc>::from(modified).min(Utc::now());
        Some(self.load(CountryDatabase::Url(url), refreshed_at, reader))
      }
      Ok(None) => None,
      Err(e) => {
        warn!(
          error = e,
          "downloaded country database not read; downloading it again"
        );
        None
      }
    }
  }

  /// The file a download of `url` is kept in: each URL has its own, so one the option no longer
  /// names is not taken for the one it does.
  fn kept(&self, url: &str) -> PathBuf {
    let digest = Sha256::digest(url);
    let name: String = digest[..8]
      .iter()
      .map(|byte| format!("{byte:02x}"))
      .collect();
    self.directory.join(format!("{name}.mmdb"))
  }

  /// Downloads the database at `url` as of `today` and keeps it. Early in a month its database
  /// may not be out, and then the one of the month before is taken.
  async fn download(&self, url: &str, today: NaiveDate) -> Result<Reader<Arc<[u8]>>, String> {
    let current = filled(url, today);
    let previous = filled(url, today - Months::new(1));
    let packed = match self.fetch(&current).await? {
      Some(packed) => packed,
      None if previous != current => {
        debug!("no country database for this month yet; downloading the one before it");
        self.fetch(&previous).await?.ok_or_else(not_there)?
      }
      None => return Err(not_there()),
    };
    let file = self.kept(url);
    blocking(move || {
      let database: Arc<[u8]> = unpacked(packed)?.into();
      let reader = opened(database.clone())?;
      keep(&file, &database).map_err(|e| format!("{}: {e}", file.display()))?;
      Ok(reader)
    })
    .await
  }

  /// The file at `url`, none when the server has none there. The errors leave out the URL, which
  /// may hold a key.
  async fn fetch(&self, url: &str) -> Result<Option<Vec<u8>>, String> {
    let failed = |e: reqwest::Error| outbound::error_chain(&e.without_url());
    let mut response = self
      .http
      .get(url)
      .header("User-Agent", version::user_agent(&version::info().full))
      .send()
      .await
      .map_err(failed)?;
    let status = response.status();
    if status == StatusCode::NOT_FOUND {
      return Ok(None);
    }
    if !status.is_success() {
      return Err(format!("the server answered {status}"));
    }
    let mut file = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
      if file.len() + chunk.len() > LARGEST {
        return Err(too_large());
      }
      file.extend_from_slice(&chunk);
    }
    Ok(Some(file))
  }
}

/// Runs `work` where it may block.
async fn blocking<T: Send + 'static>(
  work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
  tokio::task::spawn_blocking(work)
    .await
    .map_err(|e| e.to_string())?
}

/// `url` with its variables replaced for the month of `date`.
fn filled(url: &str, date: NaiveDate) -> String {
  url
    .replace("{{year}}", &date.format("%Y").to_string())
    .replace("{{month}}", &date.format("%m").to_string())
}

/// Where `source` is, as the log names it: of a URL only the host, as the rest may hold a key.
fn place(source: &CountryDatabase) -> String {
  match source {
    CountryDatabase::Off => String::new(),
    CountryDatabase::File(path) => path.display().to_string(),
    CountryDatabase::Url(url) => Url::parse(url)
      .ok()
      .and_then(|url| url.host_str().map(str::to_string))
      .unwrap_or_default(),
  }
}

fn not_there() -> String {
  "the server has no file at this URL".to_string()
}

fn too_large() -> String {
  format!("larger than {} MiB", LARGEST / (1024 * 1024))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
  std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// `file`, unpacked when it is gzip.
fn unpacked(file: Vec<u8>) -> Result<Vec<u8>, String> {
  if !file.starts_with(&GZIP) {
    return Ok(file);
  }
  let mut database = Vec::new();
  MultiGzDecoder::new(file.as_slice())
    .take(LARGEST as u64 + 1)
    .read_to_end(&mut database)
    .map_err(|e| format!("not unpacked: {e}"))?;
  if database.len() > LARGEST {
    return Err(too_large());
  }
  Ok(database)
}

/// A reader of `database`, once every record of it is checked and one names a country.
fn opened(database: Arc<[u8]>) -> Result<Reader<Arc<[u8]>>, String> {
  let reader = Reader::from_source(database).map_err(|e| e.to_string())?;
  reader.verify().map_err(|e| e.to_string())?;
  let names_one = reader
    .networks(WithinOptions::default())
    .map_err(|e| e.to_string())?
    .any(|network| matches!(network.and_then(|network| code(&network)), Ok(Some(_))));
  if !names_one {
    return Err(format!(
      "{} names no countries",
      reader.metadata().database_type
    ));
  }
  Ok(reader)
}

/// The country `reader` gives `address`.
fn country(reader: &Reader<Arc<[u8]>>, address: IpAddr) -> Option<String> {
  // an IPv4 address mapped into IPv6 is not in every database
  match reader
    .lookup(address.to_canonical())
    .and_then(|found| code(&found))
  {
    Ok(code) => code.map(str::to_string),
    // such as an IPv6 address in a database of IPv4 ones
    Err(e) => {
      trace!(%address, error = %e, "country not looked up");
      None
    }
  }
}

/// The country code `found` holds. `ZZ` is how DB-IP writes an unknown country.
fn code<'a>(found: &LookupResult<'a, Arc<[u8]>>) -> Result<Option<&'a str>, MaxMindDbError> {
  let code: Option<&str> = found.decode_path(&path!["country", "iso_code"])?;
  Ok(code.filter(|code| {
    code.len() == 2 && code.bytes().all(|byte| byte.is_ascii_uppercase()) && *code != "ZZ"
  }))
}

/// Writes `database` to `file` through a file beside it that replaces it whole, and removes the
/// downloads of other URLs.
fn keep(file: &Path, database: &[u8]) -> std::io::Result<()> {
  let directory = file
    .parent()
    .expect("the file is in the directory of downloads");
  std::fs::create_dir_all(directory)?;
  let part = file.with_extension("mmdb.part");
  let mut writing = std::fs::File::create(&part)?;
  writing.write_all(database)?;
  writing.sync_all()?;
  drop(writing);
  std::fs::rename(&part, file)?;
  if let Err(e) = remove_others(directory, file) {
    debug!(path = %directory.display(), error = %e, "old country databases not removed");
  }
  Ok(())
}

/// Removes every file of `directory` but `kept`.
fn remove_others(directory: &Path, kept: &Path) -> std::io::Result<()> {
  for entry in std::fs::read_dir(directory)? {
    let other = entry?.path();
    if other != kept {
      std::fs::remove_file(other)?;
    }
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use flate2::Compression;
  use flate2::write::GzEncoder;
  use reseek_config::testing::{TempConfig, temp_config};
  use tokio::io::{AsyncReadExt, AsyncWriteExt};

  use super::*;
  use crate::testing::country::database;

  /// Answers each request on loopback with the next of `answers`, a status and a body that may be
  /// shorter than the length it is sent with, and gives the paths asked for.
  async fn host(answers: Vec<(&str, usize, Vec<u8>)>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let answers: Vec<_> = answers
      .into_iter()
      .map(|(status, length, body)| {
        let head =
          format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
        [head.into_bytes(), body].concat()
      })
      .collect();
    tokio::spawn({
      let asked = asked.clone();
      async move {
        for answer in answers {
          let (mut stream, _) = listener.accept().await.unwrap();
          let mut request = Vec::new();
          while !request.ends_with(b"\r\n\r\n") {
            request.push(stream.read_u8().await.unwrap());
          }
          let request = String::from_utf8(request).unwrap();
          lock(&asked).push(request.split(' ').nth(1).unwrap().to_string());
          stream.write_all(&answer).await.unwrap();
        }
      }
    });
    (url, asked)
  }

  fn whole(status: &str, body: Vec<u8>) -> (&str, usize, Vec<u8>) {
    (status, body.len(), body)
  }

  fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
  }

  fn configured(source: &str) -> TempConfig {
    temp_config(&toml(source))
  }

  fn toml(source: &str) -> String {
    format!("[users]\ncountry_database = '{source}'\n")
  }

  async fn configure(temp: &TempConfig, source: &str) {
    std::fs::write(temp.dir.path().join("config.toml"), toml(source)).unwrap();
    temp.config.reload().await.unwrap();
  }

  async fn open(temp: &TempConfig) -> Arc<Countries> {
    Countries::open(temp.config.clone(), &temp.paths.data)
      .await
      .unwrap()
  }

  fn of(countries: &Countries, address: &str) -> Option<String> {
    countries.of(address.parse().unwrap())
  }

  const ADDRESS: &str = "192.0.2.7";

  #[tokio::test]
  async fn a_file_gives_the_country_of_an_address_until_the_option_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("country.mmdb");
    let networks = [
      ("192.0.2.0/24", "SE"),
      ("198.51.100.0/25", "ZZ"),
      ("2001:db8::/32", "NZ"),
    ];
    std::fs::write(&file, database(&networks)).unwrap();
    let temp = configured(file.to_str().unwrap());
    let countries = open(&temp).await;
    for (address, expected) in [
      ("192.0.2.7", Some("SE")),
      ("::ffff:192.0.2.7", Some("SE")),
      ("192.0.3.1", None),
      ("198.51.100.1", None),
      ("2001:db8::1", Some("NZ")),
      ("::1", None),
    ] {
      assert_eq!(of(&countries, address).as_deref(), expected, "{address}");
    }
    configure(&temp, "off").await;
    assert_eq!(of(&countries, ADDRESS), None);
    assert_eq!(countries.refresh().await, Ok(None));
    assert_eq!(countries.refreshed_at(), None);
  }

  #[tokio::test]
  async fn a_download_is_kept_and_a_bad_one_leaves_it() {
    let good = database(&[("192.0.2.0/24", "SE")]);
    let newer = database(&[("192.0.2.0/24", "NO")]);
    let packed = gzip(&newer);
    let bad = [
      ("503 Service Unavailable", 0, Vec::new()),
      whole("404 Not Found", Vec::new()),
      // the connection closes before the whole file is sent
      ("200 OK", newer.len(), newer[..newer.len() / 2].to_vec()),
      // a file cut short on the server
      whole("200 OK", newer[..newer.len() - 40].to_vec()),
      whole("200 OK", packed[..packed.len() - 4].to_vec()),
      whole("200 OK", b"<html>sign in</html>".to_vec()),
      whole("200 OK", database(&[("192.0.2.0/24", "ZZ")])),
    ];
    let failures = bad.len();
    let answers = [whole("200 OK", gzip(&good))]
      .into_iter()
      .chain(bad)
      .chain([whole("200 OK", newer)])
      .collect();
    let (url, _) = host(answers).await;
    let temp = configured(&format!("{url}/country.mmdb.gz"));

    let countries = open(&temp).await;
    assert_eq!(of(&countries, ADDRESS), None);
    assert_eq!(
      (countries.refreshed_at(), countries.retry_at()),
      (None, None)
    );
    assert_eq!(
      countries.refresh().await,
      Ok(Some("Test-Country of 2026-12-01".to_string()))
    );
    assert_eq!(of(&countries, ADDRESS).as_deref(), Some("SE"));
    let refreshed = countries.refreshed_at().unwrap();

    for failure in 0..failures {
      let error = countries.refresh().await.unwrap_err();
      assert!(!error.contains(&url), "{error}");
      assert!(countries.retry_at().is_some(), "{failure}: {error}");
      assert_eq!(countries.refreshed_at(), Some(refreshed));
      assert_eq!(of(&countries, ADDRESS).as_deref(), Some("SE"), "{failure}");
      let restarted = open(&temp).await;
      assert_eq!(of(&restarted, ADDRESS).as_deref(), Some("SE"), "{failure}");
      assert!(restarted.refreshed_at().is_some());
    }

    countries.refresh().await.unwrap();
    assert_eq!(countries.retry_at(), None);
    assert_eq!(of(&countries, ADDRESS).as_deref(), Some("NO"));
    let restarted = open(&temp).await;
    assert_eq!(of(&restarted, ADDRESS).as_deref(), Some("NO"));
  }

  #[tokio::test]
  async fn a_database_of_another_source_answers_until_the_one_named_is_there() {
    let (url, _) = host(vec![
      whole("200 OK", database(&[("192.0.2.0/24", "SE")])),
      whole("404 Not Found", Vec::new()),
      whole("200 OK", database(&[("192.0.2.0/24", "NO")])),
    ])
    .await;
    let temp = configured(&format!("{url}/one"));
    let countries = open(&temp).await;
    countries.refresh().await.unwrap();

    configure(&temp, &format!("{url}/two")).await;
    assert_eq!(countries.refreshed_at(), None, "the new one is due");
    countries.refresh().await.unwrap_err();
    assert_eq!(of(&countries, ADDRESS).as_deref(), Some("SE"));
    countries.refresh().await.unwrap();
    assert_eq!(of(&countries, ADDRESS).as_deref(), Some("NO"));
    let kept = std::fs::read_dir(temp.paths.data.join(DIRECTORY)).unwrap();
    assert_eq!(kept.count(), 1, "the download of the first URL is gone");
  }

  #[tokio::test]
  async fn a_url_named_again_answers_from_its_last_download() {
    let (url, asked) = host(vec![
      whole("200 OK", database(&[("192.0.2.0/24", "SE")])),
      whole("200 OK", database(&[("192.0.2.0/24", "NO")])),
    ])
    .await;
    let url = format!("{url}/country.mmdb");
    let temp = configured(&url);
    open(&temp).await.refresh().await.unwrap();
    let kept = std::fs::read_dir(temp.paths.data.join(DIRECTORY))
      .unwrap()
      .next()
      .unwrap()
      .unwrap()
      .path();
    let downloaded = std::time::SystemTime::now() - Duration::from_hours(24 * 40);
    std::fs::File::options()
      .write(true)
      .open(kept)
      .unwrap()
      .set_modified(downloaded)
      .unwrap();

    configure(&temp, "off").await;
    let countries = open(&temp).await;
    configure(&temp, &url).await;
    countries.refresh().await.unwrap();
    assert_eq!(of(&countries, ADDRESS).as_deref(), Some("SE"));
    assert_eq!(countries.refreshed_at(), Some(downloaded.into()));
    assert_eq!(lock(&asked).len(), 1, "nothing is downloaded");

    countries.refresh().await.unwrap();
    assert_eq!(of(&countries, ADDRESS).as_deref(), Some("NO"));
  }

  #[tokio::test]
  async fn the_month_before_is_downloaded_until_this_month_is_out() {
    let (url, asked) = host(vec![
      whole("404 Not Found", Vec::new()),
      whole("200 OK", database(&[("192.0.2.0/24", "SE")])),
    ])
    .await;
    let temp = configured("off");
    let countries = open(&temp).await;
    let new_year = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
    countries
      .download(&format!("{url}/{{{{year}}}}-{{{{month}}}}"), new_year)
      .await
      .unwrap();
    assert_eq!(*lock(&asked), ["/2027-01", "/2026-12"]);
  }
}
