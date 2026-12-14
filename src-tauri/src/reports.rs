//! Hardware reports and crash reports: collection, the player's consent, upload.

use crate::crash::{self, CrashCandidate};
use crate::hardware::{self, HardwareReport};
use crate::state::{AppState, CmdError, CmdResult};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Emitter, Manager};
use zirtola_core::install;
use zirtola_core::manifest::Manifest;

// ---------------------------------------------------------------- hardware

pub async fn collect(app: &AppHandle) -> HardwareReport {
    let state = app.state::<AppState>();
    let lib = state.settings.lock().await.library_dir.clone();
    let displays = app
        .get_webview_window("main")
        .and_then(|w| w.available_monitors().ok())
        .unwrap_or_default()
        .into_iter()
        .map(|m| hardware::Display {
            width: m.size().width,
            height: m.size().height,
            scale: (m.scale_factor() * 100.0).round() / 100.0,
            refresh_hz: 0,
        })
        .collect();
    let version = app.package_info().version.to_string();
    let report =
        tauri::async_runtime::spawn_blocking(move || hardware::collect(displays, &lib, &version))
            .await
            .unwrap_or_else(|_| hardware::collect(vec![], Path::new("C:\\"), ""));
    *state.hardware.lock().unwrap() = Some(report.clone());
    report
}

#[derive(Serialize, Deserialize, Default)]
struct Sent {
    fingerprint: String,
    sent_at: i64,
    #[serde(default)]
    api_base: String,
}

/// Send the hardware report if sharing is on and it changed (or a week passed).
pub async fn report_hardware_if_needed(app: AppHandle) {
    let report = collect(&app).await;
    let state = app.state::<AppState>();
    if !state.settings.lock().await.share_hardware_info || state.session.lock().await.is_none() {
        return;
    }
    let path = state.data_dir.join("hardware-sent.json");
    let last: Sent = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let fp = report.fingerprint();
    let now = chrono::Utc::now().timestamp();
    let base = state.api.base().to_string();
    if last.fingerprint == fp && last.api_base == base && now - last.sent_at < 7 * 86_400 {
        return;
    }
    let mut body = serde_json::to_value(&report).unwrap_or_default();
    body["device_id"] = serde_json::Value::String(state.device_id());
    let res = state
        .authed(|at| {
            let api = state.api.clone();
            let body = body.clone();
            async move { api.post_hardware(&at, &body).await }
        })
        .await;
    match res {
        Ok(()) => {
            let _ = std::fs::write(
                &path,
                serde_json::to_vec(&Sent {
                    fingerprint: fp,
                    sent_at: now,
                    api_base: base,
                })
                .unwrap_or_default(),
            );
        }
        Err(e) => log::warn!("hardware report not sent: {}", e.message),
    }
}

// ---------------------------------------------------------------- crashes

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn candidate(
    m: &Manifest,
    title: &str,
    exit_code: Option<i32>,
    dir: Option<PathBuf>,
) -> CrashCandidate {
    let id = format!(
        "{}-{}",
        m.game_id,
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
    );
    let mut error = dir.as_deref().map(crash::error_message).unwrap_or_default();
    if dir.is_none() && exit_code == Some(crate::ue_launch::BOOTSTRAP_COULD_NOT_START) {
        // started through the bootstrap (the fallback), which could not start the game: Windows' code is lost
        error = crate::ue_launch::launch_help(crate::ue_launch::BOOTSTRAP_COULD_NOT_START, "", None).reason;
    }
    CrashCandidate {
        id,
        game_id: m.game_id.clone(),
        game_title: title.to_string(),
        game_version: m.version.clone(),
        build_id: m.build_id.clone(),
        exit_code,
        error,
        files: dir.as_deref().map(crash::files_of).unwrap_or_default(),
        detected_at: now_rfc3339(),
        launch_failed: false,
        dir,
        game_log: None,
    }
}

/// Windows refused to start the game: a report naming Windows' error code (as the exit code) and the reason, if
/// the player has crash reports offered. Returned for the launcher's "couldn't start" dialog to offer after its
/// advice.
pub async fn launch_failure(
    app: &AppHandle,
    m: &Manifest,
    title: &str,
    help: &crate::ue_launch::LaunchHelp,
) -> Option<CrashCandidate> {
    let state = app.state::<AppState>();
    if !state.settings.lock().await.offer_crash_reports {
        return None;
    }
    let mut c = candidate(m, title, Some(help.code), None);
    c.error = help.reason.clone();
    c.launch_failed = true;
    state.crashes.lock().unwrap().insert(c.id.clone(), c.clone());
    Some(c)
}

