//! The player assistant: game help for Dirt Digger owners, answered by zirtola.com
//! (`/api/launcher/v1/assistant`, see the website's docs/PLAYER_ASSISTANT.md).
//!
//! - **Chat history** lives on this PC, in the launcher's data folder (`%APPDATA%\<launcher>\assistant`, never the
//!   install folder), so it survives launcher and game updates and reinstalls. One folder per signed-in account (a
//!   hash of the account id), one JSON file per chat, a versioned format with migration; a file that can't be read is
//!   skipped (left where it is), never fatal. Capped at `MAX_CHATS` chats and `MAX_TOTAL_BYTES` per account (the
//!   oldest go first) and `MAX_MESSAGES` per chat.
//! - **Only the last few exchanges** (`RESEND_EXCHANGES`) are sent with a new question; the website keeps no transcript.
//! - **Context** the player can switch off ("uses your stats and controls"): the installed version and channel, whether
//!   the last session crashed, and the player's `Controls.json` changes from the defaults.
//! - **Streaming**: the reply arrives as `assistant-event` events (`meta`, `delta`, `done`, `error`) for the chat.

use crate::state::{AppState, CmdError, CmdResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Emitter, Manager, State};

pub const FORMAT_VERSION: u32 = 1;
pub const MAX_CHATS: usize = 200;
pub const MAX_TOTAL_BYTES: u64 = 5 * 1024 * 1024;
pub const MAX_MESSAGES: usize = 400;
pub const MAX_TEXT: usize = 20_000;
pub const RESEND_EXCHANGES: usize = 4;
const MAX_CONTROLS_BYTES: usize = 6_000;
pub const EVENT: &str = "assistant-event";

// ---------------------------------------------------------------- the stored format

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatMessage {
    /// "user" or "assistant".
    pub role: String,
    pub text: String,
    /// RFC 3339.
    pub at: String,
    /// The website's outcome for an answer ("answered", "unsure", "declined", "cut_off").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Chat {
    pub version: u32,
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub messages: Vec<ChatMessage>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    pub updated_at: String,
    pub messages: usize,
    pub preview: String,
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

pub fn valid_chat_id(id: &str) -> bool {
    (8..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn new_chat_id() -> String {
    let r: u64 = rand::random();
    format!("{}-{:012x}", chrono::Utc::now().format("%Y%m%d%H%M%S"), r & 0xffff_ffff_ffff)
}

pub fn title_from(question: &str) -> String {
    let line = question.lines().find(|l| !l.trim().is_empty()).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return "New chat".into();
    }
    if line.chars().count() > 60 {
        format!("{}…", line.chars().take(57).collect::<String>().trim_end())
    } else {
        line
    }
}

/// Reads a chat file in any known format: version 1 as is; files from before the format had a version
/// (`{ id, title?, created?, turns: [{ q, a, at }] }` or `{ id, messages }`) are migrated. A newer version than this
/// launcher knows is an error (the file is skipped and left alone, so a downgrade never destroys it).
pub fn parse_chat(bytes: &[u8]) -> Result<Chat, String> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("not JSON: {e}"))?;
    migrate(v)
}

