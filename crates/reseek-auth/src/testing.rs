//! What a test outside this crate reaches into: a secret without a database, and the turns of
//! the password checks.

use tokio::sync::OwnedSemaphorePermit;

use crate::local::Accounts;
use crate::secret::Secret;

/// The keys derived from `master`, for tests that need a secret without a database.
pub fn secret(master: &[u8]) -> Secret {
  Secret::from_master(master)
}

/// Takes every turn to check a password of `accounts`, so checks asked for wait until it is
/// dropped.
pub async fn hold_checks(accounts: &Accounts) -> OwnedSemaphorePermit {
  let all = u32::try_from(accounts.checks.available_permits()).expect("a few permits");
  accounts
    .checks
    .clone()
    .acquire_many_owned(all)
    .await
    .expect("the check semaphore is never closed")
}
