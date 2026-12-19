//! Sign-in to an HTTP server by OAuth (authorization code + PKCE): discovery,
//! client registration, the tokens kept in one private file per server,
//! refresh (one at a time per server) and revocation.
//!
//! The return route, the table of `state`s and the screens are not here: a
//! caller starts with [`Manager::authorize`] and gives the answer of the
//! provider to [`Pending::finish`].
//!
//! Nothing here writes a token in a message, an error or a log.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use oauth2::TokenResponse;
use rmcp::transport::auth::{
    AuthClient, AuthError, AuthorizationManager, AuthorizationMetadata, AuthorizationRequest,
    AuthorizationSession, CredentialRefreshGuard, CredentialStore, OAuthClientConfig,
    StoredCredentials,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex as AsyncMutex;

use crate::ServerSpec;

/// Name the provider shows to the human.
const CLIENT_NAME: &str = "Veloce";
/// Longest wait for the revocation, which is only a courtesy.
const REVOKE_TIMEOUT: Duration = Duration::from_secs(10);

/// What the configuration says of the sign-in (`auth = "oauth"`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OAuthSpec {
    /// Client given by the human. Without it, the client is registered.
    pub client_id: Option<String>,
    /// Name of the variable that holds the secret of a confidential client.
    pub client_secret_env: Option<String>,
    /// Scopes to ask. Empty: those the server announces.
    pub scopes: Vec<String>,
}

/// Where a server stands, as far as the files say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OAuthState {
    /// No sign-in yet (or signed out).
    NotConnected,
    /// The provider refused the refresh token, the address of the server
    /// changed, or the server refused the token for good: sign in again.
    Reconnect,
    Connected {
        /// Seconds since 1970, when the provider said.
        expires_at: Option<u64>,
        scopes: Vec<String>,
    },
}

/// What happened to the tokens at the provider when signing out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Revocation {
    /// The provider announces no revocation.
    Unsupported,
    Done,
    /// The reason, without any token. The tokens are gone here anyway.
    Failed(String),
}

/// What is in `<dir>/<server>.json`. The file is for the owner alone.
#[derive(Serialize, Deserialize, Clone)]
struct File {
    /// The server these tokens are for: another address, other tokens.
    url: String,
    #[serde(default)]
    redirect_uri: Option<String>,
    /// What discovery found, kept with the tokens.
    #[serde(default)]
    metadata: Option<AuthorizationMetadata>,
    /// The provider refused the refresh token.
    #[serde(default)]
    reconnect: bool,
    /// Client, tokens, expiry and scopes (the library's own record).
    #[serde(default)]
    credentials: Option<StoredCredentials>,
}

#[derive(Default)]
struct Extras {
    redirect_uri: Option<String>,
    metadata: Option<AuthorizationMetadata>,
}

/// One lock per file, for the whole process: the refresh tokens of some
/// providers can be used once.
fn lock_of(path: &Path) -> Arc<AsyncMutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<AsyncMutex<()>>>>> = OnceLock::new();
    LOCKS
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .entry(path.to_path_buf())
        .or_default()
        .clone()
}

/// The tokens of one server, in a file (0600, in a folder 0700).
#[derive(Clone)]
pub(crate) struct FileStore {
    path: PathBuf,
    url: String,
    lock: Arc<AsyncMutex<()>>,
    /// Kept in memory until the first tokens are saved: nothing is written
    /// to the disk before a sign-in has worked.
    extras: Arc<Mutex<Extras>>,
}

impl FileStore {
    pub(crate) fn new(dir: &Path, name: &str, url: &str) -> Self {
        let path = dir.join(format!("{name}.json"));
        Self {
            lock: lock_of(&path),
            path,
            url: url.to_string(),
            extras: Arc::default(),
        }
    }

    fn read_any(&self) -> Option<File> {
        serde_json::from_slice(&std::fs::read(&self.path).ok()?).ok()
    }

    /// The file, unless it is for another address.
    fn read(&self) -> Option<File> {
        self.read_any().filter(|file| file.url == self.url)
    }

