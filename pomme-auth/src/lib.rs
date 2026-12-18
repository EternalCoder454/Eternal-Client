//! Microsoft account sign-in for Minecraft: the browser or device-code
//! sign-in's token is exchanged through Xbox Live for a Minecraft access
//! token, and the account and its refresh token are kept in a
//! [`SecretStore`].
//!
//! Every call takes the HTTP client to use, so the client can pass one that
//! trusts Android's CA store.

mod browser;
mod device_code;
mod store;

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

pub use browser::browser_sign_in;
pub use device_code::{DeviceCode, device_code_sign_in};
use serde::{Deserialize, Serialize};
#[cfg(feature = "keyring")]
pub use store::KeyringStore;
pub use store::{FileStore, SecretStore};

const CLIENT_ID: &str = "b2dd2c0f-8a09-4549-9d76-ab43b8572695";
const SCOPE: &str = "XboxLive.signin offline_access";
const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";

const ACCOUNTS_KEY: &str = "minecraft-accounts";
const REFRESH_KEY: &str = "minecraft-refresh-tokens";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AuthAccount {
    pub username: String,
    pub uuid: String,
    pub access_token: String,
    pub expires_at: u64,
}

/// Why a sign-in failed: the message to show, and a stable `code` the
/// website's sign-in page keys its own wording on (any failure without a
/// specific one is `failed`).
pub(crate) struct AuthError {
    code: &'static str,
    message: String,
}

impl AuthError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl From<String> for AuthError {
    fn from(message: String) -> Self {
        Self::new("failed", message)
    }
}

impl From<&str> for AuthError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

impl From<AuthError> for String {
    fn from(e: AuthError) -> Self {
        e.message
    }
}

/// Microsoft's OAuth error reply.
#[derive(Deserialize)]
struct TokenError {
    error: String,
    error_description: Option<String>,
}

impl TokenError {
    fn reason(self) -> String {
        self.error_description.unwrap_or(self.error)
    }
}

#[derive(Deserialize)]
struct MsaTokenResponse {
    access_token: String,
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct XblResponse {
    #[serde(rename = "Token")]
    token: String,
    #[serde(rename = "DisplayClaims")]
    display_claims: XblDisplayClaims,
}

#[derive(Deserialize)]
struct XblDisplayClaims {
    xui: Vec<XblXui>,
}

#[derive(Deserialize)]
struct XblXui {
    uhs: String,
}

#[derive(Deserialize)]
struct McAuthResponse {
    access_token: String,
}

#[derive(Deserialize)]
struct McProfileResponse {
    id: String,
    name: String,
}

/// Error message including the source chain (`reqwest` hides the detail there).
/// Eternal: a sign-in step's response, refused with a message a player can
/// act on where it isn't a JSON success: a rate limit (many sign-ins from
/// one school or office address), a Wi-Fi login page answering instead, or
/// another error status. These read as "parse failed: missing field".
async fn checked(
    step: &str,
    sent: Result<reqwest::Response, reqwest::Error>,
) -> Result<reqwest::Response, String> {
    let response = sent.map_err(|e| send_failed(step, e))?;
    let status = response.status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(format!(
            "{step}: Microsoft is getting too many sign-ins from this network; wait a few minutes and try again"
        ));
    }
    let json = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_none_or(|v| v.contains("json"));
    if !json {
        return Err(format!(
            "{step}: got a web page instead of an answer (is this network asking you to log in?)"
        ));
    }
    if !status.is_success() {
        return Err(format!("{step} failed: HTTP {status}"));
    }
    Ok(response)
}

/// Eternal: a request that didn't get through; a certificate "not valid
/// yet" or "expired" there almost always means the computer's clock is off.
fn send_failed(step: &str, e: reqwest::Error) -> String {
    let chain = crate::error_chain(e);
    if chain.contains("NotValidYet") || chain.contains("Expired") {
        format!("{step} failed: {chain}. Check that your computer's date and time are right")
    } else {
        format!("{step} failed: {chain}")
    }
}

