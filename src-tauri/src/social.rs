//! Friends, presence and multiplayer game invites (the website's `/api/launcher/v1/social/*`, docs/SOCIAL_API.md
//! there). The UI polls `social_inbox` every ~15 s and sends a launcher heartbeat every ~30 s while signed in;
//! accepting an invite answers a join ticket that `launch_game` hands to the game (see commands.rs).

use crate::state::{AppState, CmdError, CmdResult};
use serde_json::{json, Value};
use tauri::State;
use zirtola_core::install::valid_game_id;

/// Ids the website hands out (cuid): letters, digits, `_` and `-`.
pub fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn bad(what: &str) -> CmdError {
    CmdError::new("bad_request", format!("Unknown {what}."))
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

async fn get(state: &State<'_, AppState>, path: String) -> CmdResult<Value> {
    state
        .authed(|at| {
            let api = state.api.clone();
            let p = path.clone();
            async move { api.social_get(&at, &p).await }
        })
        .await
}

async fn post(state: &State<'_, AppState>, path: String, body: Value) -> CmdResult<Value> {
    state
        .authed(|at| {
            let api = state.api.clone();
            let (p, b) = (path.clone(), body.clone());
            async move { api.social_post(&at, &p, &b).await }
        })
        .await
}

async fn delete(state: &State<'_, AppState>, path: String) -> CmdResult<Value> {
    state
        .authed(|at| {
            let api = state.api.clone();
            let p = path.clone();
            async move { api.social_delete(&at, &p).await }
        })
        .await
}

/// Friends with presence, and pending friend requests. `game_id`: whether each friend can be invited to that game.
#[tauri::command]
pub async fn social_friends(state: State<'_, AppState>, game_id: Option<String>) -> CmdResult<Value> {
    let q = match game_id.as_deref() {
        Some(g) if valid_game_id(g) => format!("?game={g}"),
        Some(_) => return Err(bad("game")),
        None => String::new(),
    };
    get(&state, format!("friends{q}")).await
}

/// Live game invites both ways and the friend-request count.
#[tauri::command]
pub async fn social_inbox(state: State<'_, AppState>) -> CmdResult<Value> {
    get(&state, "inbox".into()).await
}

/// The launcher's heartbeat (online: false = signing out / closing).
#[tauri::command]
pub async fn social_presence(state: State<'_, AppState>, online: bool) -> CmdResult<Value> {
    post(&state, "presence".into(), json!({ "source": "launcher", "online": online })).await
}

#[tauri::command]
pub async fn social_friend_request(state: State<'_, AppState>, username: String) -> CmdResult<Value> {
    let name = username.trim().trim_start_matches('@').to_string();
    if name.is_empty() || name.len() > 64 {
        return Err(CmdError::new("bad_request", "Type a Zirtola username."));
    }
    post(&state, "friends/requests".into(), json!({ "username": name })).await
}

/// accept | decline (decline also cancels one you sent).
#[tauri::command]
pub async fn social_friend_request_action(state: State<'_, AppState>, id: String, action: String) -> CmdResult<Value> {
    if !valid_id(&id) || !matches!(action.as_str(), "accept" | "decline") {
        return Err(bad("request"));
    }
    post(&state, format!("friends/requests/{id}/{action}"), json!({})).await
}

#[tauri::command]
pub async fn social_remove_friend(state: State<'_, AppState>, user_id: String) -> CmdResult<Value> {
    if !valid_id(&user_id) {
        return Err(bad("friend"));
    }
    delete(&state, format!("friends/{user_id}")).await
}

#[tauri::command]
pub async fn social_block(state: State<'_, AppState>, user_id: String) -> CmdResult<Value> {
    if !valid_id(&user_id) {
        return Err(bad("member"));
    }
    post(&state, "blocks".into(), json!({ "user_id": user_id })).await
}

/// Invite a friend to play a game. The answer says who hosts (the stronger PC).
#[tauri::command]
pub async fn social_invite(state: State<'_, AppState>, user_id: String, game_id: String) -> CmdResult<Value> {
    if !valid_id(&user_id) || !valid_game_id(&game_id) {
        return Err(bad("friend or game"));
    }
    post(&state, "invites".into(), json!({ "to_user_id": user_id, "game_id": game_id })).await
}

/// accept | decline | cancel. accept answers `invite.join_ticket` (for the guest) to start the game with.
#[tauri::command]
pub async fn social_invite_action(state: State<'_, AppState>, id: String, action: String) -> CmdResult<Value> {
    if !valid_id(&id) || !matches!(action.as_str(), "accept" | "decline" | "cancel") {
        return Err(bad("invite"));
    }
    post(&state, format!("invites/{id}/{action}"), json!({})).await
}

#[tauri::command]
pub async fn social_invite_get(state: State<'_, AppState>, id: String) -> CmdResult<Value> {
    if !valid_id(&id) {
        return Err(bad("invite"));
    }
    get(&state, format!("invites/{}", enc(&id))).await
}

/// A join ticket is a compact JWT: base64url parts and dots.
pub fn valid_ticket(t: &str) -> bool {
    !t.is_empty() && t.len() <= 4096 && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_tickets_are_checked() {
        assert!(valid_id("cmabc123_x-y"));
        assert!(!valid_id(""));
        assert!(!valid_id("../admin"));
        assert!(!valid_id("a b"));
        assert!(!valid_id(&"a".repeat(65)));
        assert!(valid_ticket("eyJhbGciOiJFZERTQSJ9.eyJzdWIiOiJ4In0.c2ln"));
        assert!(!valid_ticket("eyJ x"));
        assert!(!valid_ticket("a\"b"));
    }
}
