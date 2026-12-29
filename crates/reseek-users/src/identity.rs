//! Whether a request in a group member's name comes from the member. A peer can give any name
//! when it connects, so the shares a member's groups see, the files only some groups may send
//! us, and the limits an upload request is held to and the slots and place it is told of, are
//! for a request from the address the server last reported for the name, which the client keeps
//! for up to a minute. A member behind another address, such as one on our own network, is
//! treated as everyone, and users behind one public address cannot be told apart. The groups of a
//! country are decided by the address a request comes from, whatever name it is in.

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use reseek_shares::lock;
use soulseek_client::ErrorKind;
use tracing::{debug, warn};

use super::Directory;
use super::groups::{self, Facts, Placement};

/// How often a request in one member's name from one other address is warned of.
const WARN_EVERY: Duration = Duration::from_secs(60);

/// When a request in each member's name from each other address was last warned of, so a
/// member asking from our own network does not hide an impersonator from the log.
#[derive(Default)]
pub struct Impersonations(Mutex<HashMap<(String, IpAddr), Instant>>);

impl Impersonations {
  /// Whether a request in `username`'s name from `from` is warned of now; the addresses not
  /// warned of within the last minute are forgotten.
  fn allow(&self, username: &str, from: IpAddr) -> bool {
    let now = Instant::now();
    let mut warned = lock(&self.0);
    warned.retain(|_, at| now.duration_since(*at) < WARN_EVERY);
    match warned.entry((username.to_string(), from)) {
      Entry::Occupied(_) => false,
      Entry::Vacant(entry) => {
        entry.insert(now);
        true
      }
    }
  }
}

/// The address that confirms a request in a member's name, given the address the server reports
/// for them and the one the request came from: the reported one, when the request came from it
/// or, with `from` unknown, its answer goes there; else the other address. An IPv4 address and
/// the same address mapped into IPv6 are one address.
fn confirmation(reported: IpAddr, from: Option<IpAddr>) -> Result<IpAddr, IpAddr> {
  let reported = reported.to_canonical();
  match from.map(|ip| ip.to_canonical()) {
    Some(from) if from != reported => Err(from),
    _ => Ok(reported),
  }
}

impl Directory {
  /// The groups whose shares a request in `username`'s name from `from` sees: theirs only when
  /// `from` is the address the server reports for them, else none.
  pub async fn sees_from(&self, username: &str, from: IpAddr) -> BTreeSet<String> {
    self
      .confirmed(username, Some(from))
      .await
      .map(|(sees, _)| sees)
      .unwrap_or_default()
  }

  /// The groups whose shares a search in `username`'s name sees, whose answer goes out on the
  /// message connection open from `open` or, with none open, on one to the address the server
  /// reports; with the only address the answer may go to when it holds more than everyone sees.
  pub async fn search_sees(
    &self,
    username: &str,
    open: Option<IpAddr>,
  ) -> (BTreeSet<String>, Option<IpAddr>) {
    match self.confirmed(username, open).await {
      Some((sees, at)) => (sees, Some(at)),
      None => (BTreeSet::new(), None),
    }
  }

  /// The groups whose shares `username` sees, with the address that confirms the name; `None`
  /// for a user in no such group, whose address the server does not report, or who asks from
  /// another.
  async fn confirmed(
    &self,
    username: &str,
    from: Option<IpAddr>,
  ) -> Option<(BTreeSet<String>, IpAddr)> {
    let standing = self.sees(username);
    if standing.is_empty() {
      return None;
    }
    let at = self.confirming_address(username, from).await?;
    Some((standing, at))
  }

  /// Whether a request in `username`'s name from `from` is decided by `placement`, theirs:
  /// always when only their country puts them in any group, as it does anyone at the address; else
  /// only from the address the server reports for them.
  pub(super) async fn counts_as(
    &self,
    username: &str,
    placement: &Placement,
    from: IpAddr,
  ) -> bool {
    !placement.goes_by_name() || self.confirms(username, from).await
  }