    fn write(&self, file: &File) -> Result<(), String> {
        use std::io::Write;
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
        let dir = self.path.parent().ok_or("no folder for the tokens")?;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("cannot create the folder of the tokens: {e}"))?;
        // `create` leaves an existing folder as it is: close it to others.
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        let bytes = serde_json::to_vec_pretty(file).map_err(|e| e.to_string())?;
        // Written beside, then renamed: never half a file, never readable.
        let temp = self.path.with_extension("json.new");
        let _ = std::fs::remove_file(&temp);
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)
            .map_err(|e| format!("cannot write the tokens: {e}"))?;
        let written = out.write_all(&bytes).and_then(|()| out.sync_all());
        drop(out);
        if let Err(e) = written.and_then(|()| std::fs::rename(&temp, &self.path)) {
            let _ = std::fs::remove_file(&temp);
            return Err(format!("cannot write the tokens: {e}"));
        }
        Ok(())
    }

    fn blank(&self) -> File {
        File {
            url: self.url.clone(),
            redirect_uri: None,
            metadata: None,
            reconnect: false,
            credentials: None,
        }
    }

    /// Changes the file of this address (a new one if there is none).
    fn update(&self, change: impl FnOnce(&mut File)) -> Result<(), String> {
        let mut file = self.read().unwrap_or_else(|| self.blank());
        change(&mut file);
        self.write(&file)
    }

    fn state(&self) -> OAuthState {
        match (self.read_any(), self.read()) {
            (None, _) => OAuthState::NotConnected,
            // Tokens given by another server are not used.
            (Some(_), None) => OAuthState::Reconnect,
            (_, Some(file)) if file.reconnect => OAuthState::Reconnect,
            (_, Some(file)) => match file
                .credentials
                .as_ref()
                .filter(|c| c.token_response.is_some())
            {
                None => OAuthState::NotConnected,
                Some(credentials) => {
                    let response = credentials.token_response.as_ref().unwrap();
                    let expires_at = response
                        .expires_in()
                        .zip(credentials.token_received_at)
                        .map(|(lasts, at)| at + lasts.as_secs());
                    OAuthState::Connected {
                        expires_at,
                        scopes: credentials.granted_scopes.clone(),
                    }
                }
            },
        }
    }

    /// The tokens are no good any more: forget them, keep the client, say so.
    pub(crate) fn mark_reconnect(&self) {
        let _ = self.update(|file| {
            if let Some(credentials) = &mut file.credentials {
                credentials.token_response = None;
            }
            file.reconnect = true;
        });
    }
}

fn store_error(message: impl std::fmt::Display) -> AuthError {
    AuthError::CredentialStoreError(message.to_string())
}

#[async_trait]
impl CredentialStore for FileStore {
    async fn load(&self) -> Result<Option<StoredCredentials>, AuthError> {
        Ok(self.read().and_then(|file| file.credentials))
    }

    async fn save(&self, credentials: StoredCredentials) -> Result<(), AuthError> {
        let (redirect_uri, metadata) = {
            let extras = self.extras.lock().unwrap();
            (extras.redirect_uri.clone(), extras.metadata.clone())
        };
        self.update(|file| {
            file.credentials = Some(credentials);
            file.reconnect = false;
            if redirect_uri.is_some() {
                file.redirect_uri = redirect_uri;
            }
            if metadata.is_some() {
                file.metadata = metadata;
            }
        })
        .map_err(store_error)
    }

    /// The tokens only: the client registered stays.
    async fn clear(&self) -> Result<(), AuthError> {
        self.update(|file| {
            if let Some(credentials) = &mut file.credentials {
                credentials.token_response = None;
            }
        })
        .map_err(store_error)
    }

    async fn on_refresh_token_rejected(
        &self,
        credentials: &StoredCredentials,
    ) -> Result<(), AuthError> {
        let rejected = credentials
            .token_response
            .as_ref()
            .and_then(|r| r.refresh_token().map(|t| t.secret().clone()));
        // Not if tokens came since: those are good.
        let current = self.read().and_then(|file| file.credentials);
        let current = current
            .as_ref()
            .and_then(|c| c.token_response.as_ref())
            .and_then(|r| r.refresh_token().map(|t| t.secret().clone()));
        if rejected.is_some() && current == rejected {
            self.mark_reconnect();
        }
        Ok(())
    }

    async fn acquire_refresh_guard(&self) -> Result<Option<CredentialRefreshGuard>, AuthError> {
        Ok(Some(CredentialRefreshGuard::new(
            self.lock.clone().lock_owned().await,
        )))
    }
}