fn migrate(v: Value) -> Result<Chat, String> {
    let obj = v.as_object().ok_or("not an object")?;
    let version = obj.get("version").and_then(Value::as_u64).unwrap_or(0) as u32;
    if version > FORMAT_VERSION {
        return Err(format!("format {version} is newer than this launcher's {FORMAT_VERSION}"));
    }
    let id = obj.get("id").and_then(Value::as_str).filter(|s| valid_chat_id(s)).ok_or("no valid id")?.to_string();
    if version == FORMAT_VERSION {
        let c: Chat = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
        return Ok(c);
    }
    // version 0: before the format was versioned
    let mut messages = Vec::new();
    if let Some(turns) = obj.get("turns").and_then(Value::as_array) {
        for t in turns {
            let at = t.get("at").and_then(Value::as_str).unwrap_or("").to_string();
            if let Some(q) = t.get("q").and_then(Value::as_str) {
                messages.push(ChatMessage { role: "user".into(), text: q.into(), at: at.clone(), outcome: None });
            }
            if let Some(a) = t.get("a").and_then(Value::as_str) {
                messages.push(ChatMessage { role: "assistant".into(), text: a.into(), at, outcome: None });
            }
        }
    } else if let Some(ms) = obj.get("messages").and_then(Value::as_array) {
        for m in ms {
            let role = m.get("role").and_then(Value::as_str).unwrap_or("");
            let text = m.get("text").or_else(|| m.get("content")).and_then(Value::as_str).unwrap_or("");
            if (role == "user" || role == "assistant") && !text.is_empty() {
                messages.push(ChatMessage { role: role.into(), text: text.into(), at: m.get("at").and_then(Value::as_str).unwrap_or("").into(), outcome: None });
            }
        }
    } else {
        return Err("no messages".into());
    }
    let created = obj.get("created").or_else(|| obj.get("created_at")).and_then(Value::as_str).unwrap_or("").to_string();
    let title = obj
        .get("title")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| title_from(messages.first().map(|m| m.text.as_str()).unwrap_or("")));
    let updated = messages.last().map(|m| m.at.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| created.clone());
    Ok(Chat { version: FORMAT_VERSION, id, title, created_at: created, updated_at: updated, messages })
}

// ---------------------------------------------------------------- the store (one per account)

pub struct Store {
    dir: PathBuf,
}

pub fn account_folder(account_id: &str) -> String {
    let d = Sha256::digest(format!("zirtola-assistant:{account_id}").as_bytes());
    d.iter().take(10).map(|b| format!("{b:02x}")).collect()
}

impl Store {
    pub fn for_account(data_dir: &Path, account_id: &str) -> Self {
        Store { dir: data_dir.join("assistant").join(account_folder(account_id)) }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, id: &str) -> Option<PathBuf> {
        valid_chat_id(id).then(|| self.dir.join(format!("{id}.json")))
    }

