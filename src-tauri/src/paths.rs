//! The player's own folders, per system.
//!
//! | what                                  | Windows          | Linux                                        |
//! |---------------------------------------|------------------|----------------------------------------------|
//! | launcher logs (`Zirtola Launcher\..`) | `%LOCALAPPDATA%` | `$XDG_DATA_HOME` (`~/.local/share`)          |
//! | settings shared with the game         | `%LOCALAPPDATA%` | `$XDG_CONFIG_HOME` (`~/.config`)             |
//! | an Unreal game's `<Project>/Saved`    | `%LOCALAPPDATA%` | `$HOME/.config/Epic` (Unreal ignores XDG)    |
//! | default games library                 | `C:\Zirtola Games` | `$XDG_DATA_HOME/ZirtolaGames`              |
//!
//! The launcher's own data folder (settings, installs, playtime queue) comes from Tauri (`app_data_dir`):
//! `%APPDATA%\com.zirtola.launcher` on Windows, `$XDG_DATA_HOME/com.zirtola.launcher` on Linux.

use std::path::PathBuf;

/// `$HOME` (Linux).
#[cfg(not(windows))]
pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// An XDG base directory: the variable when it holds an absolute path (the spec says to ignore a relative one),
/// else `$HOME/<default>`.
#[cfg(not(windows))]
fn xdg(var: &str, default: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home().map(|h| h.join(default)))
}

/// Per-user application data: `%LOCALAPPDATA%` / `$XDG_DATA_HOME` (default `~/.local/share`).
pub fn local_data() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        xdg("XDG_DATA_HOME", ".local/share")
    }
}

/// Where settings shared with the games live (`Zirtola/settings/...`): `%LOCALAPPDATA%` / `$XDG_CONFIG_HOME`
/// (default `~/.config`).
pub fn shared_config() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        xdg("XDG_CONFIG_HOME", ".config")
    }
}

/// The folder an Unreal game's `<Project>/Saved` is in: `%LOCALAPPDATA%` on Windows, `$HOME/.config/Epic` on
/// Linux (FUnixPlatformProcess::UserSettingsDir, which reads `$HOME` only, not `$XDG_CONFIG_HOME`).
pub fn unreal_user_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        home().map(|h| h.join(".config").join("Epic"))
    }
}

/// The value of a `%VAR%` a catalogue save location starts with. Windows: the variable itself. Linux: the folder
/// the same game uses there: `%LOCALAPPDATA%` and `%APPDATA%` -> the Unreal user folder, `%USERPROFILE%` -> `$HOME`.
pub fn profile_var(name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os(name).map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        match name {
            "LOCALAPPDATA" | "APPDATA" => unreal_user_dir(),
            "USERPROFILE" => home(),
            _ => None,
        }
    }
}

/// The default parent folder for new installs.
pub fn default_library() -> PathBuf {
    #[cfg(windows)]
    {
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        PathBuf::from(format!("{drive}\\Zirtola Games"))
    }
    #[cfg(not(windows))]
    {
        local_data()
            .unwrap_or_else(|| std::env::temp_dir())
            .join("ZirtolaGames")
    }
}
