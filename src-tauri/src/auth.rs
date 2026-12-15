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

/// What the sign-in screen shows while it waits: the link (always, with a Copy button) and whether the browser
/// opened, so a player whose browser can't be started still finishes by hand.
#[derive(Clone, serde::Serialize)]
pub struct SignInLink {
    pub url: String,
    pub opened: bool,
    /// How it was opened, or why it couldn't be (English, for the log and the details line).
    pub detail: String,
}

/// The code and state from a pasted callback address (`http://127.0.0.1:<port>/callback?code=..&state=..`, what the
/// browser shows when it can't reach the launcher: another device, or a sandbox that blocks localhost). Also takes the
/// bare query string. None when it has neither a code nor an error.
pub fn parse_pasted_callback(text: &str) -> Option<String> {
    let t = text.trim();
    let query = match t.find('?') {
        Some(i) => &t[i + 1..],
        None => t,
    };
    let query = query.split('#').next().unwrap_or("");
    (query_param(query, "code").is_some() || query_param(query, "error").is_some()).then(|| query.to_string())
}

/// What one callback query means for the waiting sign-in.
#[derive(Debug, PartialEq)]
enum Callback {
    Code(String),
    WrongState,
    Error(String),
    Nothing,
}

fn read_callback(query: &str, state: &str) -> Callback {
    if query_param(query, "state").as_deref() != Some(state) {
        return Callback::WrongState;
    }
    if let Some(err) = query_param(query, "error") {
        return Callback::Error(err);
    }
    match query_param(query, "code") {
        Some(c) => Callback::Code(c),
        None => Callback::Nothing,
    }
}