/// Wait for a game the launcher started; if it crashed, offer a report.
/// Also times the run for playtime when a player is signed in.
pub fn watch_game(
    app: AppHandle,
    mut child: std::process::Child,
    root: PathBuf,
    m: Manifest,
    title: String,
    user_id: Option<String>,
    play_session_id: String,
) {
    let tracker = user_id.map(|uid| {
        crate::playtime::start(app.clone(), uid, m.game_id.clone(), root.clone(), play_session_id)
    });
    let roots = crash::crash_roots(&root, &m);
    let before: std::collections::HashSet<String> = crash::list_crash_dirs(&roots)
        .into_iter()
        .map(|(p, _)| crash::seen_key(&p))
        .collect();
    let started = SystemTime::now();
    GAMES_RUNNING.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        let code = child.wait().ok().and_then(|s| {
            // (Linux: a game ended by a signal has no exit code; report it the way a shell does, 128 + signal)
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                s.code().or_else(|| s.signal().map(|sig| 128 + sig))
            }
            #[cfg(not(unix))]
            {
                s.code()
            }
        });
        if let Some(t) = tracker {
            t.finish();
        }
        let left = GAMES_RUNNING.fetch_sub(1, Ordering::SeqCst).saturating_sub(1);
        // Give UE's crash handler a moment to finish writing the folder.
        std::thread::sleep(Duration::from_secs(2));
        let state = app.state::<AppState>();
        let mut seen = state.crash_seen();
        seen.extend(before);
        let new_dir = crash::new_crash_dirs(&roots, started, &seen)
            .into_iter()
            .next();
        // the game's own log from this run, if it wrote one: what tells a quit from a crash when the exit code is not 0
        // and there's no crash folder, sent alone with a report then, and added to a crash folder that has no log of its
        // own (a Shipping build's crash handler may not copy it)
        let game_log = crash::game_log_since(&root, &m, started);
        match crash::judge_exit(code, new_dir.is_some(), game_log.as_deref()) {
            crash::ExitKind::Clean => {
                if left == 0 {
                    closed_window_done(&app, false);
                }
                return;
            }
            crash::ExitKind::CleanWithCode(c) => {
                // (Dirt Digger 0.4.27 ended a clean quit with 0xC0000005 from its C++ teardown, after its log had closed
                // "The game closed normally": that is a quit, not a crash, and is never offered as one)
                crate::startup::note(format!(
                    "{} exited with code {c:#010x} after its log closed normally (no crash folder): a normal quit",
                    m.game_id
                ));
                if left == 0 {
                    closed_window_done(&app, false);
                }
                return;
            }
            crash::ExitKind::Crashed => {}
        }
        let mut c = candidate(&m, &title, code, new_dir);
        c.game_log = game_log;
        offer(&app, c);
        if left == 0 {
            closed_window_done(&app, true);
        }
    });
}

/// Games the launcher started that are still running (timed for playtime, watched for crashes).
pub static GAMES_RUNNING: AtomicUsize = AtomicUsize::new(0);
/// The player closed the launcher's window while a game was running: the window was hidden instead, so the run is
/// still timed and its crash still caught; the launcher closes once the last game exits.
pub static CLOSE_WHEN_DONE: AtomicBool = AtomicBool::new(false);

/// The last running game has exited. If the player had closed the window meanwhile, the launcher now closes (after
/// the playtime report is sent), unless the game crashed: then the window comes back with the crash report offer.
fn closed_window_done(app: &AppHandle, crashed: bool) {
    if !CLOSE_WHEN_DONE.swap(false, Ordering::SeqCst) {
        return;
    }
    if crashed {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.show();
            let _ = w.set_focus();
        }
        return;
    }
    crate::startup::note("the last game exited after the window was closed: closing the launcher");
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // the final playtime report has been queued; give its send a few seconds (it stays queued if it fails)
        crate::playtime::flush(app.clone()).await;
        app.exit(0);
    });
}

