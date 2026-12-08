//! OAuth 2.1 Authorization Code + PKCE (`S256`) + RFC 8252 Localhost Loopback (`127.0.0.1:0`)
//! login client and silent refresh helper for Telpora Desktop and CLI (`D22`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::{Query, State};
use axum::response::Html;
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
pub use tokio_util::sync::CancellationToken;

use crate::keychain::StoredSecretBundle;
use crate::profile::normalize_server_url;
use crate::{Error, Result};

/// Default canonical Telpora Cloud URL (overridable via runtime or compile-time `TELPORA_CLOUD_URL`).
pub const FALLBACK_CLOUD_URL: &str = "https://app.telpora.com";

/// First-party OAuth client ID for Telpora Desktop.
pub const OAUTH_CLIENT_DESKTOP: &str = "telpora-desktop";

/// First-party OAuth client ID for Telpora CLI.
pub const OAUTH_CLIENT_CLI: &str = "telpora-cli";

/// Returns the active Telpora Cloud base URL (`TELPORA_CLOUD_URL` runtime env -> compile-time env -> default).
#[must_use]
pub fn default_cloud_url() -> String {
    if let Ok(raw) = std::env::var("TELPORA_CLOUD_URL")
        && let Ok(norm) = normalize_server_url(&raw)
    {
        return norm;
    }
    if let Some(compiled) = option_env!("TELPORA_CLOUD_URL")
        && let Ok(norm) = normalize_server_url(compiled)
    {
        return norm;
    }
    FALLBACK_CLOUD_URL.to_owned()
}

