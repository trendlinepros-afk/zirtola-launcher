//! The language choice the launcher and the game share (docs/localization.md):
//! `%LOCALAPPDATA%\Zirtola\settings\language.json`, `{"version":1,"locale":"de","set_by":"user","updated_at":"…"}`.
//! The launcher writes it when the player picks (first start or Settings > Language); the game writes it from its
//! own Settings with `set_by: "game"`. Every game start gets `-culture=<code>` from it.

use crate::state::CmdError;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The codes the launcher and the game have (the website's list).
pub const SUPPORTED: [&str; 11] = ["en", "es", "pt-BR", "de", "fr", "ru", "pl", "it", "tr", "zh-CN", "ja"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LanguageChoice {
    pub locale: String,
    pub set_by: String,
}

#[derive(Serialize, Deserialize)]
struct LanguageFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    locale: String,
    #[serde(default)]
    set_by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    updated_at: Option<String>,
}

/// One of ours for a tag (case and `_` don't matter; `pt`/`pt-PT` -> pt-BR, `zh`/`zh-Hans` -> zh-CN, `de-AT` -> de).
pub fn normalize(raw: &str) -> Option<&'static str> {
    let tag = raw.trim().replace('_', "-").to_ascii_lowercase();
    if tag.is_empty() || tag.len() > 35 {
        return None;
    }
    if let Some(s) = SUPPORTED.iter().find(|s| s.to_ascii_lowercase() == tag) {
        return Some(s);
    }
    let base = tag.split('-').next().unwrap_or("");
    match base {
        "pt" => Some("pt-BR"),
        "zh" => {
            let traditional = ["zh-hant", "zh-tw", "zh-hk", "zh-mo"].iter().any(|p| tag.starts_with(p));
            (!traditional).then_some("zh-CN")
        }
        _ => SUPPORTED.iter().find(|s| **s == base).copied(),
    }
}

/// `%LOCALAPPDATA%\Zirtola\settings\language.json` (LOCALAPPDATA from the environment, so a test profile can point it
/// elsewhere); on Linux `$XDG_CONFIG_HOME/Zirtola/settings/language.json` (default `~/.config/...`, paths.rs).
pub fn file_path() -> Option<PathBuf> {
    let base = crate::paths::shared_config()?;
    Some(base.join("Zirtola").join("settings").join("language.json"))
}

pub fn read_from(path: &Path) -> Option<LanguageChoice> {
    let text = std::fs::read_to_string(path).ok()?;
    let f: LanguageFile = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let locale = normalize(&f.locale)?;
    Some(LanguageChoice { locale: locale.to_string(), set_by: f.set_by })
}

/// Written to a temporary file next to it, then renamed over it, so a reader (the game) never sees half a file.
pub fn write_to(path: &Path, locale: &str, set_by: &str) -> std::io::Result<()> {
    let dir = path.parent().ok_or_else(|| std::io::Error::other("no folder"))?;
    std::fs::create_dir_all(dir)?;
    let body = LanguageFile {
        version: 1,
        locale: locale.to_string(),
        set_by: set_by.to_string(),
        updated_at: Some(chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()),
    };
    let json = serde_json::to_string_pretty(&body).map_err(std::io::Error::other)?;
    let tmp = dir.join(format!("language.json.{}.tmp", std::process::id()));
    std::fs::write(&tmp, json.as_bytes())?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// The choice in the shared file, if there is a valid one.
pub fn current() -> Option<LanguageChoice> {
    read_from(&file_path()?)
}

/// `-culture=<code>` for a game start, from the file as it is now (None when nothing was chosen).
pub fn culture_arg() -> Option<String> {
    current().map(|c| format!("-culture={}", c.locale))
}

#[tauri::command]
pub fn get_language() -> Option<LanguageChoice> {
    current()
}

#[tauri::command]
pub fn set_language(locale: String) -> Result<(), CmdError> {
    let Some(code) = normalize(&locale) else {
        return Err(CmdError::new("bad_request", "Unknown language."));
    };
    let Some(path) = file_path() else {
        return Err(CmdError::new("error", "LOCALAPPDATA is not set."));
    };
    write_to(&path, code, "user").map_err(|e| CmdError::new("error", format!("Couldn't save {}: {e}", path.display())))?;
    log::info!("language set to {code}");
    crate::startup::note(format!("language set to {code}"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_tags() {
        assert_eq!(normalize("de"), Some("de"));
        assert_eq!(normalize("DE-at"), Some("de"));
        assert_eq!(normalize("pt_br"), Some("pt-BR"));
        assert_eq!(normalize("pt-PT"), Some("pt-BR"));
        assert_eq!(normalize("zh-Hans"), Some("zh-CN"));
        assert_eq!(normalize("zh-TW"), None);
        assert_eq!(normalize("en-GB"), Some("en"));
        assert_eq!(normalize("nl"), None);
        assert_eq!(normalize(""), None);
    }

    #[test]
    fn writes_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("zl-lang-{}", std::process::id()));
        let p = dir.join("settings").join("language.json");
        write_to(&p, "ru", "user").unwrap();
        assert_eq!(read_from(&p), Some(LanguageChoice { locale: "ru".into(), set_by: "user".into() }));
        // the game's own write, with a BOM and an unknown field, still reads
        std::fs::write(&p, "\u{feff}{\"version\":2,\"locale\":\"ja\",\"set_by\":\"game\",\"extra\":1}").unwrap();
        assert_eq!(read_from(&p).unwrap().locale, "ja");
        std::fs::write(&p, "{\"locale\":\"xx\"}").unwrap();
        assert_eq!(read_from(&p), None);
        std::fs::write(&p, "not json").unwrap();
        assert_eq!(read_from(&p), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