fn offer(app: &AppHandle, c: CrashCandidate) {
    let state = app.state::<AppState>();
    let offer =
        tauri::async_runtime::block_on(async { state.settings.lock().await.offer_crash_reports });
    if let Some(d) = &c.dir {
        state.mark_crash_seen(&crash::seen_key(d));
    }
    if !offer {
        return;
    }
    state
        .crashes
        .lock()
        .unwrap()
        .insert(c.id.clone(), c.clone());
    let _ = app.emit("game-crashed", c);
}

/// At start-up: recent crash folders of installed games the player has not decided about.
pub async fn pending_crashes(app: &AppHandle) -> Vec<CrashCandidate> {
    let state = app.state::<AppState>();
    if !state.settings.lock().await.offer_crash_reports {
        return vec![];
    }
    let installs = state.registry.lock().await.installs.clone();
    let seen = state.crash_seen();
    let week_ago = SystemTime::now() - Duration::from_secs(7 * 86_400);
    let mut out = Vec::new();
    for rec in installs.values() {
        let Ok(Some((_, m))) = install::installed_manifest(&rec.path) else {
            continue;
        };
        let roots = crash::crash_roots(&rec.path, &m);
        if let Some(dir) = crash::new_crash_dirs(&roots, week_ago, &seen)
            .into_iter()
            .next()
        {
            // already offered in this run (start-up offers run again after signing in): the same report, not a
            // second one with a new id
            let already = crash::pending_for(&state.crashes.lock().unwrap(), &dir);
            if let Some(c) = already {
                out.push(c);
                continue;
            }
            let title = m.game_id.clone();
            let c = candidate(&m, &title, None, Some(dir));
            state
                .crashes
                .lock()
                .unwrap()
                .insert(c.id.clone(), c.clone());
            out.push(c);
        }
    }
    out
}

pub async fn send(app: &AppHandle, id: &str, comment: &str) -> CmdResult<String> {
    let state = app.state::<AppState>();
    let Some(c) = state.crashes.lock().unwrap().get(id).cloned() else {
        return Err(CmdError::new(
            "not_found",
            "That crash report is no longer available.",
        ));
    };
    let zip = match &c.dir {
        Some(d) => {
            let d = d.clone();
            let log = c.game_log.clone();
            tauri::async_runtime::spawn_blocking(move || crash::zip_crash_dir_with_log(&d, log.as_deref()))
                .await
                .map_err(|e| CmdError::new("error", e.to_string()))??
        }
        None => match &c.game_log {
            Some(p) => {
                let p = p.clone();
                tauri::async_runtime::spawn_blocking(move || crash::zip_log_file(&p))
                    .await
                    .map_err(|e| CmdError::new("error", e.to_string()))??
            }
            None => Vec::new(),
        },
    };
    let share_hw = state.settings.lock().await.share_hardware_info;
    let hw = if share_hw {
        serde_json::to_value(collect(app).await).unwrap_or_default()
    } else {
        serde_json::json!({})
    };
    let mut meta = serde_json::json!({
        "source": "launcher",
        "game_id": c.game_id,
        "game_version": c.game_version,
        "build_id": c.build_id,
        "platform": crate::jobs::PLATFORM,
        "device_id": state.device_id(),
        "exit_code": c.exit_code,
        "comment": comment.chars().take(2000).collect::<String>(),
        "crash_guid": c.dir.as_deref().map(crash::seen_key).unwrap_or_default(),
        "hardware": hw,
    });
    if let Some(s) = crash::report_summary(&c) {
        meta["summary"] = serde_json::Value::String(s);
    }
    let id_on_server = state
        .authed(|at| {
            let api = state.api.clone();
            let meta = meta.clone();
            let zip = zip.clone();
            async move { api.post_crash(&at, &meta, zip).await }
        })
        .await?;
    // uploaded: this crash folder is decided and never offered again (also not at the next start-up, under
    // whatever version is installed by then)
    crash::decide(&state.data_dir, &mut state.crashes.lock().unwrap(), id);
    Ok(id_on_server)
}

/// "Don't send", or the dialog closed without sending: the folder is decided too.
pub fn dismiss(app: &AppHandle, id: &str) {
    let state = app.state::<AppState>();
    crash::decide(&state.data_dir, &mut state.crashes.lock().unwrap(), id);
}