    fn files(&self) -> Vec<(PathBuf, SystemTime, u64)> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return vec![];
        };
        rd.flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| {
                let md = e.metadata().ok()?;
                Some((e.path(), md.modified().unwrap_or(SystemTime::UNIX_EPOCH), md.len()))
            })
            .collect()
    }

    /// Every chat that can be read, newest first (unreadable files are skipped).
    pub fn all(&self) -> Vec<Chat> {
        let mut out: Vec<Chat> = self.files().into_iter().filter_map(|(p, _, _)| std::fs::read(&p).ok().and_then(|b| parse_chat(&b).ok())).collect();
        out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| b.id.cmp(&a.id)));
        out
    }

    pub fn list(&self) -> Vec<ChatSummary> {
        self.all().iter().map(summary).collect()
    }

    /// Chats whose title or any message contains every word of the query (case-insensitive).
    pub fn search(&self, query: &str) -> Vec<ChatSummary> {
        let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
        if words.is_empty() {
            return self.list();
        }
        self.all()
            .iter()
            .filter(|c| {
                let hay = format!("{}\n{}", c.title, c.messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n")).to_lowercase();
                words.iter().all(|w| hay.contains(w))
            })
            .map(summary)
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<Chat> {
        let p = self.path(id)?;
        parse_chat(&std::fs::read(p).ok()?).ok()
    }

    /// Writes the chat (trimmed to MAX_MESSAGES, each text to MAX_TEXT), then keeps the account under its caps.
    pub fn save(&self, chat: &mut Chat) -> std::io::Result<()> {
        let p = self.path(&chat.id).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad chat id"))?;
        chat.version = FORMAT_VERSION;
        for m in chat.messages.iter_mut() {
            m.text = clip(&m.text, MAX_TEXT);
        }
        if chat.messages.len() > MAX_MESSAGES {
            let cut = chat.messages.len() - MAX_MESSAGES;
            chat.messages.drain(..cut);
        }
        std::fs::create_dir_all(&self.dir)?;
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(chat).unwrap_or_default())?;
        std::fs::rename(&tmp, &p)?;
        self.enforce_caps(&chat.id);
        Ok(())
    }

    fn enforce_caps(&self, keep: &str) {
        let mut files = self.files();
        files.sort_by_key(|(_, t, _)| *t); // oldest first
        let mut total: u64 = files.iter().map(|(_, _, n)| n).sum();
        let mut count = files.len();
        for (p, _, n) in files {
            if count <= MAX_CHATS && total <= MAX_TOTAL_BYTES {
                break;
            }
            if p.file_stem().is_some_and(|s| s == keep) {
                continue;
            }
            if std::fs::remove_file(&p).is_ok() {
                count -= 1;
                total = total.saturating_sub(n);
            }
        }
    }

    pub fn delete(&self, id: &str) -> std::io::Result<bool> {
        let Some(p) = self.path(id) else {
            return Ok(false);
        };
        match std::fs::remove_file(p) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Deletes every chat of this account (files this launcher can't read are left).
    pub fn clear(&self) -> std::io::Result<usize> {
        let mut n = 0;
        for (p, _, _) in self.files() {
            if std::fs::read(&p).ok().and_then(|b| parse_chat(&b).ok()).is_some() && std::fs::remove_file(&p).is_ok() {
                n += 1;
            }
        }
        Ok(n)
    }
}

fn summary(c: &Chat) -> ChatSummary {
    let preview = c.messages.iter().rev().find(|m| m.role == "assistant").or(c.messages.last()).map(|m| m.text.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
    ChatSummary { id: c.id.clone(), title: c.title.clone(), updated_at: c.updated_at.clone(), messages: c.messages.len(), preview: preview.chars().take(120).collect() }
}

/// The last RESEND_EXCHANGES answered exchanges before the new question, text only, oldest first.
pub fn history_for_request(messages: &[ChatMessage]) -> Vec<Value> {
    let mut pairs: Vec<(&ChatMessage, &ChatMessage)> = Vec::new();
    let mut i = 0;
    while i + 1 < messages.len() {
        if messages[i].role == "user" && messages[i + 1].role == "assistant" && !messages[i + 1].text.trim().is_empty() {
            pairs.push((&messages[i], &messages[i + 1]));
            i += 2;
        } else {
            i += 1; // an unanswered question (the request failed) isn't resent
        }
    }
    let start = pairs.len().saturating_sub(RESEND_EXCHANGES);
    pairs[start..]
        .iter()
        .flat_map(|(q, a)| [json!({ "role": "user", "text": clip(&q.text, 3_000) }), json!({ "role": "assistant", "text": clip(&a.text, 3_000) })])
        .collect()
}

// ---------------------------------------------------------------- context the launcher attaches

/// The player's Controls.json reduced to what differs from the shipped defaults: per machine the pattern when not
/// ISO, swapped sticks, inverted axes, rebound keys and extra bindings. Tuning numbers and head tracking are left out.
pub fn compact_controls(v: &Value) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(machines) = v.get("machines").and_then(Value::as_object) {
        let mut ms = serde_json::Map::new();
        for (name, m) in machines {
            let mut o = serde_json::Map::new();
            if let Some(p) = m.get("pattern").and_then(Value::as_str) {
                if !p.eq_ignore_ascii_case("iso") {
                    o.insert("pattern".into(), json!(p));
                }
            }
            if m.get("swap_sticks").and_then(Value::as_bool) == Some(true) {
                o.insert("swap_sticks".into(), json!(true));
            }
            for k in ["invert", "invert_keys", "cab_invert"] {
                if let Some(a) = m.get(k).and_then(Value::as_array).filter(|a| !a.is_empty()) {
                    o.insert(k.into(), Value::Array(a.clone()));
                }
            }
            for k in ["keys", "extras", "shift"] {
                if let Some(a) = m.get(k).and_then(Value::as_object).filter(|a| !a.is_empty()) {
                    o.insert(k.into(), Value::Object(a.clone()));
                }
            }
            if !o.is_empty() {
                ms.insert(name.clone(), Value::Object(o));
            }
        }
        if !ms.is_empty() {
            out.insert("machines".into(), Value::Object(ms));
        }
    }
    if let Some(a) = v.get("shift_keys").and_then(Value::as_array).filter(|a| !a.is_empty()) {
        out.insert("shift_keys".into(), Value::Array(a.clone()));
    }
    let mut o = Value::Object(out);
    // keep it small: drop the largest machines' extras first, then cut
    if o.to_string().len() > MAX_CONTROLS_BYTES {
        if let Some(ms) = o.get_mut("machines").and_then(Value::as_object_mut) {
            for m in ms.values_mut() {
                if let Some(mo) = m.as_object_mut() {
                    mo.remove("extras");
                    mo.remove("shift");
                }
            }
        }
    }
    if o.to_string().len() > MAX_CONTROLS_BYTES {
        o = json!({ "note": "too many changes to send" });
    }
    o
}

/// Did the game's last session end in a crash? Yes when the newest crash folder is newer than the game's log file
/// was last written, less a margin (UE writes the crash folder as the process dies, the log just before).
pub fn crashed_last_session(log_written: Option<SystemTime>, newest_crash: Option<SystemTime>) -> bool {
    match (log_written, newest_crash) {
        (_, None) => false,
        (None, Some(_)) => false,
        (Some(log), Some(crash)) => crash + Duration::from_secs(120) >= log,
    }
}

/// What the launcher sends about this PC: installed version and channel, last session crashed, Controls.json changes.
async fn launcher_context(state: &AppState, game_id: &str, save_location: Option<&str>) -> Value {
    let rec = state.registry.lock().await.installs.get(game_id).cloned();
    let mut ctx = serde_json::Map::new();
    if let Some(r) = &rec {
        if let Some(v) = &r.version {
            ctx.insert("installed_version".into(), json!(v));
        }
        ctx.insert("branch".into(), json!(r.branch));
        if let Ok(Some((_, m))) = zirtola_core::install::installed_manifest(&r.path) {
            let roots = crate::crash::crash_roots(&r.path, &m);
            let newest = crate::crash::list_crash_dirs(&roots).into_iter().next();
            let log = crate::crash::game_log_since(&r.path, &m, SystemTime::UNIX_EPOCH).and_then(|p| std::fs::metadata(p).and_then(|md| md.modified()).ok());
            let crashed = crashed_last_session(log, newest.as_ref().map(|(_, t)| *t));
            ctx.insert("last_session_crashed".into(), json!(crashed));
            if crashed {
                if let Some((_, t)) = newest {
                    ctx.insert("last_crash_at".into(), json!(chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)));
                }
            }
        }
    }
    let loc = save_location.filter(|s| !s.trim().is_empty()).unwrap_or(r"%LOCALAPPDATA%\GranitePit\Saved");
    if let Ok(dir) = crate::saves::resolve_save_dir(loc) {
        if let Some(c) = std::fs::read(dir.join("SaveGames").join("Controls.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
            ctx.insert("controls".into(), compact_controls(&c));
        }
    }
    Value::Object(ctx)
}

// ---------------------------------------------------------------- server-sent events

/// Splits a text/event-stream into (event, data) pairs as chunks arrive.
#[derive(Default)]
pub struct SseParser {
    buf: String,
}

impl SseParser {
    pub fn push(&mut self, chunk: &str) -> Vec<(String, String)> {
        self.buf.push_str(&chunk.replace("\r\n", "\n"));
        let mut out = Vec::new();
        while let Some(end) = self.buf.find("\n\n") {
            let block: String = self.buf.drain(..end + 2).collect();
            let mut event = String::from("message");
            let mut data = Vec::new();
            for line in block.lines() {
                if let Some(v) = line.strip_prefix("event:") {
                    event = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("data:") {
                    data.push(v.strip_prefix(' ').unwrap_or(v).to_string());
                }
            }
            if !data.is_empty() {
                out.push((event, data.join("\n")));
            }
        }
        out
    }
}

// ---------------------------------------------------------------- commands

async fn store(state: &AppState) -> CmdResult<Store> {
    let guard = state.session.lock().await;
    let s = guard.as_ref().ok_or_else(|| CmdError::new("not_signed_in", "Sign in to use the assistant."))?;
    Ok(Store::for_account(&state.data_dir, &s.me.id))
}

/// Whether the assistant can answer this account, and today's allowance (GET /v1/assistant).
#[tauri::command]
pub async fn assistant_status(state: State<'_, AppState>) -> CmdResult<Value> {
    state
        .authed(|at| {
            let api = state.api.clone();
            async move { api.assistant_status(&at).await }
        })
        .await
}

#[tauri::command]
pub async fn assistant_chats(state: State<'_, AppState>, query: Option<String>) -> CmdResult<Vec<ChatSummary>> {
    let st = store(&state).await?;
    Ok(match query.as_deref().map(str::trim) {
        Some(q) if !q.is_empty() => st.search(q),
        _ => st.list(),
    })
}

#[tauri::command]
pub async fn assistant_chat(state: State<'_, AppState>, id: String) -> CmdResult<Chat> {
    store(&state).await?.get(&id).ok_or_else(|| CmdError::new("not_found", "That chat is no longer on this PC."))
}

#[tauri::command]
pub async fn assistant_delete_chat(state: State<'_, AppState>, id: String) -> CmdResult<bool> {
    Ok(store(&state).await?.delete(&id)?)
}

#[tauri::command]
pub async fn assistant_clear(state: State<'_, AppState>) -> CmdResult<usize> {
    Ok(store(&state).await?.clear()?)
}

#[derive(Serialize)]
pub struct SendStarted {
    pub chat_id: String,
}

/// Saves the question, then streams the answer as `assistant-event` events and saves it when it's done.
#[tauri::command]
pub async fn assistant_send(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: Option<String>,
    question: String,
    share: bool,
    game_id: Option<String>,
    save_location: Option<String>,
) -> CmdResult<SendStarted> {
    let question = question.trim().to_string();
    if question.is_empty() {
        return Err(CmdError::new("bad_request", "Type a question."));
    }
    let st = store(&state).await?;
    let mut chat = match chat_id.as_deref().filter(|id| valid_chat_id(id)).and_then(|id| st.get(id)) {
        Some(c) => c,
        None => {
            let t = now();
            Chat { version: FORMAT_VERSION, id: new_chat_id(), title: title_from(&question), created_at: t.clone(), updated_at: t, messages: vec![] }
        }
    };
    let history = history_for_request(&chat.messages);
    chat.messages.push(ChatMessage { role: "user".into(), text: question.clone(), at: now(), outcome: None });
    chat.updated_at = now();
    st.save(&mut chat)?;
    let id = chat.id.clone();
    let game = game_id.filter(|g| zirtola_core::install::valid_game_id(g)).unwrap_or_else(|| "dirt-simulator".into());
    let launcher = if share { Some(launcher_context(&state, &game, save_location.as_deref()).await) } else { None };
    let mut body = json!({ "question": question, "history": history, "share": share });
    if let Some(l) = launcher {
        body["launcher"] = l;
    }

    let handle = app.clone();
    let chat_id = id.clone();
    tauri::async_runtime::spawn(async move {
        let state = handle.state::<AppState>();
        let emit = |payload: Value| {
            let _ = handle.emit(EVENT, payload);
        };
        let resp = match state
            .authed(|at| {
                let api = state.api.clone();
                let body = body.clone();
                async move { api.assistant_ask(&at, &body).await }
            })
            .await
        {
            Ok(r) => r,
            Err(e) => {
                let store_url = e.details.as_ref().and_then(|d| d.get("store_url")).cloned().unwrap_or(Value::Null);
                // assistant_disabled: the admin's note (the reason the Assistant page shows under the banner)
                let note = e.details.as_ref().and_then(|d| d.get("note")).cloned().unwrap_or(Value::Null);
                emit(json!({ "chat_id": chat_id, "kind": "error", "code": e.code, "message": e.message, "store_url": store_url, "note": note }));
                return;
            }
        };
        use futures::StreamExt;
        let mut stream = resp.bytes_stream();
        let mut sse = SseParser::default();
        let mut text = String::new();
        let mut outcome: Option<String> = None;
        let mut failed: Option<(String, String)> = None;
        while let Some(chunk) = stream.next().await {
            let Ok(bytes) = chunk else {
                failed = Some(("assistant_unavailable".into(), "The assistant is unavailable right now.".into()));
                break;
            };
            for (event, data) in sse.push(&String::from_utf8_lossy(&bytes)) {
                let d: Value = serde_json::from_str(&data).unwrap_or(Value::Null);
                match event.as_str() {
                    "meta" => emit(json!({ "chat_id": chat_id, "kind": "meta", "limit": d.get("limit"), "remaining": d.get("remaining") })),
                    "delta" => {
                        let t = d.get("text").and_then(Value::as_str).unwrap_or("");
                        text.push_str(t);
                        emit(json!({ "chat_id": chat_id, "kind": "delta", "text": t }));
                    }
                    "done" => {
                        outcome = d.get("outcome").and_then(Value::as_str).map(str::to_string);
                        emit(json!({ "chat_id": chat_id, "kind": "done", "outcome": outcome, "remaining": d.get("remaining") }));
                    }
                    "error" => {
                        failed = Some((
                            d.get("error").and_then(Value::as_str).unwrap_or("assistant_unavailable").into(),
                            d.get("message").and_then(Value::as_str).unwrap_or("The assistant is unavailable right now.").into(),
                        ));
                    }
                    _ => {}
                }
            }
        }
        if outcome.is_none() && failed.is_none() {
            failed = Some(("assistant_unavailable".into(), "The assistant is unavailable right now.".into()));
        }
        if !text.trim().is_empty() {
            if let Ok(st) = store(&state).await {
                if let Some(mut c) = st.get(&chat_id) {
                    c.messages.push(ChatMessage { role: "assistant".into(), text: text.clone(), at: now(), outcome: outcome.clone().or(Some("error".into())) });
                    c.updated_at = now();
                    let _ = st.save(&mut c);
                }
            }
        }
        if let Some((code, message)) = failed {
            emit(json!({ "chat_id": chat_id, "kind": "error", "code": code, "message": message, "partial": !text.is_empty() }));
        }
    });
    Ok(SendStarted { chat_id: id })
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("zl-assistant-{name}-{}", rand::random::<u32>()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn chat(id: &str, title: &str, msgs: &[(&str, &str)]) -> Chat {
        Chat {
            version: FORMAT_VERSION,
            id: id.into(),
            title: title.into(),
            created_at: "2026-11-27T10:00:00Z".into(),
            updated_at: "2026-11-27T10:00:00Z".into(),
            messages: msgs.iter().map(|(r, t)| ChatMessage { role: (*r).into(), text: (*t).into(), at: "2026-11-27T10:00:00Z".into(), outcome: None }).collect(),
        }
    }

    #[test]
    fn chats_are_kept_per_account_and_listed_newest_first() {
        let d = tmp("accounts");
        let a = Store::for_account(&d, "acct-a");
        let b = Store::for_account(&d, "acct-b");
        assert_ne!(a.dir(), b.dir());
        assert!(a.dir().starts_with(d.join("assistant")));
        let mut c1 = chat("20261127100000-aaaaaaaaaaaa", "Dozer", &[("user", "How do I lift the blade?"), ("assistant", "Right stick back / I.")]);
        let mut c2 = chat("20261127110000-bbbbbbbbbbbb", "Gold", &[("user", "Where is the gold room?")]);
        c2.updated_at = "2026-11-27T11:00:00Z".into();
        a.save(&mut c1).unwrap();
        a.save(&mut c2).unwrap();
        assert_eq!(a.list().iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["Gold", "Dozer"]);
        assert!(b.list().is_empty(), "another account sees none of them");
        assert_eq!(a.get(&c1.id).unwrap(), c1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn search_delete_and_clear() {
        let d = tmp("search");
        let s = Store::for_account(&d, "acct");
        s.save(&mut chat("20261127100000-aaaaaaaaaaaa", "Dozer blade", &[("user", "lift the blade"), ("assistant", "Use the right stick.")])).unwrap();
        s.save(&mut chat("20261127100001-bbbbbbbbbbbb", "Trommel water", &[("user", "NO WATER on the trommel"), ("assistant", "Tank within 15 m.")])).unwrap();
        assert_eq!(s.search("TANK 15").len(), 1);
        assert_eq!(s.search("right stick")[0].title, "Dozer blade");
        assert_eq!(s.search("nothing like this").len(), 0);
        assert_eq!(s.search("  ").len(), 2);
        assert!(s.delete("20261127100000-aaaaaaaaaaaa").unwrap());
        assert!(!s.delete("20261127100000-aaaaaaaaaaaa").unwrap());
        assert!(!s.delete("../../settings").unwrap(), "only chat ids");
        assert_eq!(s.clear().unwrap(), 1);
        assert!(s.list().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn corrupt_and_newer_files_are_skipped_and_left_alone() {
        let d = tmp("corrupt");
        let s = Store::for_account(&d, "acct");
        s.save(&mut chat("20261127100000-aaaaaaaaaaaa", "Good", &[("user", "q"), ("assistant", "a")])).unwrap();
        std::fs::write(s.dir().join("20261127100001-bbbbbbbbbbbb.json"), b"{ not json").unwrap();
        std::fs::write(s.dir().join("20261127100002-cccccccccccc.json"), br#"{"version": 99, "id": "20261127100002-cccccccccccc", "future": true}"#).unwrap();
        std::fs::write(s.dir().join("20261127100003-dddddddddddd.json"), b"").unwrap();
        assert_eq!(s.list().len(), 1);
        assert_eq!(s.clear().unwrap(), 1);
        assert!(s.dir().join("20261127100002-cccccccccccc.json").exists(), "a newer launcher's chat isn't deleted");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn unversioned_files_are_migrated() {
        let old = br#"{"id": "20261101090000-abcdefabcdef", "created": "2026-11-01T09:00:00Z", "turns": [{"q": "How do I tip the truck?", "a": "Hold the hoist.", "at": "2026-11-01T09:00:05Z"}]}"#;
        let c = parse_chat(old).unwrap();
        assert_eq!(c.version, FORMAT_VERSION);
        assert_eq!(c.title, "How do I tip the truck?");
        assert_eq!(c.messages.len(), 2);
        assert_eq!(c.messages[1].role, "assistant");
        assert_eq!(c.updated_at, "2026-11-01T09:00:05Z");
        let other = br#"{"id": "20261101090000-abcdefabcdef", "messages": [{"role": "user", "content": "hi"}, {"role": "system", "content": "x"}]}"#;
        assert_eq!(parse_chat(other).unwrap().messages.len(), 1);
        assert!(parse_chat(br#"{"id": "BAD ID", "turns": []}"#).is_err());
        assert!(parse_chat(br#"[1,2]"#).is_err());
    }

    #[test]
    fn caps_trim_messages_and_drop_the_oldest_chats() {
        let d = tmp("caps");
        let s = Store::for_account(&d, "acct");
        let msgs: Vec<(&str, &str)> = (0..MAX_MESSAGES + 10).map(|i| if i % 2 == 0 { ("user", "q") } else { ("assistant", "a") }).collect();
        let mut big = chat("20261127100000-aaaaaaaaaaaa", "Long", &msgs);
        big.messages[MAX_MESSAGES + 9].text = "x".repeat(MAX_TEXT * 2);
        s.save(&mut big).unwrap();
        let back = s.get(&big.id).unwrap();
        assert_eq!(back.messages.len(), MAX_MESSAGES);
        assert_eq!(back.messages.last().unwrap().text.len(), MAX_TEXT);
        for i in 0..(MAX_CHATS + 5) {
            s.save(&mut chat(&format!("20261127{:06}-bbbbbbbbbbbb", i), "c", &[("user", "q")])).unwrap();
        }
        assert!(s.list().len() <= MAX_CHATS);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_the_last_answered_exchanges_are_resent() {
        let mut msgs = Vec::new();
        for i in 0..10 {
            msgs.push(ChatMessage { role: "user".into(), text: format!("q{i}"), at: String::new(), outcome: None });
            if i != 7 {
                msgs.push(ChatMessage { role: "assistant".into(), text: format!("a{i}"), at: String::new(), outcome: None });
            }
        }
        let h = history_for_request(&msgs);
        assert_eq!(h.len(), RESEND_EXCHANGES * 2);
        assert_eq!(h[0]["text"], "q5");
        assert_eq!(h[0]["role"], "user");
        assert!(!h.iter().any(|m| m["text"] == "q7"), "the unanswered question isn't resent");
        assert_eq!(h.last().unwrap()["text"], "a9");
    }

    #[test]
    fn controls_json_is_reduced_to_the_players_changes() {
        let v: Value = serde_json::from_str(
            r#"{"version":2,"machines":{"excavator":{"pattern":"sae","swap_sticks":false,"dead_zone":0.02,"invert":[],"keys":{},"extras":{}},
                "loader":{"pattern":"iso","invert":["IA_LdBucket"],"keys":{"IA_LdLift":{"key":"Gamepad_LeftY","scale":1}},"gains":{"x":1}},
                "dozer":{"pattern":"iso","invert":[],"keys":{}}},"mouse":{"sensitivity":1},"headtrack":{"port":4242}}"#,
        )
        .unwrap();
        let c = compact_controls(&v);
        assert_eq!(
            c,
            json!({"machines": {"excavator": {"pattern": "sae"}, "loader": {"invert": ["IA_LdBucket"], "keys": {"IA_LdLift": {"key": "Gamepad_LeftY", "scale": 1}}}}})
        );
        assert_eq!(compact_controls(&json!({"version": 2})), json!({}));
    }

    #[test]
    fn last_session_crashed_reads_the_crash_folder_against_the_log() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        assert!(crashed_last_session(Some(t), Some(t - Duration::from_secs(30))), "crash folder at the end of the session");
        assert!(!crashed_last_session(Some(t), Some(t - Duration::from_secs(3_600))), "an older crash, then a clean session");
        assert!(!crashed_last_session(Some(t), None));
        assert!(!crashed_last_session(None, Some(t)));
    }

    #[test]
    fn sse_events_are_parsed_across_chunks() {
        let mut p = SseParser::default();
        assert!(p.push("event: meta\ndata: {\"limit\":20,").is_empty());
        let a = p.push("\"remaining\":19}\n\nevent: delta\r\ndata: {\"text\":\"Hi\"}\r\n\r\nevent: del");
        assert_eq!(a, vec![("meta".to_string(), r#"{"limit":20,"remaining":19}"#.to_string()), ("delta".to_string(), r#"{"text":"Hi"}"#.to_string())]);
        assert_eq!(p.push("ta\ndata: {\"text\":\" there\"}\n\n"), vec![("delta".to_string(), r#"{"text":" there"}"#.to_string())]);
    }

    #[test]
    fn titles_and_ids() {
        assert_eq!(title_from("  \n  How do I   dig?\nmore"), "How do I dig?");
        assert_eq!(title_from(""), "New chat");
        assert!(title_from(&"word ".repeat(40)).ends_with('…'));
        let id = new_chat_id();
        assert!(valid_chat_id(&id), "{id}");
        assert!(!valid_chat_id("..\\x"));
        assert!(!valid_chat_id("short"));
    }
}
