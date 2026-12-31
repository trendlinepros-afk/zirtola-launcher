//! Commands the UI calls through `invoke`.

use crate::auth;
use crate::jobs::{self, PLATFORM};
use crate::state::{dev_mode, AppState, CmdError, CmdResult, JobKind, Msg, Settings};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::UpdaterExt;
use tokio_util::sync::CancellationToken;
use zirtola_core::api::{ApiError, Catalog, CatalogGame, Me, RedeemResult, OWN_CATALOG_LIMIT};
use zirtola_core::install::{self, valid_game_id, Journal};

#[derive(Serialize)]
pub struct AppInfo {
    version: String,
    api_base: String,
    dev_mode: bool,
    store_url: Option<String>,
    account_url: Option<String>,
    support_url: Option<String>,
    /// Oldest launcher the website still supports; below it the update is required.
    min_launcher_version: Option<String>,
}

#[tauri::command]
pub async fn app_info(app: AppHandle, state: State<'_, AppState>) -> CmdResult<AppInfo> {
    crate::startup::ui_alive();
    let cfg = state.config().await.ok();
    Ok(AppInfo {
        version: app.package_info().version.to_string(),
        api_base: state.api.base().to_string(),
        dev_mode: dev_mode(),
        store_url: cfg.as_ref().map(|c| c.store_url.clone()),
        account_url: cfg.as_ref().and_then(|c| c.account_url.clone()),
        support_url: cfg.as_ref().and_then(|c| c.support_url.clone()),
        min_launcher_version: cfg.as_ref().and_then(|c| c.min_launcher_version.clone()),
    })
}

// ---------------------------------------------------------------- account

#[tauri::command]
pub async fn restore_session(app: AppHandle, state: State<'_, AppState>) -> CmdResult<Option<Me>> {
    crate::startup::ui_alive();
    let me = state.restore_session().await?;
    if me.is_some() {
        tauri::async_runtime::spawn(crate::reports::report_hardware_if_needed(app.clone()));
        tauri::async_runtime::spawn(crate::playtime::flush(app));
    }
    Ok(me)
}

#[tauri::command]
pub async fn sign_in(app: AppHandle, state: State<'_, AppState>) -> CmdResult<Me> {
    let cfg = state.config().await?;
    let cancel = CancellationToken::new();
    if let Some(old) = state.login_cancel.lock().unwrap().replace(cancel.clone()) {
        old.cancel();
    }
    let (paste_tx, paste_rx) = tokio::sync::mpsc::unbounded_channel();
    *state.login_paste.lock().unwrap() = Some(paste_tx);
    *state.login_link.lock().unwrap() = None;
    let app2 = app.clone();
    let on_link = move |link: auth::SignInLink| {
        *app2.state::<AppState>().login_link.lock().unwrap() = Some(link.clone());
        let _ = app2.emit("sign-in-link", link);
    };
    let result = auth::sign_in_browser(&state.api, &cfg, cancel, on_link, paste_rx).await;
    *state.login_paste.lock().unwrap() = None;
    *state.login_link.lock().unwrap() = None;
    let tokens = result.map_err(|e| match e.downcast::<zirtola_core::api::ApiError>() {
        Ok(api) => CmdError::from(api),
        Err(e) => sign_in_failed(format!("{e:#}")),
    })?;
    let me = state.start_session(tokens).await?;
    crate::playtime::clear_cache();
    tauri::async_runtime::spawn(crate::reports::report_hardware_if_needed(app.clone()));
    tauri::async_runtime::spawn(crate::playtime::flush(app));
    Ok(me)
}

/// auth.rs' reasons, with a key for the ones a player meets. "sign-in cancelled" stays plain: the UI recognises it
/// and says nothing.
fn sign_in_failed(text: String) -> CmdError {
    let msg = if text == "sign-in timed out" {
        Some(Msg::new("err.signInTimedOut"))
    } else {
        text.strip_prefix("sign-in was not completed (")
            .and_then(|r| r.strip_suffix(')'))
            .map(|why| Msg::new("err.signInIncomplete").var("error", why))
    };
    CmdError { msg, ..CmdError::new("sign_in_failed", text) }
}

/// The running sign-in's link (None before the browser was asked, or when no sign-in runs): the screen asks for it
/// as well as listening for `sign-in-link`, so a missed event can't hide the link.
#[tauri::command]
pub fn sign_in_link(state: State<'_, AppState>) -> Option<auth::SignInLink> {
    state.login_link.lock().unwrap().clone()
}

/// The address the browser ended on, pasted by the player when the browser couldn't reach the launcher (it shows
/// `http://127.0.0.1:…/callback?code=…`: a browser on another device, or a sandbox). False: it isn't a sign-in
/// address, or no sign-in is waiting.
#[tauri::command]
pub fn sign_in_paste(state: State<'_, AppState>, text: String) -> bool {
    let Some(query) = auth::parse_pasted_callback(&text) else { return false };
    match state.login_paste.lock().unwrap().as_ref() {
        Some(tx) => tx.send(query).is_ok(),
        None => false,
    }
}

#[tauri::command]
pub fn cancel_sign_in(state: State<'_, AppState>) {
    if let Some(c) = state.login_cancel.lock().unwrap().take() {
        c.cancel();
    }
}

#[tauri::command]
pub async fn sign_out(state: State<'_, AppState>) -> CmdResult<()> {
    let sess = state.session.lock().await.take();
    if let (Some(s), Ok(cfg)) = (sess, state.config().await) {
        if let (Some(ep), Some(rt)) = (&cfg.revocation_endpoint, &s.tokens.refresh_token) {
            let _ = state.api.revoke(ep, &cfg.client_id, rt).await;
        }
    }
    auth::clear_refresh_token(state.api.base());
    crate::playtime::clear_cache();
    Ok(())
}

#[tauri::command]
pub async fn redeem_key(state: State<'_, AppState>, key: String) -> CmdResult<RedeemResult> {
    let key = key.trim().to_uppercase();
    if key.len() < 5 || key.len() > 64 {
        return Err(CmdError::new(
            "invalid_key",
            "That doesn't look like a Zirtola key.",
        )
        .with_msg(Msg::new("err.invalidKey")));
    }
    state
        .authed(|at| {
            let api = state.api.clone();
            let key = key.clone();
            async move { api.redeem_key(&at, &key).await }
        })
        .await
}

// ---------------------------------------------------------------- library

#[derive(Serialize)]
pub struct InstallInfo {
    path: PathBuf,
    /// Installed version (None if the first install has not finished).
    version: Option<String>,
    latest_version: Option<String>,
    update_available: bool,
    /// Version of an interrupted install/update that can be resumed.
    paused_version: Option<String>,
    folder_missing: bool,
    /// The installed version is older than a required (mandatory) release:
    /// it must update before Play.
    update_required: bool,
    min_version: Option<String>,
    required_reason: Option<String>,
}

