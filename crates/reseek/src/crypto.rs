//! Random secrets, their Base62 text form, and self-signed TLS certificates.

use std::net::IpAddr;

use rcgen::{
  CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, KeyPair, KeyUsagePurpose,
  PKCS_RSA_SHA256, SanType,
};

pub use reseek_core::crypto::{base62, random_bytes};

/// How long a generated certificate is valid, the longest browsers accept.
const CERTIFICATE_DAYS: i64 = 825;

/// A new self-signed certificate and its private key, both DER.
pub struct SelfSigned {
  /// the certificate
  pub certificate: Vec<u8>,
  /// its PKCS#8 private key
  pub key: Vec<u8>,
}

/// Makes a self-signed certificate for `CN=reseek`, valid for `localhost`, the loopback
/// addresses and `addresses`, with an RSA 2048 key.
pub fn self_signed(addresses: &[IpAddr]) -> Result<SelfSigned, rcgen::Error> {
  let key = KeyPair::generate_for(&PKCS_RSA_SHA256)?;
  let mut params = CertificateParams::default();
  let mut name = DistinguishedName::new();
  name.push(DnType::CommonName, "reseek");
  params.distinguished_name = name;
  let mut names = vec![SanType::DnsName("localhost".try_into()?)];
  let loopback: [IpAddr; 2] = [
    std::net::Ipv4Addr::LOCALHOST.into(),
    std::net::Ipv6Addr::LOCALHOST.into(),
  ];
  for ip in loopback.iter().chain(addresses) {
    if !ip.is_unspecified() && !names.contains(&SanType::IpAddress(*ip)) {
      names.push(SanType::IpAddress(*ip));
    }
  }
  params.subject_alt_names = names;
  params.key_usages = vec![
    KeyUsagePurpose::DigitalSignature,
    KeyUsagePurpose::KeyEncipherment,
  ];
  params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
  let now = time::OffsetDateTime::now_utc();
  params.not_before = now - time::Duration::days(1);
  params.not_after = now + time::Duration::days(CERTIFICATE_DAYS);
  let certificate = params.self_signed(&key)?;
  Ok(SelfSigned {
    certificate: certificate.der().to_vec(),
    key: key.serialize_der(),
  })
}

/// `certificate` with its key as a PKCS#12 file protected by `password`.
pub fn pkcs12(
  certificate: &SelfSigned,
  password: &str,
) -> Result<Vec<u8>, p12_keystore::error::Error> {
  let key = p12_keystore::PrivateKey::from_der(&certificate.key)?;
  let cert = p12_keystore::Certificate::from_der(&certificate.certificate)?;
  let chain = p12_keystore::PrivateKeyChain::new(random_bytes(20), key, [cert]);
  let mut store = p12_keystore::KeyStore::new();
  store.add_entry(
    "reseek",
    p12_keystore::KeyStoreEntry::PrivateKeyChain(chain),
  );
  store.writer(password).write()
}