pub fn error_chain(e: impl std::error::Error) -> String {
    let mut msg = e.to_string();
    let mut source = e.source();
    while let Some(s) = source {
        let text = s.to_string();
        if !msg.contains(&text) {
            msg.push_str(": ");
            msg.push_str(&text);
        }
        source = s.source();
    }
    msg
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn read_json<T: serde::de::DeserializeOwned + Default>(store: &dyn SecretStore, key: &str) -> T {
    store
        .read(key)
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

fn write_json(store: &dyn SecretStore, key: &str, value: &impl Serialize) {
    if let Ok(json) = serde_json::to_string(value) {
        store.write(key, &json);
    }
}

pub fn get_all_accounts(store: &dyn SecretStore) -> Vec<AuthAccount> {
    read_json(store, ACCOUNTS_KEY)
}

fn refresh_tokens(store: &dyn SecretStore) -> HashMap<String, String> {
    read_json(store, REFRESH_KEY)
}

/// The stored account, while its access token is still valid.
pub fn try_restore(store: &dyn SecretStore, uuid: &str) -> Option<AuthAccount> {
    get_all_accounts(store)
        .into_iter()
        .find(|a| a.uuid == uuid && a.expires_at > unix_now())
}

/// A fresh token for `uuid`. Eternal: when Microsoft can't be reached
/// (offline, a timeout, its servers failing, a captive portal's page), the
/// stored account comes back as it is, as the vanilla launcher's offline
/// mode plays with the cached profile: singleplayer works, and a server
/// refuses the stale session itself. Only a refusal (a revoked or expired
/// sign-in) gives `None`, for the player to sign in again.
pub async fn try_refresh(
    http: &reqwest::Client,
    store: &dyn SecretStore,
    uuid: &str,
) -> Option<AuthAccount> {
    let refresh_token = refresh_tokens(store).remove(uuid)?;
    match post_refresh(http, TOKEN_URL, &refresh_token).await {
        Ok(msa) => finish_msa_exchange(http, store, &msa).await.ok(),
        Err(Refresh::Unreachable(why)) => {
            let stored = get_all_accounts(store)
                .into_iter()
                .find(|a| a.uuid == uuid)?;
            tracing::warn!("Couldn't refresh the sign-in ({why}); playing offline with it");
            Some(stored)
        }
        Err(Refresh::Refused(why)) => {
            tracing::warn!("The sign-in was refused: {why}");
            None
        }
    }
}

/// Eternal: why a token refresh failed.
#[derive(Debug, PartialEq)]
enum Refresh {
    /// No answer from Microsoft, or none that is theirs.
    Unreachable(String),
    /// Microsoft answered no.
    Refused(String),
}

/// Exchanges `refresh_token` at `url` for a new Microsoft token.
async fn post_refresh(
    http: &reqwest::Client,
    url: &str,
    refresh_token: &str,
) -> Result<MsaTokenResponse, Refresh> {
    let response = http
        .post(url)
        .form(&[
            ("client_id", CLIENT_ID),
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
            ("scope", SCOPE),
        ])
        .send()
        .await
        .map_err(|e| Refresh::Unreachable(crate::error_chain(e)))?;
    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|e| Refresh::Unreachable(crate::error_chain(e)))?;
    if status.is_server_error() {
        return Err(Refresh::Unreachable(format!("HTTP {status}")));
    }
    if status.is_client_error() {
        return Err(Refresh::Refused(format!("HTTP {status}: {body}")));
    }
    // A 200 that isn't Microsoft's JSON is a portal or proxy in between.
    serde_json::from_str(&body).map_err(|e| Refresh::Unreachable(format!("not a token: {e}")))
}

pub async fn try_restore_or_refresh(
    http: &reqwest::Client,
    store: &dyn SecretStore,
    uuid: &str,
) -> Option<AuthAccount> {
    match try_restore(store, uuid) {
        Some(account) => Some(account),
        None => try_refresh(http, store, uuid).await,
    }
}

pub fn remove_account(store: &dyn SecretStore, uuid: &str) {
    let mut accounts = get_all_accounts(store);
    accounts.retain(|a| a.uuid != uuid);
    write_json(store, ACCOUNTS_KEY, &accounts);
    let mut tokens = refresh_tokens(store);
    tokens.remove(uuid);
    write_json(store, REFRESH_KEY, &tokens);
}

fn save_account(store: &dyn SecretStore, account: &AuthAccount, refresh_token: Option<&str>) {
    let mut accounts = get_all_accounts(store);
    accounts.retain(|a| a.uuid != account.uuid);
    accounts.push(account.clone());
    write_json(store, ACCOUNTS_KEY, &accounts);
    if let Some(token) = refresh_token {
        let mut tokens = refresh_tokens(store);
        tokens.insert(account.uuid.clone(), token.to_owned());
        write_json(store, REFRESH_KEY, &tokens);
    }
}

/// Exchanges a fresh Microsoft token for a Minecraft account and stores it.
async fn finish_msa_exchange(
    http: &reqwest::Client,
    store: &dyn SecretStore,
    msa: &MsaTokenResponse,
) -> Result<AuthAccount, AuthError> {
    let account = exchange_msa_to_minecraft(http, &msa.access_token).await?;
    save_account(store, &account, msa.refresh_token.as_deref());
    Ok(account)
}

async fn exchange_msa_to_minecraft(
    http: &reqwest::Client,
    msa_token: &str,
) -> Result<AuthAccount, AuthError> {
    let xbl = http
        .post("https://user.auth.xboxlive.com/user/authenticate")
        .json(&serde_json::json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={msa_token}"),
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT",
        }))
        .send()
        .await;
    let xbl: XblResponse = checked("Xbox Live sign-in", xbl)
        .await?
        .json()
        .await
        .map_err(|e| format!("Xbox Live parse failed: {}", crate::error_chain(e)))?;

    let user_hash = xbl
        .display_claims
        .xui
        .first()
        .map(|x| x.uhs.clone())
        .ok_or("No user hash in XBL response")?;

    let xsts = http
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .json(&serde_json::json!({
            "Properties": {
                "SandboxId": "RETAIL",
                "UserTokens": [&xbl.token],
            },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT",
        }))
        .send()
        .await
        .map_err(|e| send_failed("Xbox Live authorization", e))?;
    let xsts_ok = xsts.status().is_success();
    let xsts_body = xsts
        .text()
        .await
        .map_err(|e| format!("XSTS read failed: {}", crate::error_chain(e)))?;
    if !xsts_ok {
        return Err(xsts_error(&xsts_body));
    }
    let xsts: XblResponse = serde_json::from_str(&xsts_body)
        .map_err(|e| format!("XSTS parse failed: {}", crate::error_chain(e)))?;

    let mc = http
        .post("https://api.minecraftservices.com/authentication/login_with_xbox")
        .json(&serde_json::json!({
            "identityToken": format!("XBL3.0 x={user_hash};{}", xsts.token),
        }))
        .send()
        .await;
    let mc: McAuthResponse = checked("Minecraft sign-in", mc)
        .await?
        .json()
        .await
        .map_err(|e| format!("MC auth parse failed: {}", crate::error_chain(e)))?;

    let profile = http
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(&mc.access_token)
        .send()
        .await
        .map_err(|e| send_failed("Profile fetch", e))?;
    if profile.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(AuthError::new(
            "not_owned",
            "This Microsoft account doesn't own Minecraft",
        ));
    }
    let profile: McProfileResponse = profile
        .json()
        .await
        .map_err(|e| format!("Profile parse failed: {}", crate::error_chain(e)))?;

    Ok(AuthAccount {
        username: profile.name,
        uuid: profile.id,
        access_token: mc.access_token,
        // Minecraft tokens last a day.
        expires_at: unix_now() + 86400,
    })
}

