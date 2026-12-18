//! The Microsoft accounts the game signs in with, kept in the OS credential
//! store the game reads too.

use pomme_auth::{AuthAccount, KeyringStore};

pub fn all() -> Vec<AuthAccount> {
    pomme_auth::get_all_accounts(&KeyringStore)
}

pub fn remove(uuid: &str) {
    pomme_auth::remove_account(&KeyringStore, uuid);
}

/// Eternal: with the install's timeouts (see `game::http`), so a stalled
/// sign-in or token refresh can't hang Play.
/// Eternal: an error rather than a panic where it can't be built (a
/// system without a certificate store for TLS).
pub fn http() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("eternal-client")
        .connect_timeout(std::time::Duration::from_secs(15))
        .read_timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Couldn't set up HTTPS: {e}"))
}

/// `uuid`'s account with a live token, refreshed when it expired.
pub async fn fresh(uuid: String) -> Option<AuthAccount> {
    pomme_auth::try_restore_or_refresh(&http().ok()?, &KeyringStore, &uuid).await
}

/// Signs a new account in with a device code: `on_code` gets the code and
/// the page to enter it on.
pub async fn sign_in(on_code: impl FnOnce(String, String)) -> Result<AuthAccount, String> {
    pomme_auth::device_code_sign_in(&http()?, &KeyringStore, |code| {
        on_code(code.user_code.clone(), code.verification_uri.clone())
    })
    .await
}