/// Run the full browser sign-in and return fresh tokens. `on_link` gets the sign-in link once the browser was asked to
/// open it (opened or not); `pasted` takes callback addresses the player pastes into the launcher.
pub async fn sign_in_browser(
    api: &ApiClient,
    cfg: &ServiceConfig,
    cancel: CancellationToken,
    on_link: impl FnOnce(SignInLink),
    mut pasted: tokio::sync::mpsc::UnboundedReceiver<String>,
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
    // Opening the browser can fail (Linux: no xdg-open, no default browser, an AppImage environment; it used to stop
    // sign-in with the opener's error, e.g. "Input/output error"). It never stops sign-in now: the screen shows the
    // link to open by hand, and the loopback listener below waits either way.
    let link = if suppressed {
        #[cfg(debug_assertions)]
        eprintln!("ZIRTOLA_AUTHORIZE_URL={auth}");
        SignInLink { url: auth.to_string(), opened: false, detail: "test mode: browser switched off".into() }
    } else {
        let url = auth.to_string();
        let u2 = url.clone();
        let res = tokio::task::spawn_blocking(move || crate::browser::open_web(&u2))
            .await
            .unwrap_or_else(|e| Err(format!("opener crashed: {e}")));
        match res {
            Ok(how) => {
                log::info!("sign-in: browser opened ({how})");
                SignInLink { url, opened: true, detail: how }
            }
            Err(why) => {
                log::warn!("sign-in: could not open the browser: {why}");
                crate::startup::note(format!("sign-in: could not open the browser: {why}"));
                SignInLink { url, opened: false, detail: why }
            }
        }
    };
    on_link(link);

    let deadline = tokio::time::sleep(Duration::from_secs(900));
    tokio::pin!(deadline);
    let code = loop {
        let (mut sock, _) = tokio::select! {
            _ = cancel.cancelled() => anyhow::bail!("sign-in cancelled"),
            _ = &mut deadline => anyhow::bail!("sign-in timed out"),
            Some(text) = pasted.recv() => {
                match read_callback(&text, &state) {
                    Callback::Code(c) => break c,
                    Callback::Error(err) => anyhow::bail!("sign-in was not completed ({err})"),
                    // A stale or foreign address: keep waiting; the UI says it didn't match.
                    Callback::WrongState | Callback::Nothing => {
                        log::warn!("sign-in: a pasted address did not match this sign-in");
                        continue;
                    }
                }
            }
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
        let code = match read_callback(query, &state) {
            Callback::WrongState => {
                let _ = sock
                    .write_all(page("Sign-in failed", "The response did not match this sign-in attempt. Try again from the launcher.").as_bytes())
                    .await;
                continue;
            }
            Callback::Error(err) => {
                let _ = sock
                    .write_all(page("Sign-in cancelled", "You can close this tab and return to the launcher.").as_bytes())
                    .await;
                anyhow::bail!("sign-in was not completed ({err})");
            }
            Callback::Nothing => continue,
            Callback::Code(c) => c,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_callback_address_gives_its_query() {
        let q = parse_pasted_callback("  http://127.0.0.1:41234/callback?code=abc&state=xyz \n").unwrap();
        assert_eq!(read_callback(&q, "xyz"), Callback::Code("abc".into()));
        // the bare query, and a fragment the browser kept
        let q = parse_pasted_callback("code=abc&state=xyz#").unwrap();
        assert_eq!(read_callback(&q, "xyz"), Callback::Code("abc".into()));
        // another attempt's address
        assert_eq!(read_callback(&q, "other"), Callback::WrongState);
        // the website's refusal
        let q = parse_pasted_callback("http://127.0.0.1:1/callback?error=access_denied&state=xyz").unwrap();
        assert_eq!(read_callback(&q, "xyz"), Callback::Error("access_denied".into()));
        // not a callback at all
        assert_eq!(parse_pasted_callback("https://www.zirtola.com/"), None);
        assert_eq!(parse_pasted_callback(""), None);
    }

    /// A one-endpoint mock token server on loopback: answers every POST with tokens, after checking the form carries
    /// the code it expects and the PKCE verifier. Returns its token endpoint.
    async fn mock_token_server(want_code: &'static str) -> String {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                let mut buf = vec![0u8; 16384];
                let mut got = 0;
                // read headers + body (small form)
                loop {
                    let n = s.read(&mut buf[got..]).await.unwrap();
                    got += n;
                    let text = String::from_utf8_lossy(&buf[..got]);
                    if let Some(i) = text.find("\r\n\r\n") {
                        let len: usize = text
                            .lines()
                            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap()))
                            .unwrap_or(0);
                        if got >= i + 4 + len || n == 0 {
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&buf[..got]).to_string();
                let body = text.split("\r\n\r\n").nth(1).unwrap_or("");
                let good = query_param(body, "code").as_deref() == Some(want_code)
                    && query_param(body, "code_verifier").is_some_and(|v| v.len() >= 43)
                    && query_param(body, "grant_type").as_deref() == Some("authorization_code");
                let (status, json) = if good {
                    ("200 OK", r#"{"access_token":"at","token_type":"Bearer","expires_in":3600,"refresh_token":"rt"}"#)
                } else {
                    ("400 Bad Request", r#"{"error":"invalid_grant"}"#)
                };
                let resp = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}", json.len());
                let _ = s.write_all(resp.as_bytes()).await;
            }
        });
        format!("http://127.0.0.1:{port}/oauth/token")
    }

    fn cfg(token_endpoint: &str) -> ServiceConfig {
        serde_json::from_value(serde_json::json!({
            "issuer": "http://127.0.0.1",
            "authorization_endpoint": "http://127.0.0.1:9/oauth/authorize",
            "token_endpoint": token_endpoint,
            "client_id": "zirtola-launcher",
            "scopes": ["launcher", "offline_access"],
            "store_url": "http://127.0.0.1/store"
        }))
        .unwrap()
    }

    /// The whole sign-in with the browser failing to open (as on the Arch player's PC): the link still comes out, and
    /// both ways back finish it: the loopback callback (link opened by hand on this PC) and a pasted address (browser
    /// elsewhere). The browser is switched off with the debug-only ZIRTOLA_NO_BROWSER, so nothing opens.
    #[tokio::test]
    async fn sign_in_finishes_by_hand_when_no_browser_opens() {
        std::env::set_var("ZIRTOLA_NO_BROWSER", "1");
        let api = ApiClient::new("http://127.0.0.1:9").unwrap();

        // 1. Loopback: the player opens the link by hand; the website redirects to the launcher's port.
        let cfg1 = cfg(&mock_token_server("code-loop").await);
        let (_tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let (link_tx, link_rx) = tokio::sync::oneshot::channel();
        let signin = tokio::spawn({
            let api = ApiClient::new("http://127.0.0.1:9").unwrap();
            async move { sign_in_browser(&api, &cfg1, CancellationToken::new(), move |l| { let _ = link_tx.send(l); }, rx).await }
        });
        let link = link_rx.await.unwrap();
        assert!(!link.opened);
        let u = url::Url::parse(&link.url).unwrap();
        let q = |k: &str| u.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned()).unwrap();
        let redirect = q("redirect_uri");
        assert!(redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/callback"), "loopback redirect: {redirect}");
        // a wrong state is turned away and the sign-in keeps waiting
        let bad = reqwest::get(format!("{redirect}?code=code-loop&state=nope")).await.unwrap().text().await.unwrap();
        assert!(bad.contains("did not match"));
        let page = reqwest::get(format!("{redirect}?code=code-loop&state={}", q("state"))).await.unwrap().text().await.unwrap();
        assert!(page.contains("signed in"));
        let t = signin.await.unwrap().unwrap();
        assert_eq!(t.access_token, "at");
        assert_eq!(t.refresh_token.as_deref(), Some("rt"));

        // 2. Paste: the browser (another device) ends on the callback address it can't reach; the player pastes it.
        let cfg2 = cfg(&mock_token_server("code-paste").await);
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let (link_tx, link_rx) = tokio::sync::oneshot::channel();
        let signin = tokio::spawn(async move { sign_in_browser(&api, &cfg2, CancellationToken::new(), move |l| { let _ = link_tx.send(l); }, rx).await });
        let link = link_rx.await.unwrap();
        let u = url::Url::parse(&link.url).unwrap();
        let q = |k: &str| u.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned()).unwrap();
        // another attempt's address first: ignored
        tx.send(parse_pasted_callback(&format!("{}?code=code-paste&state=old", q("redirect_uri"))).unwrap()).unwrap();
        tx.send(parse_pasted_callback(&format!("  {}?code=code-paste&state={}  ", q("redirect_uri"), q("state"))).unwrap()).unwrap();
        let t = tokio::time::timeout(Duration::from_secs(20), signin).await.unwrap().unwrap().unwrap();
        assert_eq!(t.access_token, "at");
    }
}
