//! The HTTP client for the calls the daemon makes itself: to OpenID Connect providers, to the
//! release feed, to Grafana Loki and for the country database.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;

/// An error with the errors that caused it, joined by `: `: reqwest's own message leaves out
/// why a call failed, such as the DNS or TLS error under it.
pub fn error_chain(error: &dyn std::error::Error) -> String {
  let mut text = error.to_string();
  let mut source = error.source();
  while let Some(cause) = source {
    text.push_str(": ");
    text.push_str(&cause.to_string());
    source = cause.source();
  }
  text
}

/// How long an outbound call may take.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// How long the download of a file may take.
pub const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);

/// An HTTP client that trusts the certificate authorities built in, the system's and the one in
/// `ca`, does not follow redirects, and gives up after [`TIMEOUT`].
pub async fn client(ca: Option<&Path>) -> Result<reqwest::Client, String> {
  builder(ca)
    .await?
    .redirect(reqwest::redirect::Policy::none())
    .timeout(TIMEOUT)
    .build()
    .map_err(|e| e.to_string())
}

/// An HTTP client for files, which trusts the certificate authorities built in and the system's.
/// It follows up to ten redirects, as file hosts answer with them, and gives up on a server that
/// sends nothing for [`TIMEOUT`] and on a download that takes [`DOWNLOAD_TIMEOUT`].
pub async fn download_client() -> Result<reqwest::Client, String> {
  builder(None)
    .await?
    .redirect(reqwest::redirect::Policy::limited(10))
    .connect_timeout(TIMEOUT)
    .read_timeout(TIMEOUT)
    .timeout(DOWNLOAD_TIMEOUT)
    .build()
    .map_err(|e| e.to_string())
}

/// A client that trusts the certificate authorities built in, the system's and the one in `ca`.
async fn builder(ca: Option<&Path>) -> Result<reqwest::ClientBuilder, String> {
  let ca = ca.map(Path::to_path_buf);
  // the authorities are read from disk
  let roots = tokio::task::spawn_blocking(move || roots(ca))
    .await
    .map_err(|e| e.to_string())??;
  let tls = reseek_tls::client_config(roots).map_err(|e| e.to_string())?;
  Ok(reqwest::Client::builder().tls_backend_preconfigured(tls))
}

/// The certificate authorities built in, the system's and the one in `ca`.
fn roots(ca: Option<PathBuf>) -> Result<rustls::RootCertStore, String> {
  let mut roots = reseek_tls::roots();
  if let Some(path) = ca {
    let certificates = CertificateDer::pem_file_iter(&path)
      .and_then(|certificates| certificates.collect::<Result<Vec<_>, _>>())
      .map_err(|e| format!("{}: {e}", path.display()))?;
    for certificate in certificates {
      roots
        .add(certificate)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    }
  }
  Ok(roots)
}