/// Generates a fresh RFC 7636 PKCE `(code_verifier, code_challenge)` pair using `S256`.
#[must_use]
pub fn generate_pkce_pair() -> (String, String) {
    let mut raw = [0u8; 48];
    rand::rng().fill_bytes(&mut raw);
    let verifier = URL_SAFE_NO_PAD.encode(raw);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

fn generate_state() -> String {
    let mut raw = [0u8; 24];
    rand::rng().fill_bytes(&mut raw);
    URL_SAFE_NO_PAD.encode(raw)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuthTokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub token_type: String,
    #[serde(default)]
    pub expires_in: Option<i64>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
}

impl OAuthTokenResponse {
    #[must_use]
    pub fn into_bundle(self, client_id: Option<&str>) -> StoredSecretBundle {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let expires_at_unix_ms = self
            .expires_in
            .filter(|secs| *secs > 0)
            .map(|secs| now_ms + secs * 1000);
        StoredSecretBundle {
            access_token: self.access_token,
            refresh_token: self.refresh_token,
            expires_at_unix_ms,
            token_type: if self.token_type.is_empty() {
                "Bearer".to_owned()
            } else {
                self.token_type
            },
            client_id: client_id.map(str::to_owned),
        }
    }
}

type LoopbackTx = Arc<Mutex<Option<oneshot::Sender<std::result::Result<String, String>>>>>;

#[derive(Clone)]
struct LoopbackState {
    expected_state: String,
    client_label: String,
    tx: LoopbackTx,
}

const SUCCESS_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>Signed in to Telpora</title>
<style>
  :root { color-scheme: dark light; }
  body { margin: 0; min-height: 100vh; display: grid; place-items: center; background: #101010; color: #f4f4f2; font-family: -apple-system, BlinkMacSystemFont, "Inter", system-ui, sans-serif; }
  .card { width: min(400px, calc(100vw - 32px)); background: #181818; border: 1px solid rgba(255,255,255,0.08); border-radius: 20px; padding: 32px 28px; text-align: center; }
  .dot { width: 44px; height: 44px; border-radius: 999px; background: rgba(196,229,138,0.16); color: #c4e58a; display: inline-grid; place-items: center; font-size: 20px; margin-bottom: 14px; }
  h1 { margin: 0 0 8px; font-size: 18px; font-weight: 600; letter-spacing: -0.01em; }
  p { margin: 0; font-size: 13px; color: #9a9a98; line-height: 1.5; }
</style>
</head>
<body>
  <div class="card">
    <div class="dot">&#10003;</div>
    <h1>You're signed in</h1>
    <p>Authentication completed. You can close this tab and return to __CLIENT__.</p>
  </div>
  <script>setTimeout(function(){ try { window.close(); } catch(e) {} }, 1200);</script>
</body>
</html>"#;

const ERROR_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<title>Telpora Sign-In Cancelled</title>
<style>
  body { margin: 0; min-height: 100vh; display: grid; place-items: center; background: #101010; color: #f4f4f2; font-family: -apple-system, BlinkMacSystemFont, "Inter", system-ui, sans-serif; }
  .card { width: min(400px, calc(100vw - 32px)); background: #181818; border: 1px solid rgba(255,255,255,0.08); border-radius: 20px; padding: 32px 28px; text-align: center; }
  h1 { margin: 0 0 8px; font-size: 18px; font-weight: 600; }
  p { margin: 0; font-size: 13px; color: #9a9a98; line-height: 1.5; }
</style>
</head>
<body>
  <div class="card">
    <h1>Sign-in was not completed</h1>
    <p>__MESSAGE__ You can close this tab and try again.</p>
  </div>
</body>
</html>"#;

async fn loopback_callback(
    State(state): State<LoopbackState>,
    Query(params): Query<HashMap<String, String>>,
) -> Html<String> {
    let returned_state = params.get("state").map(String::as_str).unwrap_or("");
    if returned_state != state.expected_state {
        // Do not consume `state.tx` for unrelated or stray requests lacking matching `state`,
        // so the legitimate browser redirect can still complete the login.
        let msg = "State verification failed.";
        return Html(ERROR_HTML.replace("__MESSAGE__", msg));
    }

    let mut tx_guard = state.tx.lock().ok();
    let sender = tx_guard.as_mut().and_then(|g| g.take());

    if let Some(err) = params.get("error") {
        let msg = params
            .get("error_description")
            .cloned()
            .unwrap_or_else(|| err.clone());
        if let Some(tx) = sender {
            let _ = tx.send(Err(msg.clone()));
        }
        return Html(ERROR_HTML.replace("__MESSAGE__", &html_escape(&msg)));
    }

    let Some(code) = params.get("code").filter(|c| !c.is_empty()).cloned() else {
        let msg = "Missing authorization code.";
        if let Some(tx) = sender {
            let _ = tx.send(Err(msg.to_owned()));
        }
        return Html(ERROR_HTML.replace("__MESSAGE__", msg));
    };

    if let Some(tx) = sender {
        let _ = tx.send(Ok(code));
    }
    Html(SUCCESS_HTML.replace("__CLIENT__", &html_escape(&state.client_label)))
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Runs a complete RFC 8252 OAuth 2.1 + PKCE (`S256`) loopback login against `server_url`.
///
/// Calls `on_authorize_url(url)` once the loopback listener is bound so Desktop/CLI can open the
/// system browser immediately, then awaits the callback, exchanges the code, and returns the
/// resulting [`StoredSecretBundle`].
pub async fn run_oauth_loopback_login<F>(
    server_url: &str,
    client_id: &str,
    device_name: Option<&str>,
    cancel: CancellationToken,
    on_authorize_url: F,
) -> Result<StoredSecretBundle>
where
    F: FnOnce(&str) -> Result<()>,
{
    let base = normalize_server_url(server_url)?;
    let (verifier, challenge) = generate_pkce_pair();
    let state = generate_state();

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    let (tx, rx) = oneshot::channel();
    let client_label = if client_id == OAUTH_CLIENT_DESKTOP {
        "Telpora Desktop"
    } else {
        "Telpora CLI"
    };

    let router = Router::new()
        .route("/callback", get(loopback_callback))
        .with_state(LoopbackState {
            expected_state: state.clone(),
            client_label: client_label.to_owned(),
            tx: Arc::new(Mutex::new(Some(tx))),
        });

    let server_cancel = CancellationToken::new();
    let shutdown_signal = server_cancel.clone();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                shutdown_signal.cancelled().await;
            })
            .await;
    });

    let mut auth_url = url::Url::parse(&format!("{base}/oauth/authorize"))
        .map_err(|e| Error::InvalidUrl(e.to_string()))?;
    {
        let mut pairs = auth_url.query_pairs_mut();
        pairs.append_pair("response_type", "code");
        pairs.append_pair("client_id", client_id);
        pairs.append_pair("redirect_uri", &redirect_uri);
        pairs.append_pair("code_challenge", &challenge);
        pairs.append_pair("code_challenge_method", "S256");
        pairs.append_pair("state", &state);
        if let Some(dev) = device_name.map(str::trim).filter(|s| !s.is_empty()) {
            pairs.append_pair("device_name", dev);
        }
        pairs.append_pair("client_os", std::env::consts::OS);
    }

    if let Err(err) = on_authorize_url(auth_url.as_str()) {
        server_cancel.cancel();
        return Err(err);
    }

    let code_result = tokio::select! {
        () = cancel.cancelled() => {
            server_cancel.cancel();
            return Err(Error::DeviceFlow("sign-in cancelled".into()));
        }
        res = tokio::time::timeout(Duration::from_secs(300), rx) => {
            server_cancel.cancel();
            match res {
                Ok(Ok(Ok(code))) => code,
                Ok(Ok(Err(msg))) => return Err(Error::DeviceFlow(msg)),
                Ok(Err(_)) => return Err(Error::DeviceFlow("callback listener closed".into())),
                Err(_) => return Err(Error::DeviceFlow("sign-in timed out after 5 minutes".into())),
            }
        }
    };

    exchange_authorization_code(&base, client_id, &redirect_uri, &code_result, &verifier).await
}

/// Exchanges a single-use PKCE authorization code at `POST <server_url>/oauth/token`.
pub async fn exchange_authorization_code(
    server_url: &str,
    client_id: &str,
    redirect_uri: &str,
    code: &str,
    code_verifier: &str,
) -> Result<StoredSecretBundle> {
    let base = normalize_server_url(server_url)?;
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(format!("telpora-client/{}", env!("CARGO_PKG_VERSION")))
        .build()?;

    let resp = http
        .post(format!("{base}/oauth/token"))
        .json(&serde_json::json!({
            "grant_type": "authorization_code",
            "code": code,
            "client_id": client_id,
            "redirect_uri": redirect_uri,
            "code_verifier": code_verifier,
        }))
        .send()
        .await?;

    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        return Err(Error::ServerResponse {
            status: status.as_u16(),
            body,
        });
    }

    let parsed: OAuthTokenResponse = serde_json::from_str(&body)?;
    Ok(parsed.into_bundle(Some(client_id)))
}

/// Refreshes an OAuth 2.1 access token using a rotating `refresh_token` (`POST /oauth/token`).
pub async fn refresh_oauth_token(
    server_url: &str,
    client_id: &str,
    refresh_token: &str,
) -> Result<StoredSecretBundle> {
    let base = normalize_server_url(server_url)?;
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(format!("telpora-client/{}", env!("CARGO_PKG_VERSION")))
        .build()?;

    let resp = http
        .post(format!("{base}/oauth/token"))
        .json(&serde_json::json!({
            "grant_type": "refresh_token",
            "refresh_token": refresh_token,
            "client_id": client_id,
        }))
        .send()
        .await?;

    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        return Err(Error::ServerResponse {
            status: status.as_u16(),
            body,
        });
    }

    let parsed: OAuthTokenResponse = serde_json::from_str(&body)?;
    Ok(parsed.into_bundle(Some(client_id)))
}

/// Best-effort RFC 7009 token revocation (`POST /oauth/revoke`) with a short timeout
/// so offline sign-out still succeeds locally without blocking.
pub async fn revoke_oauth_token(server_url: &str, token: &str) {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return;
    }
    let Ok(base) = normalize_server_url(server_url) else {
        return;
    };
    let Ok(http) = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .user_agent(format!("telpora-client/{}", env!("CARGO_PKG_VERSION")))
        .build()
    else {
        return;
    };
    let _ = http
        .post(format!("{base}/oauth/revoke"))
        .json(&serde_json::json!({ "token": trimmed }))
        .send()
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_s256_pkce_pair() {
        let (verifier, challenge) = generate_pkce_pair();
        assert!((43..=128).contains(&verifier.len()));
        assert_eq!(
            challenge,
            URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
        );
    }

    #[test]
    fn default_cloud_url_falls_back_to_canonical_app_url() {
        if std::env::var("TELPORA_CLOUD_URL").is_err() && option_env!("TELPORA_CLOUD_URL").is_none()
        {
            assert_eq!(default_cloud_url(), "https://app.telpora.com");
        }
    }
}
