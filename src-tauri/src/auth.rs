//! Sign-in: OAuth 2.0 authorization code + PKCE in the system browser with a
//! loopback redirect (RFC 8252 / RFC 7636). The launcher is a public client:
//! it holds no client secret. The refresh token lives in Windows Credential
//! Manager (on Linux: the Secret Service, or a 0600 file when there is none);
//! the access token only in memory.

use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use zirtola_core::api::{ApiClient, ServiceConfig, TokenResponse};
use zirtola_core::b64;

const KEYRING_SERVICE: &str = "Zirtola Launcher";

fn keyring_entry(api_base: &str) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(KEYRING_SERVICE, &format!("refresh-token@{api_base}"))
}

pub fn load_refresh_token(api_base: &str) -> Option<String> {
    let stored = keyring_entry(api_base).ok().and_then(|e| e.get_password().ok());
    #[cfg(target_os = "linux")]
    let stored = stored.or_else(|| file_store::get(api_base));
    stored
}

pub fn store_refresh_token(api_base: &str, token: &str) {
    match keyring_entry(api_base).and_then(|e| e.set_password(token)) {
        Ok(()) => {
            #[cfg(target_os = "linux")]
            file_store::remove(api_base);
        }
        Err(err) => {
            #[cfg(not(target_os = "linux"))]
            log::warn!("could not store refresh token: {err}");
            // Linux without a Secret Service (Steam Deck game mode, minimal window managers): a file only this
            // user can read.
            #[cfg(target_os = "linux")]
            {
                log::info!("no Secret Service ({err}): keeping the refresh token in a private file");
                if let Err(e) = file_store::put(api_base, token) {
                    log::warn!("could not store refresh token: {err}; file: {e}");
                }
            }
        }
    }
}

pub fn clear_refresh_token(api_base: &str) {
    if let Ok(e) = keyring_entry(api_base) {
        let _ = e.delete_credential();
    }
    #[cfg(target_os = "linux")]
    file_store::remove(api_base);
}

/// Linux fallback when no Secret Service answers: `$XDG_CONFIG_HOME/Zirtola/launcher/credentials.json`
/// (`{"refresh-token@<api base>": "<token>"}`), folder 0700, file 0600, replaced atomically.
#[cfg(target_os = "linux")]
mod file_store {
    use std::collections::BTreeMap;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::path::PathBuf;

    fn path() -> Option<PathBuf> {
        Some(crate::paths::shared_config()?.join("Zirtola").join("launcher").join("credentials.json"))
    }

    fn key(api_base: &str) -> String {
        format!("refresh-token@{api_base}")
    }