#[derive(Serialize)]
pub struct LibraryGame {
    game: CatalogGame,
    owned: bool,
    entitlement: Option<String>,
    /// Channels the licence allows ("live" = stable, "beta", "charlie").
    branches: Vec<String>,
    /// Channel this install follows.
    branch: String,
    /// Owned, but there is no build to download on any channel the licence allows.
    no_download: bool,
    install: Option<InstallInfo>,
    job: Option<JobKind>,
    /// Active play time (website totals plus runs not sent yet).
    playtime_seconds: u64,
    /// The same, rounded down to the quarter hour.
    hours_played: f64,
    /// Gold mined in this game over the player's career (grams), when the game reports it.
    gold_mined_g: Option<f64>,
}

/// The public catalogue plus the games in `owned` that only this account sees.
async fn catalog_for(state: &AppState, owned: &[String]) -> CmdResult<Catalog> {
    let public = state.api.catalog(None).await?;
    if public.has_all(owned) {
        return Ok(public);
    }
    // The login is renewed here, outside the time limit: a renewal that is cut
    // off halfway would lose the new refresh token and sign the player out.
    let Ok(at) = state.access_token().await else { return Ok(public) };
    Ok(public.with_owned(owned, state.api.catalog(Some(&at)), OWN_CATALOG_LIMIT).await)
}

/// The channels a first install looks on, in order (see jobs.rs: stable, then beta).
fn first_install_channels(licence: &[String]) -> Vec<String> {
    ["live", "beta"].iter().filter(|b| **b == "live" || licence.iter().any(|l| l == *b)).map(|b| b.to_string()).collect()
}

/// True only when the website says there is no build on every channel asked. Any
/// other trouble (offline, server error) leaves the Install button as it is.
fn nothing_to_download<T>(answers: &[Result<T, ApiError>]) -> bool {
    !answers.is_empty() && answers.iter().all(|r| matches!(r, Err(ApiError::Api { code, .. }) if code == "no_build"))
}