  /// The groups a request from `from` is decided by when it does not count as its user's: those
  /// of a user nothing is known of but the country of the address.
  pub(super) fn stranger(&self, from: IpAddr) -> Placement {
    let options = &self.config.current().values;
    let country = self.country_grouped_by(options, Some(from));
    let mut placement = groups::place(options, &Facts::default(), false, country.as_deref());
    placement.stranger = true;
    placement
  }

  /// Whether a request in `username`'s name from `from` comes from the address the server
  /// reports for them, so it is taken to come from them.
  pub async fn confirms(&self, username: &str, from: IpAddr) -> bool {
    self
      .confirming_address(username, Some(from))
      .await
      .is_some()
  }

  /// Whether `from` is the address the server reports for `username`, for a user in any group or
  /// none. A request from elsewhere is not warned of, as most users have nothing to impersonate.
  pub async fn is_at(&self, username: &str, from: IpAddr) -> bool {
    match self.reported_address(username).await {
      Some(reported) => confirmation(reported, Some(from)).is_ok(),
      None => false,
    }
  }

  /// The address the server reports for `username`, kept for their country's groups; `None` when
  /// it reports none.
  pub(super) async fn reported_address(&self, username: &str) -> Option<IpAddr> {
    // the client is attached before the network answers anyone
    let client = self.client.get()?;
    match client.users().address(username).await {
      Ok(endpoint) => {
        let address = endpoint.ip();
        self.address_reported(username, address).await;
        Some(address)
      }
      Err(e) if e.kind() == ErrorKind::UserOffline => {
        debug!(username, "no address; the server says the user is offline");
        None
      }
      Err(e) => {
        debug!(username, error = %e, "address of a user not found");
        None
      }
    }
  }

  /// The address that confirms a request in `username`'s name from `from`, the one the server
  /// reports for them; `None` when it reports none or the request came from another.
  async fn confirming_address(&self, username: &str, from: Option<IpAddr>) -> Option<IpAddr> {
    let reported = self.reported_address(username).await?;
    self.confirming(username, reported, from)
  }

  /// [`Directory::confirming_address`] given the address the server reports, `reported`.
  pub(super) fn confirming(
    &self,
    username: &str,
    reported: IpAddr,
    from: Option<IpAddr>,
  ) -> Option<IpAddr> {
    match confirmation(reported, from) {
      Ok(at) => Some(at),
      Err(from) => {
        if self.impersonations.allow(username, from) {
          warn!(
            username,
            %reported,
            %from,
            "a request in a group member's name came from another address than the server \
             reports; not taken as theirs"
          );
        }
        None
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_buddys_name_is_confirmed_only_from_the_address_the_server_reports() {
    let ip = |text: &str| -> IpAddr { text.parse().unwrap() };
    let reported = ip("203.0.113.5");
    assert_eq!(confirmation(reported, Some(reported)), Ok(reported));
    assert_eq!(
      confirmation(reported, Some(ip("::ffff:203.0.113.5"))),
      Ok(reported),
      "a dual-stack listener's mapped address"
    );
    assert_eq!(
      confirmation(reported, None),
      Ok(reported),
      "the answer goes there"
    );
    assert_eq!(
      confirmation(reported, Some(ip("192.168.1.20"))),
      Err(ip("192.168.1.20")),
      "a buddy on our own network is not confirmed either"
    );
  }

  #[test]
  fn an_address_is_warned_of_once_for_each_name() {
    let warned = Impersonations::default();
    let lan: IpAddr = "192.168.1.20".parse().unwrap();
    let elsewhere: IpAddr = "198.51.100.7".parse().unwrap();
    assert!(warned.allow("alice", lan));
    assert!(!warned.allow("alice", lan));
    assert!(
      warned.allow("alice", elsewhere),
      "another address is its own line"
    );
    assert!(warned.allow("bob", lan));
  }
}