/// An HTTP client for the MCP server and the provider: it follows no redirect
/// to another origin (the token goes with it) and none that is not a
/// 307/308.
fn http_client() -> Result<reqwest::Client, String> {
    use reqwest::redirect::Policy;
    reqwest::Client::builder()
        .pool_max_idle_per_host(0)
        .redirect(Policy::custom(|attempt| {
            let same = attempt
                .previous()
                .last()
                .is_none_or(|from| from.origin() == attempt.url().origin());
            let kept = matches!(attempt.status().as_u16(), 307 | 308);
            if same && kept && attempt.previous().len() < 10 {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|e| e.to_string())
}

fn auth_message(error: &AuthError) -> String {
    match error {
        AuthError::AuthorizationRequired => "sign-in needed".to_string(),
        other => other.to_string(),
    }
}

/// Only `https` (or this machine) for every address the provider announces.
fn check_metadata(metadata: &AuthorizationMetadata) -> Result<(), String> {
    let mut urls = vec![
        ("authorization", Some(&metadata.authorization_endpoint)),
        ("token", Some(&metadata.token_endpoint)),
        ("registration", metadata.registration_endpoint.as_ref()),
    ];
    let revocation = metadata
        .additional_fields
        .get("revocation_endpoint")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    urls.push(("revocation", revocation.as_ref()));
    for (what, url) in urls {
        if let Some(url) = url {
            crate::check_url(url)
                .map_err(|e| format!("the {what} address of the provider: {e}"))?;
        }
    }
    Ok(())
}

/// The sign-in under way: what to show the human, and what to finish with.
pub struct Pending {
    /// Where to send the human.
    pub url: String,
    /// The `state` of that address.
    pub state: String,
    session: AuthorizationSession,
}

impl Pending {
    /// Exchanges the `code` the provider gave back (and checks `iss` if it
    /// sent one). The tokens are written only once the provider accepted.
    pub async fn finish(self, code: &str, state: &str, issuer: Option<&str>) -> Result<(), String> {
        self.session
            .handle_callback_with_issuer(code, state, issuer)
            .await
            .map(|_| ())
            .map_err(|e| format!("sign-in failed: {}", auth_message(&e)))
    }
}

pub(crate) fn state_of(dir: &Path, spec: &ServerSpec) -> OAuthState {
    match &spec.url {
        Some(url) => FileStore::new(dir, &spec.name, url).state(),
        None => OAuthState::NotConnected,
    }
}

/// Starts a sign-in: discovery, client (given, saved or registered), then the
/// address of the provider for the human.
pub(crate) async fn authorize(
    dir: &Path,
    spec: &ServerSpec,
    oauth: &OAuthSpec,
    redirect_uri: &str,
    secrets: &(dyn Fn(&str) -> Option<String> + Send + Sync),
) -> Result<Pending, String> {
    let url = spec.url.as_deref().ok_or("this server has no address")?;
    crate::check_url(url)?;
    crate::check_url(redirect_uri).map_err(|e| format!("the return address: {e}"))?;
    let store = FileStore::new(dir, &spec.name, url);
    let mut manager = AuthorizationManager::new(url)
        .await
        .map_err(|e| auth_message(&e))?;
    manager.set_credential_store(store.clone());
    let found = manager
        .resolve_metadata()
        .await
        .map_err(|e| format!("discovery failed: {}", auth_message(&e)))?;
    check_metadata(&found.metadata)?;
    manager.set_metadata(found.metadata.clone());
    let mut request = AuthorizationRequest::new(redirect_uri)
        .with_client_name(CLIENT_NAME)
        .with_scopes(oauth.scopes.clone());
    // A client the human gave; else the one registered earlier for this very
    // address; else a new registration.
    let saved = store
        .read()
        .filter(|file| file.redirect_uri.as_deref() == Some(redirect_uri))
        .and_then(|file| file.credentials)
        .map(|c| c.client_id);
    match (&oauth.client_id, saved) {
        (Some(id), _) => {
            request = request.with_preregistered_client(id);
            if let Some(name) = &oauth.client_secret_env {
                let secret = secrets(name)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| {
                        format!("the variable {name} (client_secret_env) is empty or not set")
                    })?;
                request = request.with_client_secret(secret.trim());
            }
        }
        (None, _) if oauth.client_secret_env.is_some() => {
            return Err("`client_secret_env` needs a `client_id`".to_string());
        }
        (None, Some(id)) => request = request.with_preregistered_client(id),
        (None, None) if found.metadata.registration_endpoint.is_none() => {
            return Err(
                "this server asks for a client id: set `client_id` in its configuration"
                    .to_string(),
            );
        }
        (None, None) => {}
    }
    {
        let mut extras = store.extras.lock().unwrap();
        extras.redirect_uri = Some(redirect_uri.to_string());
        extras.metadata = Some(found.metadata);
    }
    let session = AuthorizationSession::new(manager, request)
        .await
        .map_err(|(_, e)| format!("sign-in could not start: {}", auth_message(&e)))?;
    let url = session.get_authorization_url().to_string();
    let state = url::Url::parse(&url)
        .ok()
        .and_then(|u| {
            u.query_pairs()
                .find(|(key, _)| key == "state")
                .map(|(_, v)| v.into_owned())
        })
        .ok_or("the provider's address has no state")?;
    Ok(Pending {
        url,
        state,
        session,
    })
}

/// The HTTP client of a server signed in: it adds the token, refreshes it
/// when it is about to expire (one refresh at a time), and on a 401 refreshes
/// once and tries the same request again.
pub(crate) async fn client(
    dir: &Path,
    spec: &ServerSpec,
    oauth: &OAuthSpec,
    secrets: &(dyn Fn(&str) -> Option<String> + Send + Sync),
) -> Result<AuthClient<reqwest::Client>, String> {
    let url = spec.url.as_deref().ok_or("this server has no address")?;
    let store = FileStore::new(dir, &spec.name, url);
    match store.state() {
        OAuthState::NotConnected => return Err(NOT_CONNECTED.to_string()),
        OAuthState::Reconnect => return Err(RECONNECT_NEEDED.to_string()),
        OAuthState::Connected { .. } => {}
    }
    let file = store.read().ok_or(NOT_CONNECTED)?;
    let credentials = file.credentials.ok_or(NOT_CONNECTED)?;
    let mut manager = AuthorizationManager::new(url)
        .await
        .map_err(|e| auth_message(&e))?;
    manager.set_credential_store(store.clone());
    let metadata = match file.metadata {
        Some(metadata) => metadata,
        None => {
            let found = manager
                .resolve_metadata()
                .await
                .map_err(|e| format!("discovery failed: {}", auth_message(&e)))?;
            check_metadata(&found.metadata)?;
            found.metadata
        }
    };
    manager.set_metadata(metadata);
    let mut config = OAuthClientConfig::new(
        credentials.client_id,
        file.redirect_uri.unwrap_or_else(|| url.to_string()),
    );
    if let Some(name) = &oauth.client_secret_env {
        let secret = secrets(name)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                format!("the variable {name} (client_secret_env) is empty or not set")
            })?;
        config = config.with_client_secret(secret.trim());
    }
    manager
        .configure_client(config)
        .map_err(|e| auth_message(&e))?;
    Ok(AuthClient::new(http_client()?, manager))
}

