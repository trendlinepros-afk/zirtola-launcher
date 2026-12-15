//! Shared launcher state: API client, trusted keys, session, settings, installs, jobs.

use crate::auth::{self, Tokens};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;
use zirtola_core::api::{ApiClient, ApiError, Me, ServiceConfig};
use zirtola_core::install::Registry;
use zirtola_core::TrustedKeys;

/// Manifest/launch keys shipped inside the launcher. Production keys go here
/// (public keys only); see README "Signing keys".
const PINNED_KEYS: &str = include_str!("../keys/trusted-keys.json");

/// Builds that trust keys served by a loopback API (the mock server) and honour
/// a runtime `ZIRTOLA_API_BASE`. Never true for customer release builds.
pub fn dev_mode() -> bool {
    cfg!(debug_assertions) || option_env!("ZIRTOLA_DEV_BUILD").is_some()
}

// Test switches (ZIRTOLA_NO_BROWSER, ZIRTOLA_PREREQ_SIMULATE*) exist only in
// debug builds (#[cfg(debug_assertions)]). Release builds, including
// ZIRTOLA_DEV_BUILD ones, never read them: that code is compiled out.

pub fn api_base() -> String {
    if dev_mode() {
        if let Ok(v) = std::env::var("ZIRTOLA_API_BASE") {
            return v;
        }
    }
    match option_env!("ZIRTOLA_API_BASE") {
        Some(v) => v.to_string(),
        None if dev_mode() => "http://127.0.0.1:8787".to_string(),
        // www: the bare zirtola.com only forwards its front page; every API
        // path there is a 404.
        None => "https://www.zirtola.com/api/launcher".to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Default parent folder for new installs.
    pub library_dir: PathBuf,
    /// Concurrent chunk downloads (1 to 32). A build is ~1,900 small chunks (median ~70 KiB), so speed comes from
    /// many at once: 32 by default (8 before settings version 2).
    pub parallel_downloads: usize,
    /// The settings file's format, for one-time changes when the launcher updates (`Settings::migrate`). Missing in
    /// files written before it existed: 0. (Its own default, not the container's, so an old file reads as 0.)
    #[serde(default)]
    pub settings_version: u32,
    /// Install launcher updates found at start-up (a required update, below the
    /// website's min_launcher_version, installs regardless).
    pub auto_update_launcher: bool,
    /// Start game updates found at start-up and before Play.
    pub auto_update_games: bool,
    /// Send the hardware summary (see hardware.rs) to the website.
    pub share_hardware_info: bool,
    /// Ask to send a crash report when a game crashes.
    pub offer_crash_reports: bool,
    /// The assistant attaches the player's stats (on the website) and this PC's controls, version and last crash.
    pub assistant_share: bool,
}

/// Concurrent chunk downloads for a new install of the launcher (and for anyone still on the old default 8).
pub const DEFAULT_PARALLEL_DOWNLOADS: usize = 32;
/// 2: parallel downloads default 8 -> 32 (launcher 0.2.17).
pub const SETTINGS_VERSION: u32 = 2;

impl Settings {
    /// One-time changes for settings written by an older launcher. True when something changed (save it).
    /// Version 2: the old default of 8 parallel downloads becomes 32; any other number was the player's choice and
    /// stays. (A player who had picked exactly 8 can't be told apart from the default; they get 32 once.)
    pub fn migrate(&mut self) -> bool {
        if self.settings_version >= SETTINGS_VERSION {
            return false;
        }
        if self.settings_version < 2 && self.parallel_downloads == 8 {
            self.parallel_downloads = DEFAULT_PARALLEL_DOWNLOADS;
        }
        self.settings_version = SETTINGS_VERSION;
        true
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            // C:\Zirtola Games on Windows, ~/.local/share/ZirtolaGames on Linux (paths.rs)
            library_dir: crate::paths::default_library(),
            parallel_downloads: DEFAULT_PARALLEL_DOWNLOADS,
            settings_version: SETTINGS_VERSION,
            // Updates are offered with their changelog (Update now / Later)
            // unless the player turns these on. Required updates can't wait.
            auto_update_launcher: false,
            auto_update_games: false,
            share_hardware_info: true,
            offer_crash_reports: true,
            assistant_share: true,
        }
    }
}

pub struct Session {
    pub tokens: Tokens,
    pub me: Me,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    Install,
    Update,
    Verify,
    Uninstall,
}

pub struct Job {
    pub kind: JobKind,
    pub cancel: CancellationToken,
}