#[tauri::command]
pub async fn library(state: State<'_, AppState>) -> CmdResult<Vec<LibraryGame>> {
    let signed_in = state.session.lock().await.is_some();
    let ents = if signed_in {
        state
            .authed(|at| {
                let api = state.api.clone();
                async move { api.entitlements(&at).await }
            })
            .await?
            .entitlements
    } else {
        vec![]
    };
    let owned: Vec<String> = ents.iter().map(|e| e.game_id.clone()).collect();
    let catalog = catalog_for(&state, &owned).await?;
    // A game installed from a channel the account can no longer use (beta
    // access ended, or a different account signed in) follows stable again,
    // so it keeps getting updates instead of silently checking a channel it
    // can't see.
    if signed_in {
        let mut reg = state.registry.lock().await;
        let mut changed = false;
        for e in &ents {
            if let Some(rec) = reg.get(&e.game_id).cloned() {
                if rec.branch != "live" && !e.branches.iter().any(|b| b == &rec.branch) {
                    let mut rec = rec;
                    rec.branch = "live".into();
                    reg.put(rec);
                    changed = true;
                }
            }
        }
        if changed {
            let _ = reg.save();
        }
    }
    let registry = state.registry.lock().await.installs.clone();
    let played = crate::playtime::active_seconds(&state).await;
    let gold = crate::playtime::gold_mined_g(&state).await;

    let mut out = Vec::new();
    for g in catalog.games {
        if !valid_game_id(&g.id) {
            continue;
        }
        let ent = ents.iter().find(|e| e.game_id == g.id);
        let install = match registry.get(&g.id) {
            None => None,
            Some(rec) => {
                let on_disk = install::installed_manifest(&rec.path).ok().flatten();
                let paused = Journal::load(&rec.path).map(|j| j.version);
                let version = on_disk.as_ref().map(|(_, m)| m.version.clone());
                Some(InstallInfo {
                    folder_missing: !rec.path.exists(),
                    path: rec.path.clone(),
                    version,
                    latest_version: None,
                    update_available: false,
                    paused_version: paused,
                    update_required: false,
                    min_version: None,
                    required_reason: None,
                })
            }
        };
        out.push(LibraryGame {
            owned: ent.is_some(),
            entitlement: ent.map(|e| e.kind.clone()),
            branches: ent.map(|e| e.branches.clone()).unwrap_or_default(),
            branch: registry
                .get(&g.id)
                .map(|r| r.branch.clone())
                .unwrap_or_else(|| "live".into()),
            job: state.job_running(&g.id),
            playtime_seconds: played.get(&g.id).copied().unwrap_or(0),
            hours_played: zirtola_core::api::quarter_hours(played.get(&g.id).copied().unwrap_or(0)),
            gold_mined_g: gold.get(&g.id).copied(),
            game: g,
            no_download: false,
            install,
        });
    }

    // Update check for installed, owned games (in parallel).
    let checks = out
        .iter()
        .enumerate()
        .filter(|(_, g)| g.owned && g.install.as_ref().is_some_and(|i| i.version.is_some()))
        .map(|(i, g)| {
            let branch = registry
                .get(&g.game.id)
                .map(|r| r.branch.clone())
                .unwrap_or_else(|| "live".into());
            let id = g.game.id.clone();
            let st = &state;
            async move {
                let r = st
                    .authed(|at| {
                        let api = st.api.clone();
                        let id = id.clone();
                        let branch = branch.clone();
                        async move { api.latest_build(&at, &id, PLATFORM, &branch).await }
                    })
                    .await;
                (i, r)
            }
        });
    // An owned game that isn't installed and lists no stable version: is there
    // anything to download at all? If not, the page says so instead of Install.
    let missing = out
        .iter()
        .enumerate()
        .filter(|(_, g)| g.owned && g.game.latest_version.is_none() && !g.install.as_ref().is_some_and(|i| i.version.is_some() && !i.folder_missing))
        .map(|(i, g)| (i, g.game.id.clone(), first_install_channels(&g.branches)))
        .collect::<Vec<_>>();
    // (the login is renewed before the time limit starts, see catalog_for)
    let at = if missing.is_empty() { None } else { state.access_token().await.ok() };
    let empty = missing.iter().filter_map(|m| at.as_deref().map(|at| (at, m))).map(|(at, (i, id, channels))| {
        let api = &state.api;
        async move {
            let asked = channels.iter().map(|branch| api.latest_build(at, id, PLATFORM, branch));
            (*i, nothing_to_download(&futures::future::join_all(asked).await))
        }
    });
    // (side by side, and the second only for a few seconds: it never holds the library up)
    let (checked, empty) = futures::future::join(
        futures::future::join_all(checks),
        tokio::time::timeout(OWN_CATALOG_LIMIT, futures::future::join_all(empty)),
    )
    .await;
    for (i, none) in empty.unwrap_or_default() {
        out[i].no_download = none;
    }
    for (i, r) in checked {
        if let (Ok(latest), Some(inst)) = (r, out[i].install.as_mut()) {
            inst.update_available = inst.version.as_deref() != Some(latest.version.as_str());
            if let (Some(min), Some(v)) = (latest.min_version.as_deref(), inst.version.as_deref()) {
                inst.update_required = zirtola_core::api::compare_versions(v, min) == std::cmp::Ordering::Less;
            }
            inst.min_version = latest.min_version.clone();
            inst.required_reason = latest.mandatory_reason.clone().filter(|r| !r.is_empty());
            inst.latest_version = Some(latest.version);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- folders & disk

fn folder_name(title: &str) -> String {
    let s: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.is_empty() {
        "Game".into()
    } else {
        s
    }
}

/// A game's picture from the website (pictures.rs). The library works without it.
#[tauri::command]
pub async fn game_picture(state: State<'_, AppState>, url: String) -> CmdResult<String> {
    crate::pictures::fetch(state.api.base(), &url)
        .await
        .map_err(|e| {
            log::warn!("no game picture: {e}");
            CmdError::new("no_picture", e)
        })
}

#[tauri::command]
pub async fn suggest_install_dir(
    state: State<'_, AppState>,
    title: String,
    parent: Option<String>,
) -> CmdResult<String> {
    let base = match parent {
        Some(p) => PathBuf::from(p),
        None => state.settings.lock().await.library_dir.clone(),
    };
    Ok(base
        .join(folder_name(&title))
        .to_string_lossy()
        .into_owned())
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> CmdResult<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Choose a library folder")
        .pick_folder(move |p| {
            let _ = tx.send(p);
        });
    let picked = rx
        .await
        .map_err(|_| CmdError::new("error", "dialog closed"))?;
    Ok(picked
        .and_then(|p| p.into_path().ok())
        .map(|p| p.to_string_lossy().into_owned()))
}

#[derive(Serialize)]
pub struct DiskInfo {
    free_bytes: u64,
}

#[tauri::command]
pub fn disk_info(path: String) -> CmdResult<DiskInfo> {
    Ok(DiskInfo {
        free_bytes: install::available_space(Path::new(&path))?,
    })
}

/// Check that `path` is a sensible place to install `game_id`.
fn check_install_dir(path: &Path, game_id: &str) -> CmdResult<()> {
    if !path.is_absolute() || path.parent().is_none() {
        return Err(CmdError::new(
            "bad_folder",
            "Choose a folder, not the root of a drive.",
        )
        .with_msg(Msg::new("err.folderIsRoot")));
    }
    if path.is_file() {
        return Err(CmdError::new("bad_folder", "That path is a file.").with_msg(Msg::new("err.folderIsFile")));
    }
    if path.exists() {
        if let Some((_, m)) = install::installed_manifest(path)? {
            if m.game_id != game_id {
                return Err(CmdError::new(
                    "bad_folder",
                    "That folder contains a different game.",
                )
                .with_msg(Msg::new("err.folderOtherGame")));
            }
            return Ok(()); // existing install of this game: adopt and update/repair it
        }
        if Journal::load(path).is_some() {
            return Ok(()); // interrupted install: resume it
        }
        let non_empty = std::fs::read_dir(path)?.next().is_some();
        if non_empty {
            return Err(CmdError::new(
                "bad_folder",
                "That folder is not empty. Choose an empty folder or a new one.",
            )
            .with_msg(Msg::new("err.folderNotEmpty")));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- jobs

#[tauri::command]
pub async fn install_game(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
    path: String,
) -> CmdResult<()> {
    if !valid_game_id(&game_id) {
        return Err(CmdError::new("bad_game", "Unknown game."));
    }
    state.access_token().await?;
    let root = PathBuf::from(path);
    check_install_dir(&root, &game_id)?;
    std::fs::create_dir_all(&root)
        .map_err(|e| CmdError::new("bad_folder", format!("Could not create the folder: {e}")).with_msg(Msg::new("err.folderCreate").var("error", e)))?;
    let cancel = jobs::begin(&state, &game_id, JobKind::Install)?;
    jobs::spawn_install(app, game_id, root, JobKind::Install, cancel);
    Ok(())
}

async fn install_root(state: &AppState, game_id: &str) -> CmdResult<PathBuf> {
    state
        .registry
        .lock()
        .await
        .get(game_id)
        .map(|r| r.path.clone())
        .ok_or_else(not_installed)
}

fn not_installed() -> CmdError {
    CmdError::new("not_installed", "This game is not installed.").with_msg(Msg::new("err.notInstalled"))
}

fn wait_for_task() -> CmdError {
    CmdError::new("busy", "Wait for the current task to finish.").with_msg(Msg::new("err.waitForTask"))
}

/// Update to the latest version, or resume a paused install/update.
#[tauri::command]
pub async fn update_game(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
) -> CmdResult<()> {
    let root = install_root(&state, &game_id).await?;
    state.access_token().await?;
    let kind = if install::installed_manifest(&root)?.is_some() {
        JobKind::Update
    } else {
        JobKind::Install
    };
    let cancel = jobs::begin(&state, &game_id, kind)?;
    jobs::spawn_install(app, game_id, root, kind, cancel);
    Ok(())
}

#[tauri::command]
pub async fn verify_game(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
) -> CmdResult<()> {
    let root = install_root(&state, &game_id).await?;
    let cancel = jobs::begin(&state, &game_id, JobKind::Verify)?;
    jobs::spawn_verify(app, game_id, root, cancel);
    Ok(())
}

#[tauri::command]
pub async fn uninstall_game(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
) -> CmdResult<()> {
    let root = install_root(&state, &game_id).await?;
    jobs::begin(&state, &game_id, JobKind::Uninstall)?;
    jobs::spawn_uninstall(app, game_id, root);
    Ok(())
}

/// "Also delete saves?" after uninstalling. Saves never live in the install
/// folder: the catalogue names the folder (e.g. %LOCALAPPDATA%\GranitePit\Saved)
/// and this deletes it only after the player ticked the box, and only if it
/// resolves inside the player's own profile folders.
#[tauri::command]
pub async fn delete_game_saves(state: State<'_, AppState>, game_id: String) -> CmdResult<String> {
    if !valid_game_id(&game_id) {
        return Err(CmdError::new("bad_game", "Unknown game."));
    }
    let catalog = catalog_for(&state, std::slice::from_ref(&game_id)).await?;
    let game = catalog
        .games
        .into_iter()
        .find(|g| g.id == game_id)
        .ok_or_else(|| CmdError::new("bad_game", "Unknown game."))?;
    let raw = game
        .save_location
        .ok_or_else(|| CmdError::new("no_saves", "This game doesn't say where it keeps its saves.").with_msg(Msg::new("err.noSaves")))?;
    let dir = crate::saves::resolve_save_dir(&raw).map_err(|e| CmdError::new("bad_save_dir", e))?;
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| {
            CmdError::new("delete_failed", format!("Couldn't delete {}: {e}", dir.display()))
                .with_msg(Msg::new("err.deleteFailed").var("path", dir.display()).var("error", e))
        })?;
    }
    Ok(dir.display().to_string())
}

/// Where a game keeps its saves on this PC (for the uninstall dialog).
#[tauri::command]
pub fn resolve_save_location(raw: String) -> CmdResult<String> {
    crate::saves::resolve_save_dir(&raw)
        .map(|p| p.display().to_string())
        .map_err(|e| CmdError::new("bad_save_dir", e))
}

/// Pause (cancel) the running job. Installs and updates resume from where they stopped.
#[tauri::command]
pub fn pause_job(state: State<'_, AppState>, game_id: String) -> CmdResult<()> {
    if let Some(j) = state.jobs.lock().unwrap().get(&game_id) {
        if j.kind == JobKind::Uninstall {
            return Err(CmdError::new("busy", "Uninstall can't be paused.").with_msg(Msg::new("err.uninstallNoPause")));
        }
        j.cancel.cancel();
    }
    Ok(())
}

/// Forget a game whose folder was deleted outside the launcher.
#[tauri::command]
pub async fn forget_install(state: State<'_, AppState>, game_id: String) -> CmdResult<()> {
    let mut reg = state.registry.lock().await;
    reg.remove(&game_id);
    reg.save()?;
    Ok(())
}

/// A multiplayer invite the player accepted: the game starts and joins the host's session.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct JoinInvite {
    pub invite_id: String,
    pub ticket: Option<String>,
}

#[tauri::command]
pub async fn launch_game(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
    title: Option<String>,
    join: Option<JoinInvite>,
) -> CmdResult<()> {
    // Joining a friend's multiplayer session: the invite id goes on the command line (-join=<id>) and the guest's
    // join ticket in the environment (never on the command line, where other programs can read it).
    if let Some(j) = &join {
        if !crate::social::valid_id(&j.invite_id) || !j.ticket.as_deref().map_or(true, crate::social::valid_ticket) {
            return Err(CmdError::new("bad_request", "That invite can't be used.").with_msg(Msg::new("err.inviteUnusable")));
        }
    }
    if state.job_running(&game_id).is_some() {
        return Err(wait_for_task());
    }
    let root = install_root(&state, &game_id).await?;
    let Some((_, m)) = install::installed_manifest(&root)? else {
        return Err(not_installed());
    };
    // An invite while the game is already open: the running game picks it up itself (its Multiplayer menu and toast
    // poll the same invites), so no second copy.
    if join.is_some() && crate::running::under(&root).iter().any(|p| p.has_window) {
        return Err(CmdError::new(
            "already_running",
            "The game is already open: the invite is waiting in its Multiplayer menu.",
        )
        .with_msg(Msg::new("err.alreadyOpen")));
    }
    let device_id = state.device_id();
    // A hardware label, not the computer name (which often contains the user's name).
    let device_name = state.device_label();
    let branch = state
        .registry
        .lock()
        .await
        .get(&game_id)
        .map(|r| r.branch.clone())
        .unwrap_or_else(|| "live".into());
    let version = m.version.clone();
    let token = state
        .authed(|at| {
            let api = state.api.clone();
            let gid = game_id.clone();
            let (did, dname, ver, br) = (device_id.clone(), device_name.clone(), version.clone(), branch.clone());
            async move { api.launch_token(&at, &gid, &did, &dname, &ver, &br).await }
        })
        .await?;
    // The run's playtime id, also given to the game so its career-stats
    // reports can name the run (docs/GAME_STATS_API.md).
    let play_session_id = crate::playtime::new_session_id();
    let mut env: Vec<(&str, &str)> = vec![("ZIRTOLA_PLAY_SESSION_ID", play_session_id.as_str())];
    let mut args: Vec<String> = Vec::new();
    // The player's language (docs/localization.md): the game follows it unless they change it in the game.
    if let Some(c) = crate::language::culture_arg() {
        args.push(c);
    }
    if let Some(j) = &join {
        args.push(format!("-join={}", j.invite_id));
        if let Some(t) = j.ticket.as_deref() {
            env.push(("ZIRTOLA_JOIN_TICKET", t));
        }
    }
    let title = title.unwrap_or_else(|| m.game_id.clone());
    // An Unreal game is started past its bootstrap when possible, so a refusal from Windows comes back with its real
    // error code instead of the bootstrap's 9005 (ue_launch.rs).
    let target = match crate::ue_launch::direct_target(&root, &m) {
        Some(t) => t,
        None => {
            let exe = install::file_path(&root, &m.launch.executable)?;
            if !exe.is_file() {
                return Err(CmdError::new(
                    "launch_failed",
                    "The game's program is missing. Press Verify and repair files, then Play.",
                )
                .with_msg(Msg::new("err.programMissing")));
            }
            install::LaunchTarget { exe, lead_args: vec![] }
        }
    };
    let child = match install::launch_target(&root, &m, &target, &token.token, state.api.base(), &env, &args) {
        Ok(c) => c,
        Err(e) => return Err(launch_refused(&app, &state, &m, &title, &target.exe, e).await),
    };
    let user_id = crate::playtime::current_user(&state).await;
    crate::reports::watch_game(app, child, root, m, title, user_id, play_session_id);
    Ok(())
}

/// Windows refused to start the game: plain advice for the player (code "launch_blocked", the advice in
/// `details.help`) and, when crash reports are offered, a report naming Windows' error code (`details.report`).
async fn launch_refused(
    app: &AppHandle,
    state: &AppState,
    m: &zirtola_core::manifest::Manifest,
    title: &str,
    exe: &std::path::Path,
    e: std::io::Error,
) -> CmdError {
    // Linux: the system's own error (a missing file or permission, a library the game can't load) says it; the
    // Windows advice below (antivirus, Smart App Control) doesn't apply.
    #[cfg(not(windows))]
    {
        let _ = (app, state, m, title);
        log::warn!("game did not start: {} ({e})", exe.display());
        crate::startup::note(format!("game did not start: {} ({e})", exe.display()));
        return CmdError::new("launch_failed", format!("The game couldn't start: {e}")).with_msg(Msg::new("err.couldntStart").var("error", e));
    }
    #[cfg_attr(not(windows), allow(unreachable_code))]
    let Some(code) = e.raw_os_error() else {
        return CmdError::new("launch_failed", format!("The game couldn't start: {e}")).with_msg(Msg::new("err.couldntStart").var("error", e));
    };
    let exe_name = exe.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let help = crate::ue_launch::launch_help(code, &exe_name, crate::ue_launch::help_url(state.api.base()));
    log::warn!("game did not start: {} ({e})", help.reason);
    crate::startup::note(format!("game did not start: {}", help.reason));
    let report = crate::reports::launch_failure(app, m, title, &help).await;
    let mut err = CmdError::new("launch_blocked", format!("{} {}", help.title, help.message))
        .with_msg(Msg::new("err.launchBlocked").msg("title", help.title_msg.clone()).msg("message", help.message_msg.clone()));
    err.details = Some(serde_json::json!({ "help": help, "report": report }));
    err
}

// ---------------------------------------------------------------- devices, channels, changelog

/// Deactivate another PC so this one can play (the player confirmed in the UI).
#[tauri::command]
pub async fn deactivate_device(state: State<'_, AppState>, activation_id: String) -> CmdResult<()> {
    if activation_id.is_empty() || activation_id.len() > 64 {
        return Err(CmdError::new("bad_request", "Unknown device."));
    }
    state
        .authed(|at| {
            let api = state.api.clone();
            let id = activation_id.clone();
            async move { api.deactivate_device(&at, &id).await }
        })
        .await
}

/// "View license key": fetched live for the signed-in account; never stored.
#[tauri::command]
pub async fn game_license(state: State<'_, AppState>, game_id: String) -> CmdResult<serde_json::Value> {
    if !valid_game_id(&game_id) {
        return Err(CmdError::new("bad_game", "Unknown game."));
    }
    let device = state.device_id();
    state
        .authed(|at| {
            let api = state.api.clone();
            let (gid, dev) = (game_id.clone(), device.clone());
            async move { api.license(&at, &gid, &dev).await }
        })
        .await
}

/// The stats panel: the signed-in player's hours and gold recovered per game,
/// fetched live from the website (its counted totals, never added up here).
/// The last good answer is kept on this PC per account (`stats-cache-<user>.json`, written whole): when the website
/// can't be reached, or answers something that isn't a stats answer, that one is shown, marked `"stale": true`, instead
/// of an error or zeros.
#[tauri::command]
pub async fn player_stats(state: State<'_, AppState>) -> CmdResult<serde_json::Value> {
    let user = crate::playtime::current_user(&state).await;
    let cache = user.as_deref().map(|u| stats_cache_path(&state.data_dir, u));
    let fresh = state
        .authed(|at| {
            let api = state.api.clone();
            async move { api.me_stats(&at).await }
        })
        .await;
    match fresh {
        Ok(v) if stats_answer_ok(&v) => {
            if let Some(p) = &cache {
                if let Err(e) = crate::durable::write_json(p, &v) {
                    log::warn!("stats cache not written: {e}");
                }
            }
            Ok(v)
        }
        other => {
            let last = cache.as_deref().and_then(crate::durable::read_json::<serde_json::Value>).filter(stats_answer_ok);
            match (last, other) {
                (Some(mut v), _) => {
                    v["stale"] = serde_json::Value::Bool(true);
                    Ok(v)
                }
                (None, Err(e)) => Err(e),
                (None, Ok(_)) => Err(CmdError::new("bad_stats", "The website's stats answer couldn't be read.")),
            }
        }
    }
}

fn stats_cache_path(data_dir: &std::path::Path, user_id: &str) -> std::path::PathBuf {
    let safe: String = user_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(64).collect();
    data_dir.join(format!("stats-cache-{safe}.json"))
}

/// A stats answer the panel can show: an object with a `games` list whose entries are objects with a `game_id`.
fn stats_answer_ok(v: &serde_json::Value) -> bool {
    v.get("games")
        .and_then(|g| g.as_array())
        .is_some_and(|g| g.iter().all(|x| x.get("game_id").and_then(|i| i.as_str()).is_some()))
}

#[cfg(test)]
mod stats_cache_tests {
    use super::*;

    #[test]
    fn only_a_real_stats_answer_is_kept_or_shown() {
        assert!(stats_answer_ok(&serde_json::json!({"games": [{"game_id": "dirt-digger", "hours": 12.25}]})));
        assert!(stats_answer_ok(&serde_json::json!({"games": []})));
        assert!(!stats_answer_ok(&serde_json::json!({})));
        assert!(!stats_answer_ok(&serde_json::json!({"games": [{"hours": 0}]})));
        assert!(!stats_answer_ok(&serde_json::Value::Null));
        let p = stats_cache_path(std::path::Path::new(r"C:\x"), r"u-1/../..\evil");
        assert_eq!(p.file_name().unwrap().to_string_lossy(), "stats-cache-u-1evil.json");
    }

    #[test]
    fn a_cache_cut_short_mid_write_reads_back_the_last_good_stats() {
        let d = std::env::temp_dir().join(format!("zl-stats-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let p = stats_cache_path(&d, "u1");
        let good = serde_json::json!({"games": [{"game_id": "dirt-digger", "hours": 41.5, "active_seconds": 149400}]});
        crate::durable::write_json(&p, &good).unwrap();
        // the file damaged after the last good write: half of it
        std::fs::write(&p, &serde_json::to_vec(&good).unwrap()[..20]).unwrap();
        let back = crate::durable::read_json::<serde_json::Value>(&p).filter(stats_answer_ok).unwrap();
        assert_eq!(back["games"][0]["hours"], 41.5);
    }
}

/// Release notes for a game on its channel, newest first.
#[tauri::command]
pub async fn game_changelog(state: State<'_, AppState>, game_id: String) -> CmdResult<serde_json::Value> {
    if !valid_game_id(&game_id) {
        return Err(CmdError::new("bad_game", "Unknown game."));
    }
    let branch = state
        .registry
        .lock()
        .await
        .get(&game_id)
        .map(|r| r.branch.clone())
        .unwrap_or_else(|| "live".into());
    // Charlie's notes are private: the site only shows them to an account with
    // Charlie access, so that request carries the access token.
    if branch == "charlie" && state.session.lock().await.is_some() {
        return state
            .authed(|at| {
                let api = state.api.clone();
                let (gid, br) = (game_id.clone(), branch.clone());
                async move { api.changelog(&gid, &br, Some(&at)).await }
            })
            .await;
    }
    let public = state.api.changelog(&game_id, &branch, None).await;
    // Not a game the website shows everyone: ask again as this account.
    if matches!(&public, Err(e) if e.status() == Some(404)) && state.session.lock().await.is_some() {
        return state
            .authed(|at| {
                let api = state.api.clone();
                let (gid, br) = (game_id.clone(), branch.clone());
                async move { api.changelog(&gid, &br, Some(&at)).await }
            })
            .await;
    }
    Ok(public?)
}

/// Release channels a game can follow: stable ("live"), "beta" and "charlie".
const CHANNELS: [&str; 3] = ["live", "beta", "charlie"];

/// Whether a game may follow `branch`: stable always; beta and charlie only when
/// the licence carries that branch (one never implies the other).
fn channel_allowed(branch: &str, licence: &[String]) -> bool {
    branch == "live" || (CHANNELS.contains(&branch) && licence.iter().any(|b| b == branch))
}

/// Switch a game between the stable ("live"), "beta" and "charlie" channels. The
/// next library refresh offers that channel's build as an update.
#[tauri::command]
pub async fn set_branch(state: State<'_, AppState>, game_id: String, branch: String) -> CmdResult<()> {
    if !CHANNELS.contains(&branch.as_str()) {
        return Err(CmdError::new("bad_request", "Unknown channel."));
    }
    if state.job_running(&game_id).is_some() {
        return Err(wait_for_task());
    }
    if branch != "live" {
        let ents = state
            .authed(|at| {
                let api = state.api.clone();
                async move { api.entitlements(&at).await }
            })
            .await?
            .entitlements;
        let licence = ents.iter().find(|e| e.game_id == game_id).map(|e| e.branches.clone()).unwrap_or_default();
        if !channel_allowed(&branch, &licence) {
            return Err(CmdError::new("not_entitled", "Your licence doesn't include that channel.").with_msg(Msg::new("err.channelNotIncluded")));
        }
    }
    let mut reg = state.registry.lock().await;
    let Some(mut rec) = reg.get(&game_id).cloned() else {
        return Err(CmdError::new("not_installed", "Install the game first.").with_msg(Msg::new("err.installFirst")));
    };
    rec.branch = branch;
    reg.put(rec);
    reg.save()?;
    Ok(())
}

// ---------------------------------------------------------------- hardware & crash reports

/// Exactly what "Share hardware info" sends (shown in Settings).
#[tauri::command]
pub async fn hardware_report(app: AppHandle) -> CmdResult<serde_json::Value> {
    Ok(serde_json::to_value(crate::reports::collect(&app).await).unwrap_or_default())
}

#[tauri::command]
pub async fn pending_crashes(app: AppHandle) -> CmdResult<Vec<crate::crash::CrashCandidate>> {
    Ok(crate::reports::pending_crashes(&app).await)
}

#[tauri::command]
pub async fn send_crash_report(app: AppHandle, id: String, comment: String) -> CmdResult<String> {
    crate::reports::send(&app, &id, &comment).await
}

#[tauri::command]
pub fn dismiss_crash(app: AppHandle, id: String) {
    crate::reports::dismiss(&app, &id);
}

// ---------------------------------------------------------------- misc

#[tauri::command]
pub async fn open_url(url: String) -> CmdResult<()> {
    let u = url::Url::parse(&url).map_err(|_| CmdError::new("bad_url", "Invalid link."))?;
    if !matches!(u.scheme(), "https" | "http") {
        return Err(CmdError::new("bad_url", "Only web links can be opened."));
    }
    // Debug builds only: automated tests switch the browser off and read the
    // URL from the log. Compiled out of release builds, which always open it.
    #[cfg(debug_assertions)]
    if std::env::var_os("ZIRTOLA_NO_BROWSER").is_some() {
        eprintln!("ZIRTOLA_OPEN_URL={u}");
        return Err(CmdError::new(
            "browser_suppressed",
            format!("Test mode: the browser is switched off (ZIRTOLA_NO_BROWSER). Would open {u}"),
        ));
    }
    let s = u.to_string();
    tauri::async_runtime::spawn_blocking(move || crate::browser::open_web(&s))
        .await
        .map_err(|e| CmdError::new("open_failed", e.to_string()))?
        .map_err(|why| CmdError::new("open_failed", format!("Could not open your web browser ({why}). The link: {u}")))?;
    Ok(())
}

/// A `zirtola://` link the launcher was started with (Windows passes it as an argument).
#[tauri::command]
pub fn startup_deep_link() -> Option<String> {
    crate::startup::ui_alive();
    deep_link_arg(std::env::args())
}

pub fn deep_link_arg<I: IntoIterator<Item = String>>(args: I) -> Option<String> {
    args.into_iter()
        .find(|a| a.starts_with("zirtola://") && a.len() < 512)
}

#[tauri::command]
pub async fn open_install_folder(state: State<'_, AppState>, game_id: String) -> CmdResult<()> {
    let root = install_root(&state, &game_id).await?;
    open::that_detached(&root)?;
    Ok(())
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> CmdResult<Settings> {
    crate::startup::ui_alive();
    Ok(state.settings.lock().await.clone())
}

#[tauri::command]
pub async fn set_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
) -> CmdResult<()> {
    if !settings.library_dir.is_absolute() {
        return Err(CmdError::new(
            "bad_folder",
            "The library folder must be a full path.",
        )
        .with_msg(Msg::new("err.libraryNotAbsolute")));
    }
    let mut s = settings;
    s.parallel_downloads = s.parallel_downloads.clamp(1, 32);
    // (settings saved from the UI are current: never migrated again, whatever the UI sent)
    s.settings_version = crate::state::SETTINGS_VERSION;
    let turned_on = s.share_hardware_info && !state.settings.lock().await.share_hardware_info;
    *state.settings.lock().await = s;
    state.save_settings().await?;
    if turned_on {
        tauri::async_runtime::spawn(crate::reports::report_hardware_if_needed(app));
    }
    Ok(())
}

// ---------------------------------------------------------------- launcher self-update

#[derive(Serialize)]
pub struct LauncherUpdate {
    version: String,
    notes: Option<String>,
    date: Option<String>,
    /// A required launcher update (release record "mandatory"): no "Later".
    mandatory: bool,
    mandatory_reason: Option<String>,
}

/// The launcher's own update feed is on the website, for signed-in accounts
/// that own a game: `{api_base}/v1/launcher/update`, with the launcher's
/// access token. Signed out there is nothing to check (sign-in comes first:
/// the launcher can't do anything without it). Every update is still verified
/// with the updater public key built into the launcher.
async fn launcher_updater(app: &AppHandle, state: &AppState) -> Result<Option<tauri_plugin_updater::Updater>, CmdError> {
    if state.session.lock().await.is_none() {
        return Ok(None);
    }
    let at = state.access_token().await?;
    let endpoint = url::Url::parse(&format!("{}/v1/launcher/update", state.api.base()))
        .map_err(|e| CmdError::new("updater", e.to_string()))?;
    let updater = app
        .updater_builder()
        .endpoints(vec![endpoint])
        .and_then(|b| b.header("Authorization", format!("Bearer {at}")))
        // (the plugin has no limits of its own: a connection that went silent left "Updating the launcher" standing
        // for ever. A limit on silence, not on the whole download.)
        .map(|b| b.configure_client(|c| c.connect_timeout(std::time::Duration::from_secs(15)).read_timeout(std::time::Duration::from_secs(30))))
        .and_then(|b| b.build())
        .map_err(|e| CmdError::new("updater", e.to_string()))?;
    Ok(Some(updater))
}

#[tauri::command]
pub async fn check_launcher_update(app: AppHandle, state: State<'_, AppState>) -> CmdResult<Option<LauncherUpdate>> {
    let Some(updater) = launcher_updater(&app, &state).await? else {
        return Ok(None);
    };
    match updater.check().await {
        Ok(Some(u)) => Ok(Some(LauncherUpdate {
            version: u.version.clone(),
            notes: u.body.clone(),
            date: u.date.map(|d| d.to_string()),
            mandatory: u.raw_json.get("mandatory").and_then(|v| v.as_bool()).unwrap_or(false),
            mandatory_reason: u.raw_json.get("mandatory_reason").and_then(|v| v.as_str()).map(str::to_string).filter(|s| !s.is_empty()),
        })),
        Ok(None) => Ok(None),
        // Linux: until the website lists a Linux build of the launcher there is nothing for this system (and a .deb
        // install without a `linux-x86_64-deb` entry is updated with the next .deb): not an error for the player.
        #[cfg(target_os = "linux")]
        Err(tauri_plugin_updater::Error::TargetNotFound(t)) => {
            log::info!("no launcher update for {t} on the website");
            Ok(None)
        }
        #[cfg(target_os = "linux")]
        Err(tauri_plugin_updater::Error::TargetsNotFound(t)) => {
            log::info!("no launcher update for {t:?} on the website");
            Ok(None)
        }
        Err(e) => Err(CmdError::new("updater", e.to_string())),
    }
}

/// The last launcher update whose setup this launcher started: `<version>\t<unix seconds>` (data folder).
const UPDATE_ATTEMPT_FILE: &str = "launcher-update-attempt.txt";
/// An automatic update (at start) of a version whose setup was already started this long ago and didn't
/// install isn't started again by itself: the player gets the update prompt instead (no update-close-start loop).
const UPDATE_RETRY_AFTER_SECS: u64 = 60 * 60;

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Seconds since this launcher last started the setup of `version`, if it did.
fn update_attempted(data_dir: &std::path::Path, version: &str) -> Option<u64> {
    let s = std::fs::read_to_string(data_dir.join(UPDATE_ATTEMPT_FILE)).ok()?;
    let (v, t) = s.trim().split_once('\t')?;
    (v == version).then(|| unix_now().saturating_sub(t.parse().unwrap_or(0)))
}

#[tauri::command]
pub async fn install_launcher_update(app: AppHandle, state: State<'_, AppState>, auto: Option<bool>) -> CmdResult<()> {
    if !state.jobs.lock().unwrap().is_empty() {
        return Err(CmdError::new(
            "busy",
            "Pause or finish downloads before updating the launcher.",
        )
        .with_msg(Msg::new("err.pauseBeforeLauncherUpdate")));
    }
    let Some(updater) = launcher_updater(&app, &state).await? else {
        return Err(CmdError::new("signed_out", "Sign in to update the launcher.").with_msg(Msg::new("err.signInToUpdate")));
    };
    let Some(update) = updater
        .check()
        .await
        .map_err(|e| CmdError::new("updater", e.to_string()))?
    else {
        return Ok(());
    };
    if crate::reports::GAMES_RUNNING.load(std::sync::atomic::Ordering::SeqCst) > 0 {
        // (the launcher times the game and catches its crash: it can't close for its setup now)
        return Err(CmdError::new("busy", "Close the game before updating the launcher."));
    }
    if auto.unwrap_or(false) {
        if let Some(ago) = update_attempted(&state.data_dir, &update.version).filter(|s| *s < UPDATE_RETRY_AFTER_SECS) {
            // Its setup ran and this is still the old launcher: the setup didn't finish. Starting it again by
            // itself at every start is the loop players saw; the prompt (click to update) still works.
            crate::startup::note(format!(
                "launcher update {}: its setup was started {ago} s ago and didn't install; not starting it again automatically",
                update.version
            ));
            return Err(CmdError::new("update_retry", "The last launcher update didn't finish."));
        }
    }
    let mut downloaded: u64 = 0;
    let handle = app.clone();
    // download() checks the signature against the updater public key built into the launcher.
    let bytes = update
        .download(
            move |chunk, total| {
                downloaded += chunk as u64;
                let _ = handle.emit(
                    "launcher-update-progress",
                    serde_json::json!({ "downloaded": downloaded, "total": total }),
                );
            },
            || {},
        )
        .await
        .map_err(|e| {
            crate::startup::note(format!("launcher update {}: FAILED {e}", update.version));
            match e {
                // (a line that went silent says "error decoding response body")
                tauri_plugin_updater::Error::Reqwest(_) => {
                    CmdError::new("updater", "The launcher's update stopped: nothing more came from the server. Check your internet connection, then try again.")
                }
                e => CmdError::new("updater", e.to_string()),
            }
        })?;
    crate::startup::note(format!("launcher update {}: downloaded and verified ({} bytes)", update.version, bytes.len()));
    // Linux: the updater plugin replaces the AppImage in place (or installs the .deb with the system's permission
    // prompt), then the launcher starts again.
    #[cfg(target_os = "linux")]
    {
        update.install(&bytes).map_err(|e| CmdError::new("updater", e.to_string()))?;
        crate::startup::note(format!("launcher update {}: installed, restarting", update.version));
        app.restart();
    }
    #[cfg(not(target_os = "linux"))]
    {
        if bytes.starts_with(b"PK") {
            // (a zipped bundle: the updater plugin unpacks and runs it, then exits the old way)
            update.install(&bytes).map_err(|e| CmdError::new("updater", e.to_string()))?;
            app.restart();
        }
        let setup = std::env::temp_dir().join(format!("zirtola-launcher-{}-setup.exe", update.version));
        std::fs::write(&setup, &bytes).map_err(|e| CmdError::new("updater", format!("saving the update: {e}")))?;
        let _ = std::fs::write(state.data_dir.join(UPDATE_ATTEMPT_FILE), format!("{}\t{}", update.version, unix_now()));
        crate::selfupdate::run_setup_and_quit(&app, &setup).map_err(|e| CmdError::new("updater", e))?;
        Ok(())
    }
}

pub fn cancel_all_jobs(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    let jobs = state.jobs.lock().unwrap();
    for j in jobs.values() {
        j.cancel.cancel();
    }
    !jobs.is_empty()
}

// ---------------------------------------------------------------- requirements (prereqs.rs)

/// What a game needs on this PC, one row per item. With a game id, the disk
/// check uses its download size and the VC++ installer it ships.
#[tauri::command]
pub async fn prereqs_check(state: State<'_, AppState>, game_id: Option<String>, need_bytes: Option<u64>) -> CmdResult<Vec<crate::prereqs::Item>> {
    let input = prereq_input(&state, game_id.as_deref(), need_bytes).await;
    Ok(tauri::async_runtime::spawn_blocking(move || crate::prereqs::check(&input))
        .await
        .map_err(|e| CmdError::new("prereqs", e.to_string()))?)
}

/// Install the given items (only after the player said yes on the
/// requirements screen). Progress arrives as "prereq-progress" events.
#[tauri::command]
pub async fn prereqs_install(app: AppHandle, state: State<'_, AppState>, ids: Vec<String>, game_id: Option<String>) -> CmdResult<()> {
    let input = prereq_input(&state, game_id.as_deref(), None).await;
    for id in ids {
        let handle = app.clone();
        let r = crate::prereqs::install(&id, &state.dl_http, input.game_root.clone(), move |p| {
            let _ = handle.emit("prereq-progress", &p);
        })
        .await;
        if let Err(e) = r {
            let _ = app.emit(
                "prereq-progress",
                &crate::prereqs::Progress { id: id.clone(), phase: "error", done: 0, total: 0, message: Some(e.message.clone()), message_msg: e.msg.clone() },
            );
            return Err(e);
        }
    }
    Ok(())
}

async fn prereq_input(state: &AppState, game_id: Option<&str>, need_bytes: Option<u64>) -> crate::prereqs::CheckInput {
    let rec = match game_id {
        Some(id) if valid_game_id(id) => state.registry.lock().await.get(id).cloned(),
        _ => None,
    };
    let installed = rec.as_ref().is_some_and(|r| install::installed_manifest(&r.path).ok().flatten().is_some());
    crate::prereqs::CheckInput {
        need_bytes: if installed { 0 } else { need_bytes.unwrap_or(0) },
        install_dir: match &rec {
            Some(r) => r.path.clone(),
            None => state.settings.lock().await.library_dir.clone(),
        },
        game_root: rec.filter(|_| installed).map(|r| r.path),
    }
}

#[cfg(test)]
mod message_tests {
    use super::*;
    use crate::state::msg_test::assert_says;

    #[test]
    fn sign_in_failures_a_player_meets_carry_keys() {
        for text in ["sign-in timed out", "sign-in was not completed (access_denied)"] {
            let e = sign_in_failed(text.into());
            assert_eq!(e.code, "sign_in_failed");
            assert_says(e.msg.as_ref().expect(text), text);
        }
        // the UI recognises a cancelled sign-in by its English and says nothing
        assert!(sign_in_failed("sign-in cancelled".into()).msg.is_none());
        assert!(sign_in_failed("authorization endpoint must be http(s)".into()).msg.is_none());
    }

    #[test]
    fn folder_and_game_errors_say_the_same_in_english() {
        for e in [check_install_dir(Path::new("relative"), "dirt-simulator").unwrap_err(), not_installed(), wait_for_task()] {
            assert_says(e.msg.as_ref().unwrap(), &e.message);
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("x.txt"), b"x").unwrap();
        let e = check_install_dir(dir.path(), "dirt-simulator").unwrap_err();
        assert_eq!(e.msg.as_ref().map(|m| m.key), Some("err.folderNotEmpty"));
        assert_says(e.msg.as_ref().unwrap(), &e.message);
        let e = check_install_dir(&dir.path().join("x.txt"), "dirt-simulator").unwrap_err();
        assert_says(e.msg.as_ref().unwrap(), &e.message);
    }
}

#[cfg(test)]
mod channel_tests {
    use super::channel_allowed;

    fn lic(b: &[&str]) -> Vec<String> {
        b.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn stable_always_beta_and_charlie_only_with_their_own_branch() {
        assert!(channel_allowed("live", &lic(&[])));
        assert!(channel_allowed("charlie", &lic(&["live", "charlie"])));
        assert!(!channel_allowed("charlie", &lic(&["live", "beta"])));
        assert!(!channel_allowed("beta", &lic(&["live", "charlie"])));
        assert!(channel_allowed("beta", &lic(&["live", "beta", "charlie"])));
        // a branch the launcher doesn't know is never followed, even if the licence has it
        assert!(!channel_allowed("internal", &lic(&["live", "internal"])));
    }
}

#[cfg(test)]
mod no_download_tests {
    use super::{first_install_channels, nothing_to_download};
    use zirtola_core::api::ApiError;

    fn lic(b: &[&str]) -> Vec<String> {
        b.iter().map(|s| s.to_string()).collect()
    }

    fn says(status: u16, code: &str) -> Result<(), ApiError> {
        Err(ApiError::Api { status, code: code.into(), message: String::new(), details: None })
    }

    #[test]
    fn asks_the_channels_a_first_install_would() {
        assert_eq!(first_install_channels(&lic(&["live"])), ["live"]);
        assert_eq!(first_install_channels(&lic(&["live", "beta", "charlie"])), ["live", "beta"]);
        assert_eq!(first_install_channels(&lic(&[])), ["live"]);
    }

    #[test]
    fn install_is_hidden_only_when_every_channel_has_no_build() {
        let none = || says(404, "no_build");
        assert!(nothing_to_download(&[none()]));
        assert!(nothing_to_download(&[none(), none()]));
        assert!(!nothing_to_download(&[none(), Ok(())]), "a beta build only");
        assert!(!nothing_to_download(&[none(), says(503, "http_503")]), "not sure: Install stays");
        assert!(!nothing_to_download::<()>(&[]));
    }
}