    fn read_all() -> BTreeMap<String, String> {
        path()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn write_all(all: &BTreeMap<String, String>) -> std::io::Result<()> {
        let p = path().ok_or_else(|| std::io::Error::other("HOME is not set"))?;
        let dir = p.parent().ok_or_else(|| std::io::Error::other("no folder"))?;
        if all.is_empty() {
            return match std::fs::remove_file(&p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        std::fs::create_dir_all(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        let tmp = dir.join(format!("credentials.json.{}.tmp", std::process::id()));
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            f.write_all(&serde_json::to_vec(all).map_err(std::io::Error::other)?)?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, &p).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
    }

    pub fn get(api_base: &str) -> Option<String> {
        read_all().remove(&key(api_base)).filter(|t| !t.is_empty())
    }

    pub fn put(api_base: &str, token: &str) -> std::io::Result<()> {
        let mut all = read_all();
        all.insert(key(api_base), token.to_string());
        write_all(&all)
    }

    pub fn remove(api_base: &str) {
        let mut all = read_all();
        if all.remove(&key(api_base)).is_some() {
            if let Err(e) = write_all(&all) {
                log::warn!("could not update the credentials file: {e}");
            }
        }
    }
}

fn random_b64(bytes: usize) -> String {
    use rand::RngCore;
    let mut buf = vec![0u8; bytes];
    rand::rngs::OsRng.fill_bytes(&mut buf);
    b64::encode_url(&buf)
}

pub struct Tokens {
    pub access_token: String,
    pub expires_at: Instant,
    pub refresh_token: Option<String>,
}

impl From<TokenResponse> for Tokens {
    fn from(t: TokenResponse) -> Self {
        Tokens {
            access_token: t.access_token,
            expires_at: Instant::now() + Duration::from_secs(t.expires_in.max(30)),
            refresh_token: t.refresh_token,
        }
    }
}

fn query_param(query: &str, key: &str) -> Option<String> {
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

const DONE_PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Zirtola</title>
<style>body{margin:0;height:100vh;display:grid;place-items:center;background:#0f1216;color:#e8ecf1;font:16px system-ui,Segoe UI,sans-serif}
.c{text-align:center}.m{width:56px;height:56px;margin:0 auto 18px;border-radius:14px;background:#e3a33b;color:#0f1216;font:800 32px/56px system-ui}</style></head>
<body><div class="c"><div class="m">Z</div><h2>__TITLE__</h2><p>__BODY__</p></div></body></html>"#;

fn page(title: &str, body: &str) -> String {
    let html = DONE_PAGE
        .replace("__TITLE__", title)
        .replace("__BODY__", body);
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{}",
        html.len(),
        html
    )
}

/// Run the full browser sign-in and return fresh tokens.
pub async fn sign_in_browser(
    api: &ApiClient,
    cfg: &ServiceConfig,
    cancel: CancellationToken,
) -> anyhow::Result<Tokens> {
    let verifier = random_b64(48);
    let challenge = b64::encode_url(&Sha256::digest(verifier.as_bytes()));
    let state = random_b64(24);

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    let mut auth = url::Url::parse(&cfg.authorization_endpoint)?;
    auth.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &cfg.client_id)
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("scope", &cfg.scopes.join(" "))
        .append_pair("state", &state)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    if !matches!(auth.scheme(), "https" | "http") {
        anyhow::bail!("authorization endpoint must be http(s)");
    }
    // Debug builds only: print the URL instead of opening it, so a test
    // browser can use it. Release builds always open the default browser.
    #[cfg(debug_assertions)]
    let suppressed = std::env::var_os("ZIRTOLA_NO_BROWSER").is_some();
    #[cfg(not(debug_assertions))]
    let suppressed = false;
    if suppressed {
        #[cfg(debug_assertions)]
        eprintln!("ZIRTOLA_AUTHORIZE_URL={auth}");
    } else {
        open::that_detached(auth.as_str())?;
    }

    let deadline = tokio::time::sleep(Duration::from_secs(600));
    tokio::pin!(deadline);
    let code = loop {
        let (mut sock, _) = tokio::select! {
            _ = cancel.cancelled() => anyhow::bail!("sign-in cancelled"),
            _ = &mut deadline => anyhow::bail!("sign-in timed out"),
            r = listener.accept() => r?,
        };
        let mut buf = vec![0u8; 8192];
        let n = match tokio::time::timeout(Duration::from_secs(10), sock.read(&mut buf)).await {
            Ok(Ok(n)) => n,
            _ => continue,
        };
        let req = String::from_utf8_lossy(&buf[..n]);
        let target = req
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .unwrap_or("");
        let Some(query) = target.strip_prefix("/callback?") else {
            let _ = sock
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            continue;
        };
        if query_param(query, "state").as_deref() != Some(state.as_str()) {
            let _ = sock
                .write_all(page("Sign-in failed", "The response did not match this sign-in attempt. Try again from the launcher.").as_bytes())
                .await;
            continue;
        }
        if let Some(err) = query_param(query, "error") {
            let _ = sock
                .write_all(
                    page(
                        "Sign-in cancelled",
                        "You can close this tab and return to the launcher.",
                    )
                    .as_bytes(),
                )
                .await;
            anyhow::bail!("sign-in was not completed ({err})");
        }
        let Some(code) = query_param(query, "code") else {
            continue;
        };
        let _ = sock
            .write_all(
                page(
                    "You're signed in",
                    "You can close this tab and return to the Zirtola Launcher.",
                )
                .as_bytes(),
            )
            .await;
        let _ = sock.shutdown().await;
        break code;
    };

    let t = api
        .token(
            &cfg.token_endpoint,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", &redirect_uri),
                ("client_id", &cfg.client_id),
                ("code_verifier", &verifier),
            ],
        )
        .await?;
    Ok(t.into())
}

pub async fn refresh(
    api: &ApiClient,
    cfg: &ServiceConfig,
    refresh_token: &str,
) -> Result<Tokens, zirtola_core::api::ApiError> {
    let t = api
        .token(
            &cfg.token_endpoint,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
                ("client_id", &cfg.client_id),
            ],
        )
        .await?;
    let mut tokens: Tokens = t.into();
    // Servers that do not rotate refresh tokens omit it; keep the old one.
    if tokens.refresh_token.is_none() {
        tokens.refresh_token = Some(refresh_token.to_string());
    }
    Ok(tokens)
}