pub(crate) const NOT_CONNECTED: &str = "not signed in: connect it in Settings";
pub(crate) const RECONNECT_NEEDED: &str = "the sign-in has expired: reconnect it in Settings";

/// Signs out: the tokens are sent to the revocation address of the provider if
/// it has one (best effort, 10 s), and the file is deleted in any case.
pub(crate) async fn forget(dir: &Path, spec: &ServerSpec) -> Revocation {
    let Some(url) = spec.url.as_deref() else {
        return Revocation::Unsupported;
    };
    let store = FileStore::new(dir, &spec.name, url);
    let file = store.read();
    let outcome = match &file {
        Some(file) => revoke(file).await,
        None => Revocation::Unsupported,
    };
    let _ = std::fs::remove_file(&store.path);
    outcome
}

async fn revoke(file: &File) -> Revocation {
    let Some(endpoint) = file
        .metadata
        .as_ref()
        .and_then(|m| m.additional_fields.get("revocation_endpoint"))
        .and_then(|v| v.as_str())
    else {
        return Revocation::Unsupported;
    };
    let Some(credentials) = &file.credentials else {
        return Revocation::Unsupported;
    };
    let Some(response) = &credentials.token_response else {
        return Revocation::Unsupported;
    };
    if let Err(e) = crate::check_url(endpoint) {
        return Revocation::Failed(e);
    }
    let client = match reqwest::Client::builder()
        .timeout(REVOKE_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
    {
        Ok(client) => client,
        Err(e) => return Revocation::Failed(e.to_string()),
    };
    // The refresh token first: it is the one that gives new access tokens.
    let mut tokens = Vec::new();
    if let Some(refresh) = response.refresh_token() {
        tokens.push((refresh.secret().clone(), "refresh_token"));
    }
    tokens.push((response.access_token().secret().clone(), "access_token"));
    for (token, hint) in tokens {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("token", &token)
            .append_pair("token_type_hint", hint)
            .append_pair("client_id", &credentials.client_id)
            .finish();
        let sent = client
            .post(endpoint)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await;
        // Neither the token nor the address with its query goes in the text.
        match sent {
            Ok(answer) if answer.status().is_success() => {}
            Ok(answer) => return Revocation::Failed(format!("HTTP {}", answer.status().as_u16())),
            Err(e) if e.is_timeout() => return Revocation::Failed("no answer".to_string()),
            Err(_) => return Revocation::Failed("the provider could not be reached".to_string()),
        }
    }
    Revocation::Done
}

/// Whether `message` is one of the two "sign in first" messages.
pub(crate) fn is_sign_in_message(message: &str) -> bool {
    message == NOT_CONNECTED || message == RECONNECT_NEEDED
}