pub struct AppState {
    pub api: ApiClient,
    pub dl_http: reqwest::Client,
    pub data_dir: PathBuf,
    pub config: RwLock<Option<ServiceConfig>>,
    pub keys: RwLock<TrustedKeys>,
    pub session: Mutex<Option<Session>>,
    pub registry: Mutex<Registry>,
    pub settings: Mutex<Settings>,
    pub jobs: std::sync::Mutex<HashMap<String, Job>>,
    pub login_cancel: std::sync::Mutex<Option<CancellationToken>>,
    /// The running sign-in: where a pasted callback address goes, and the link it shows.
    pub login_paste: std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<String>>>,
    pub login_link: std::sync::Mutex<Option<crate::auth::SignInLink>>,
    /// Crash reports waiting for the player's decision, by id.
    pub crashes: std::sync::Mutex<HashMap<String, crate::crash::CrashCandidate>>,
    /// Last collected hardware report (for the device label and Settings).
    pub hardware: std::sync::Mutex<Option<crate::hardware::HardwareReport>>,
}

/// Text for the player in their language (docs/localization.md): a key from `ui/src/i18n/en.ts` and the values
/// for its `{placeholders}`. It travels next to the English text, which stays what the logs show and what the UI
/// shows when it doesn't know the key (an older or newer UI).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Msg {
    pub key: &'static str,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub vars: BTreeMap<&'static str, MsgVar>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum MsgVar {
    /// Shown as it is (a drive, a version, a path, a GPU name, Windows' own error text).
    Text(String),
    /// A size, formatted by the UI in the player's language.
    Bytes { bytes: u64 },
    /// Another message, translated too.
    Msg(Msg),
}

impl Msg {
    pub fn new(key: &'static str) -> Self {
        Msg { key, vars: BTreeMap::new() }
    }

    pub fn var(mut self, name: &'static str, value: impl ToString) -> Self {
        self.vars.insert(name, MsgVar::Text(value.to_string()));
        self
    }

    pub fn bytes(mut self, name: &'static str, bytes: u64) -> Self {
        self.vars.insert(name, MsgVar::Bytes { bytes });
        self
    }

    pub fn msg(mut self, name: &'static str, m: Msg) -> Self {
        self.vars.insert(name, MsgVar::Msg(m));
        self
    }
}

#[derive(Debug, Serialize)]
pub struct CmdError {
    pub code: String,
    /// English, for the log and as the UI's fallback.
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
    /// The same message for the player's language.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub msg: Option<Msg>,
}

impl CmdError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        CmdError {
            code: code.into(),
            message: message.into(),
            details: None,
            msg: None,
        }
    }

    /// With a key for the UI; `message` stays the English.
    pub fn with_msg(mut self, msg: Msg) -> Self {
        self.msg = Some(msg);
        self
    }
}

impl From<anyhow::Error> for CmdError {
    fn from(e: anyhow::Error) -> Self {
        if let Some(api) = e.downcast_ref::<ApiError>() {
            return CmdError { msg: api_msg(api), ..CmdError::new(api.code(), api.to_string()) };
        }
        CmdError::new("error", format!("{e:#}"))
    }
}

/// The website's own error texts stay as the website sends them; only "can't reach it" is ours.
fn api_msg(e: &ApiError) -> Option<Msg> {
    match e {
        ApiError::Network(inner) => Some(Msg::new("err.network").var("error", inner)),
        _ => None,
    }
}

impl From<ApiError> for CmdError {
    fn from(e: ApiError) -> Self {
        let details = match &e {
            ApiError::Api { details, .. } => details.clone(),
            _ => None,
        };
        CmdError {
            details,
            msg: api_msg(&e),
            ..CmdError::new(e.code(), e.to_string())
        }
    }
}

impl From<std::io::Error> for CmdError {
    fn from(e: std::io::Error) -> Self {
        CmdError::new("io_error", e.to_string())
    }
}

pub type CmdResult<T> = Result<T, CmdError>;

fn session_ended() -> CmdError {
    CmdError::new("signed_out", "Your session ended. Please sign in again.").with_msg(Msg::new("err.sessionEnded"))
}