/// Why XSTS refused the account, from its `XErr` code.
fn xsts_error(body: &str) -> AuthError {
    #[derive(Deserialize)]
    struct XstsError {
        #[serde(rename = "XErr")]
        code: u64,
    }
    let (code, message) = match serde_json::from_str::<XstsError>(body).map(|e| e.code) {
        Ok(2148916233) => (
            "no_xbox_profile",
            "This Microsoft account has no Xbox profile; create one at xbox.com",
        ),
        Ok(2148916235) => (
            "region_unavailable",
            "Xbox Live isn't available in this account's country",
        ),
        Ok(2148916236 | 2148916237) => (
            "adult_verification",
            "This account needs adult verification on xbox.com",
        ),
        Ok(2148916238) => (
            "child_account",
            "This is a child account; an adult must add it to a Microsoft family",
        ),
        _ => return format!("XSTS auth refused: {body}").into(),
    };
    AuthError::new(code, message)
}

#[cfg(test)]
mod tests {
    use super::{
        AuthAccount, FileStore, get_all_accounts, remove_account, save_account, xsts_error,
    };

    /// Answers one request with `reply` on a local port, returning its URL.
    async fn one_reply(reply: &'static str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/token", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf).await;
            let _ = socket.write_all(reply.as_bytes()).await;
        });
        url
    }

    #[tokio::test]
    async fn a_refresh_tells_offline_from_refused() {
        use super::{Refresh, post_refresh};
        let http = reqwest::Client::new();
        let refused = one_reply(
            "HTTP/1.1 400 Bad Request\r\nContent-Length: 25\r\nConnection: close\r\n\r\n{\"error\":\"invalid_grant\"}",
        )
        .await;
        assert!(matches!(
            post_refresh(&http, &refused, "t").await,
            Err(Refresh::Refused(_))
        ));
        let failing = one_reply(
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(matches!(
            post_refresh(&http, &failing, "t").await,
            Err(Refresh::Unreachable(_))
        ));
        let portal = one_reply(
            "HTTP/1.1 200 OK\r\nContent-Length: 13\r\nConnection: close\r\n\r\n<html></html>",
        )
        .await;
        assert!(matches!(
            post_refresh(&http, &portal, "t").await,
            Err(Refresh::Unreachable(_))
        ));
        // Nothing listening: the port of a listener just closed.
        let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/token", closed.local_addr().unwrap());
        drop(closed);
        assert!(matches!(
            post_refresh(&http, &url, "t").await,
            Err(Refresh::Unreachable(_))
        ));
    }

    #[test]
    fn xsts_errors_read_as_reasons() {
        let no_profile = xsts_error(r#"{"XErr":2148916233,"Message":""}"#);
        assert_eq!(no_profile.code, "no_xbox_profile");
        assert!(no_profile.message.contains("no Xbox profile"));
        assert_eq!(xsts_error(r#"{"XErr":2148916238}"#).code, "child_account");
        let unknown = xsts_error("not json");
        assert_eq!(unknown.code, "failed");
        assert!(unknown.message.starts_with("XSTS auth refused"));
    }

    #[test]
    fn accounts_save_replace_and_remove() {
        let dir = std::env::temp_dir().join(format!("pomme-auth-accounts-{}", std::process::id()));
        let store = FileStore {
            path: dir.join("accounts.json"),
        };
        let account = |token: &str| AuthAccount {
            username: "Tester".into(),
            uuid: "abc".into(),
            access_token: token.into(),
            expires_at: 0,
        };
        save_account(&store, &account("one"), Some("refresh"));
        save_account(&store, &account("two"), None);
        assert_eq!(get_all_accounts(&store), [account("two")]);
        remove_account(&store, "abc");
        assert!(get_all_accounts(&store).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