impl AppState {
    pub fn new(data_dir: PathBuf) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&data_dir)?;
        let api = ApiClient::new(&api_base())?;
        let dl_http = reqwest::Client::builder()
            .user_agent(zirtola_core::api::USER_AGENT)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(32)
            .build()?;
        let mut settings: Settings = std::fs::read(data_dir.join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if settings.migrate() && data_dir.join("settings.json").is_file() {
            let _ = std::fs::write(data_dir.join("settings.json"), serde_json::to_vec_pretty(&settings).unwrap_or_default());
        }
        Ok(AppState {
            api,
            dl_http,
            registry: Mutex::new(Registry::load(&data_dir.join("installs.json"))),
            settings: Mutex::new(settings),
            data_dir,
            config: RwLock::new(None),
            keys: RwLock::new(TrustedKeys::from_json(PINNED_KEYS)?),
            session: Mutex::new(None),
            jobs: std::sync::Mutex::new(HashMap::new()),
            login_cancel: std::sync::Mutex::new(None),
            login_paste: std::sync::Mutex::new(None),
            login_link: std::sync::Mutex::new(None),
            crashes: std::sync::Mutex::new(HashMap::new()),
            hardware: std::sync::Mutex::new(None),
        })
    }

    pub async fn save_settings(&self) -> std::io::Result<()> {
        let s = self.settings.lock().await.clone();
        std::fs::write(
            self.data_dir.join("settings.json"),
            serde_json::to_vec_pretty(&s).unwrap_or_default(),
        )
    }

    /// Service configuration (OAuth endpoints etc.), fetched once. In dev mode
    /// this also trusts the signing keys a loopback API publishes.
    pub async fn config(&self) -> Result<ServiceConfig, CmdError> {
        if let Some(c) = self.config.read().await.clone() {
            return Ok(c);
        }
        let cfg = self.api.config().await?;
        if dev_mode() && self.api.is_loopback() {
            match self.api.keys().await {
                Ok(set) => {
                    let mut k = self.keys.write().await;
                    if let Err(e) = k.add_set(&set) {
                        log::warn!("ignoring dev keys: {e}");
                    }
                }
                Err(e) => log::warn!("could not fetch dev keys: {e}"),
            }
        }
        *self.config.write().await = Some(cfg.clone());
        Ok(cfg)
    }

    /// A valid access token, refreshing it if needed.
    pub async fn access_token(&self) -> Result<String, CmdError> {
        self.access_token_inner(false).await
    }

    pub async fn access_token_inner(&self, force_refresh: bool) -> Result<String, CmdError> {
        let cfg = self.config().await?;
        let mut guard = self.session.lock().await;
        let Some(sess) = guard.as_mut() else {
            return Err(CmdError::new("signed_out", "Please sign in.").with_msg(Msg::new("err.signIn")));
        };
        if !force_refresh && sess.tokens.expires_at > Instant::now() + Duration::from_secs(60) {
            return Ok(sess.tokens.access_token.clone());
        }
        let Some(rt) = sess.tokens.refresh_token.clone() else {
            *guard = None;
            return Err(session_ended());
        };
        match auth::refresh(&self.api, &cfg, &rt).await {
            Ok(t) => {
                if let Some(new_rt) = &t.refresh_token {
                    if *new_rt != rt {
                        auth::store_refresh_token(self.api.base(), new_rt);
                    }
                }
                sess.tokens = t;
                Ok(sess.tokens.access_token.clone())
            }
            Err(e) if e.status() == Some(400) || e.status() == Some(401) => {
                *guard = None;
                auth::clear_refresh_token(self.api.base());
                Err(session_ended())
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Run an authenticated API call, refreshing the token once on 401.
    pub async fn authed<T, F, Fut>(&self, f: F) -> Result<T, CmdError>
    where
        F: Fn(String) -> Fut,
        Fut: std::future::Future<Output = Result<T, ApiError>>,
    {
        let at = self.access_token().await?;
        match f(at).await {
            Err(e) if e.is_unauthorized() => {
                let at = self.access_token_inner(true).await?;
                Ok(f(at).await?)
            }
            r => Ok(r?),
        }
    }

    /// Try to restore a session from the stored refresh token.
    pub async fn restore_session(&self) -> Result<Option<Me>, CmdError> {
        if let Some(s) = self.session.lock().await.as_ref() {
            return Ok(Some(s.me.clone()));
        }
        let Some(rt) = auth::load_refresh_token(self.api.base()) else {
            return Ok(None);
        };
        let cfg = self.config().await?;
        let tokens = match auth::refresh(&self.api, &cfg, &rt).await {
            Ok(t) => t,
            Err(e) if e.status() == Some(400) || e.status() == Some(401) => {
                auth::clear_refresh_token(self.api.base());
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        };
        self.start_session(tokens).await.map(Some)
    }

    pub async fn start_session(&self, tokens: Tokens) -> Result<Me, CmdError> {
        let me = self.api.me(&tokens.access_token).await?;
        if let Some(rt) = &tokens.refresh_token {
            auth::store_refresh_token(self.api.base(), rt);
        }
        *self.session.lock().await = Some(Session {
            tokens,
            me: me.clone(),
        });
        Ok(me)
    }

    /// Device id for licence activations: a salted hash of stable hardware ids
    /// (the motherboard's SMBIOS UUID, else Windows' MachineGuid), so it stays
    /// the same when the launcher is reinstalled or Windows updates. The raw
    /// ids never leave the PC. Falls back to a random id saved on disk.
    pub fn device_id(&self) -> String {
        if let Some(id) = crate::hardware::stable_device_id() {
            return id;
        }
        let path = self.data_dir.join("device-id");
        if let Ok(id) = std::fs::read_to_string(&path) {
            let id = id.trim().to_string();
            if id.len() >= 16 {
                return id;
            }
        }
        use rand::RngCore;
        let mut buf = [0u8; 24];
        rand::rngs::OsRng.fill_bytes(&mut buf);
        let id = zirtola_core::b64::encode_url(&buf);
        let _ = std::fs::write(&path, &id);
        id
    }

    /// Crash folders the player already decided about (sent or dismissed).
    pub fn crash_seen(&self) -> std::collections::HashSet<String> {
        crate::crash::read_seen(&self.data_dir)
    }

    pub fn mark_crash_seen(&self, key: &str) {
        crate::crash::add_seen(&self.data_dir, key)
    }

    /// Non-identifying device label for the activations list ("Windows 11 Pro · RTX 3070").
    pub fn device_label(&self) -> String {
        self.hardware
            .lock()
            .unwrap()
            .as_ref()
            .map(|h| h.label())
            .unwrap_or_else(|| "Windows PC".into())
    }

    pub fn job_running(&self, game_id: &str) -> Option<JobKind> {
        self.jobs.lock().unwrap().get(game_id).map(|j| j.kind)
    }
}

/// For tests: a message's English from `ui/src/i18n/en.ts` with its values filled in, so a test can check that the
/// key says what the English text sent next to it says (and that the key exists).
#[cfg(test)]
mod settings_migration_tests {
    use super::*;

    fn read(json: &str) -> Settings {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn old_default_of_eight_moves_to_thirty_two_once() {
        let mut s = read(r#"{"parallel_downloads": 8, "auto_update_games": true}"#);
        assert_eq!(s.settings_version, 0);
        assert!(s.migrate());
        assert_eq!(s.parallel_downloads, 32);
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        assert!(s.auto_update_games, "other settings are kept");
        // once only: a player who sets 8 again after the move keeps it
        s.parallel_downloads = 8;
        assert!(!s.migrate());
        assert_eq!(s.parallel_downloads, 8);
    }

    #[test]
    fn a_chosen_number_stays() {
        for n in [1usize, 4, 12, 16] {
            let mut s = read(&format!(r#"{{"parallel_downloads": {n}}}"#));
            assert!(s.migrate());
            assert_eq!(s.parallel_downloads, n);
        }
    }

    #[test]
    fn new_and_current_settings_need_nothing() {
        let mut d = Settings::default();
        assert_eq!(d.parallel_downloads, 32);
        assert!(!d.migrate());
        let mut cur = read(r#"{"parallel_downloads": 8, "settings_version": 2}"#);
        assert!(!cur.migrate());
        assert_eq!(cur.parallel_downloads, 8);
        // a file with no parallel_downloads at all takes the new default
        let mut empty = read("{}");
        empty.migrate();
        assert_eq!(empty.parallel_downloads, 32);
    }
}

#[cfg(test)]
pub mod msg_test {
    use super::{Msg, MsgVar};
    use std::collections::HashMap;
    use std::sync::OnceLock;

    fn en() -> &'static HashMap<String, String> {
        static EN: OnceLock<HashMap<String, String>> = OnceLock::new();
        EN.get_or_init(|| {
            let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/src/i18n/en.ts")).expect("read en.ts");
            src.lines()
                .filter_map(|l| {
                    let (k, v) = l.trim().strip_prefix('"')?.split_once("\": \"")?;
                    let v = v.strip_suffix("\",")?;
                    Some((k.to_string(), v.replace("\\\"", "\"").replace("\\\\", "\\")))
                })
                .collect()
        })
    }

    pub fn has_key(key: &str) -> bool {
        en().contains_key(key)
    }

    pub fn keys() -> impl Iterator<Item = &'static String> {
        en().keys()
    }

    /// Sizes as the Rust side writes them ("12.3 GB"); the UI formats them in the player's language.
    pub fn english(m: &Msg) -> String {
        let template = en().get(m.key).unwrap_or_else(|| panic!("{} is not in en.ts", m.key));
        let mut out = String::new();
        let mut rest = template.as_str();
        while let Some(open) = rest.find('{') {
            out.push_str(&rest[..open]);
            let close = rest[open..].find('}').map(|c| open + c).unwrap_or_else(|| panic!("{}: unclosed {{", m.key));
            let name = &rest[open + 1..close];
            let v = m.vars.get(name).unwrap_or_else(|| panic!("{}: no value for {{{name}}}", m.key));
            out.push_str(&match v {
                MsgVar::Text(s) => s.clone(),
                MsgVar::Bytes { bytes } => format!("{:.1} GB", *bytes as f64 / 1e9),
                MsgVar::Msg(inner) => english(inner),
            });
            rest = &rest[close + 1..];
        }
        out.push_str(rest);
        for name in m.vars.keys() {
            assert!(template.contains(&format!("{{{name}}}")), "{}: {{{name}}} is not in the English", m.key);
        }
        out
    }

    /// The key's English is exactly `text`.
    #[track_caller]
    pub fn assert_says(m: &Msg, text: &str) {
        assert_eq!(english(m), text, "{}", m.key);
    }
}

#[cfg(test)]
mod msg_tests {
    use super::*;
    use crate::state::msg_test::assert_says;

    #[test]
    fn errors_carry_their_key_next_to_the_english() {
        let e = CmdError::new("disk_full", "Not enough disk space: 12.3 GB needed, 2.5 GB free.")
            .with_msg(Msg::new("err.diskFull").bytes("needed", 12_345_000_000).bytes("free", 2_500_000_000));
        assert_says(e.msg.as_ref().unwrap(), &e.message);
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["message"], "Not enough disk space: 12.3 GB needed, 2.5 GB free.");
        assert_eq!(v["msg"], serde_json::json!({ "key": "err.diskFull", "vars": { "needed": { "bytes": 12_345_000_000u64 }, "free": { "bytes": 2_500_000_000u64 } } }));
        // nested messages and plain text values
        let m = Msg::new("err.launchBlocked").msg("title", Msg::new("lh.sac.title")).msg("message", Msg::new("lh.sac.message").var("exe", "G.exe"));
        assert_eq!(serde_json::to_value(&m).unwrap()["vars"]["message"], serde_json::json!({ "key": "lh.sac.message", "vars": { "exe": "G.exe" } }));
        // no key: no "msg" in the JSON (the UI shows the message), and a key without values has no "vars"
        assert!(serde_json::to_value(CmdError::new("x", "y")).unwrap().get("msg").is_none());
        assert!(serde_json::to_value(Msg::new("err.signIn")).unwrap().get("vars").is_none());
        assert_says(session_ended().msg.as_ref().unwrap(), &session_ended().message);
    }

    /// Every key the Rust side names (a string literal `"rq.…"`, `"lh.…"`, `"err.…"`, `"job.…"`) is in en.ts, so a
    /// typo shows up here rather than as English on a translated screen.
    #[test]
    fn every_key_in_the_rust_sources_is_in_en_ts() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        let mut seen = std::collections::BTreeSet::new();
        for f in std::fs::read_dir(dir).unwrap() {
            let path = f.unwrap().path();
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            for prefix in ["rq.", "lh.", "err.", "job."] {
                for (at, _) in src.match_indices(&format!("\"{prefix}")) {
                    let lit = src[at + 1..].split('"').next().unwrap_or_default();
                    if lit.len() > prefix.len() && lit.chars().all(|c| c.is_ascii_alphanumeric() || c == '.') {
                        assert!(crate::state::msg_test::has_key(lit), "{} names {lit}, which en.ts doesn't have", path.display());
                        seen.insert(lit.to_string());
                    }
                }
            }
        }
        assert!(seen.len() >= 100, "found only {} keys", seen.len());
        // and no Rust-side key in en.ts that nothing sends any more ("job." is shared with the UI's own keys)
        let unused: Vec<_> = crate::state::msg_test::keys().filter(|k| ["rq.", "lh.", "err."].iter().any(|p| k.starts_with(p)) && !seen.contains(*k)).collect();
        assert!(unused.is_empty(), "en.ts keys no Rust code sends: {unused:?}");
    }
}
