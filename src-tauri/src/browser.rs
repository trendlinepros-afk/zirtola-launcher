//! Opening a web link in the player's browser.
//!
//! Windows and macOS: the `open` crate (ShellExecute / `open`), as before.
//!
//! Linux: a chain of openers, because no single one is there on every desktop, and an AppImage's environment can
//! break the one that is. An AppImage's AppRun (and the GTK hook Tauri bundles) points `LD_LIBRARY_PATH`, `PATH`,
//! `XDG_DATA_DIRS`, the GIO/GTK/GDK-pixbuf/GStreamer module paths and more at the AppImage's own mount
//! (`/tmp/.mount_*`). A browser started with those loads the launcher's bundled libraries instead of its own and
//! fails or crashes, and so can `xdg-open`, `gio` and their helpers. So every child here gets the player's own
//! environment back: entries under the mount are removed and AppImage-only variables are dropped (`host_env`).
//! Each opener runs with stdin/stdout/stderr detached (a closed terminal can't fail it) in its own process group,
//! and the next one is tried when it is missing or exits with an error. The order: `xdg-open`, `gio open`,
//! `$BROWSER`, the xdg-desktop-portal OpenURI call (over `gdbus`, then `busctl`), `kde-open`, then common browsers.
//!
//! Opening can still fail (no browser at all, a sandbox): callers never treat that as fatal. Sign-in shows its link
//! with a Copy button whatever happens here.

use std::ffi::OsString;

/// Opens `url` (http/https only; checked by the callers). Ok: how it was opened. Err: every attempt and why it failed,
/// for the log and the screen.
pub fn open_web(url: &str) -> Result<String, String> {
    #[cfg(target_os = "linux")]
    {
        linux::open(url)
    }
    #[cfg(not(target_os = "linux"))]
    {
        open::that_detached(url).map(|_| "system default".to_string()).map_err(|e| e.to_string())
    }
}

/// The variables an AppImage sets for itself, never for the programs it starts.
const APPIMAGE_ONLY: &[&str] = &["APPDIR", "APPIMAGE", "ARGV0", "OWD", "APPIMAGE_UUID"];

/// The player's own environment for a child process, from the launcher's (`vars`). `mounts`: the AppImage's mount
/// folders (`$APPDIR`, plus anything under `/tmp/.mount_`). A variable that is a path list loses the entries under a
/// mount (and goes when none are left); one that is a single path under a mount goes. `GDK_BACKEND=x11` goes too
/// when running from an AppImage: the GTK hook forces it for the launcher's own window and it is not the player's
/// setting. Outside an AppImage nothing changes but the AppImage-only names (which aren't set then anyway).
pub fn host_env(vars: impl IntoIterator<Item = (OsString, OsString)>) -> Vec<(OsString, OsString)> {
    let vars: Vec<(OsString, OsString)> = vars.into_iter().collect();
    let appdir = vars
        .iter()
        .find(|(k, _)| k == "APPDIR")
        .map(|(_, v)| v.to_string_lossy().trim_end_matches('/').to_string())
        .filter(|v| !v.is_empty() && v != "/");
    let in_appimage = appdir.is_some() || vars.iter().any(|(k, _)| k == "APPIMAGE");
    let under_mount = |p: &str| {
        let p = p.trim();
        p.starts_with("/tmp/.mount_")
            || appdir.as_deref().is_some_and(|a| p == a || p.starts_with(&format!("{a}/")))
    };
    let mut out = Vec::with_capacity(vars.len());
    for (k, v) in vars {
        let name = k.to_string_lossy().to_string();
        if APPIMAGE_ONLY.contains(&name.as_str()) {
            continue;
        }
        if in_appimage && name == "GDK_BACKEND" && v == "x11" {
            continue;
        }
        let Some(val) = v.to_str() else {
            out.push((k, v));
            continue;
        };
        if !val.contains('/') {
            out.push((k, v));
            continue;
        }
        let sep = if name == "LD_PRELOAD" && !val.contains(':') { ' ' } else { ':' };
        let parts: Vec<&str> = val.split(sep).collect();
        let kept: Vec<&str> = parts.iter().copied().filter(|p| !under_mount(p)).collect();
        if kept.len() == parts.len() {
            out.push((k, v));
        } else if kept.iter().any(|p| !p.trim().is_empty()) {
            out.push((k, OsString::from(kept.join(&sep.to_string()))));
        } else if name == "PATH" {
            out.push((k, OsString::from("/usr/local/bin:/usr/bin:/bin")));
        }
        // (else: only mount entries; dropped)
    }
    if !out.iter().any(|(k, _)| k == "PATH") {
        out.push(("PATH".into(), "/usr/local/bin:/usr/bin:/bin".into()));
    }
    out
}

/// The commands `$BROWSER` names (a `:`-separated list; `%s` is the link, else the link goes last).
pub fn browser_var_commands(browser: &str, url: &str) -> Vec<Vec<String>> {
    browser
        .split(':')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .filter_map(|c| {
            let mut words: Vec<String> = c.split_whitespace().map(str::to_string).collect();
            if words.is_empty() {
                return None;
            }
            if words.iter().any(|w| w.contains("%s")) {
                for w in &mut words {
                    *w = w.replace("%s", url);
                }
            } else {
                words.push(url.to_string());
            }
            Some(words)
        })
        .collect()
}

/// Every opener to try, in order, as argv lists.
pub fn openers(url: &str, browser_var: Option<&str>) -> Vec<Vec<String>> {
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let mut list = vec![s(&["xdg-open", url]), s(&["gio", "open", url])];
    if let Some(b) = browser_var {
        list.extend(browser_var_commands(b, url));
    }
    // xdg-desktop-portal: works in Flatpak/Snap sandboxes and on desktops with no xdg-utils.
    list.push(s(&[
        "gdbus", "call", "--session", "--dest", "org.freedesktop.portal.Desktop",
        "--object-path", "/org/freedesktop/portal/desktop",
        "--method", "org.freedesktop.portal.OpenURI.OpenURI", "", url, "{}",
    ]));
    list.push(s(&[
        "busctl", "--user", "call", "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.OpenURI", "OpenURI", "ssa{sv}", "", url, "0",
    ]));
    list.push(s(&["kde-open", url]));
    for b in ["firefox", "chromium", "google-chrome-stable", "google-chrome", "brave", "brave-browser", "microsoft-edge-stable", "vivaldi-stable", "librewolf", "epiphany"] {
        list.push(s(&[b, url]));
    }
    list
}

#[cfg(target_os = "linux")]
mod linux {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    /// How long an opener gets to fail. One still running then has handed the link on (xdg-open can stay
    /// running as the browser itself).
    const SETTLE: Duration = Duration::from_millis(2500);

    pub fn open(url: &str) -> Result<String, String> {
        let env = super::host_env(std::env::vars_os());
        let browser = env.iter().find(|(k, _)| k == "BROWSER").and_then(|(_, v)| v.to_str().map(str::to_string));
        let mut why = Vec::new();
        for argv in super::openers(url, browser.as_deref()) {
            let name = argv[0].clone();
            match run(&argv, &env) {
                Ok(()) => {
                    if !why.is_empty() {
                        log::info!("browser: opened with {name} after: {}", why.join("; "));
                    }
                    return Ok(name);
                }
                Err(e) if e.is_empty() => {} // not installed: not worth a line
                Err(e) => why.push(format!("{name}: {e}")),
            }
        }
        if why.is_empty() {
            why.push("no opener is installed (xdg-open, gio, gdbus, busctl, a browser)".into());
        }
        Err(why.join("; "))
    }

    /// Err("") = the program isn't installed.
    fn run(argv: &[String], env: &[(std::ffi::OsString, std::ffi::OsString)]) -> Result<(), String> {
        // stderr to a scratch file, not a pipe: a browser started by the opener inherits it, and a pipe nobody reads
        // could block it; a file only fills up.
        let err_path = std::env::temp_dir().join(format!("zirtola-open-{}-{}.txt", std::process::id(), argv[0].replace('/', "_")));
        let err_file = std::fs::File::create(&err_path).ok();
        let mut cmd = Command::new(&argv[0]);
        cmd.args(&argv[1..])
            .env_clear()
            .envs(env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(err_file.map(Stdio::from).unwrap_or_else(Stdio::null))
            .current_dir(std::env::var_os("HOME").unwrap_or_else(|| "/".into()))
            .process_group(0);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let _ = std::fs::remove_file(&err_path);
                return Err(String::new());
            }
            Err(e) => {
                let _ = std::fs::remove_file(&err_path);
                return Err(format!("could not start: {e}"));
            }
        };
        let start = Instant::now();
        let result = loop {
            match child.try_wait() {
                Ok(Some(st)) if st.success() => break Ok(()),
                Ok(Some(st)) => {
                    let text = std::fs::read_to_string(&err_path).unwrap_or_default();
                    let text: String = text.trim().chars().take(300).collect();
                    // a shell's "command not found"
                    break Err(if st.code() == Some(127) && text.is_empty() { String::new() } else { format!("{st}{}{text}", if text.is_empty() { "" } else { ": " }) });
                }
                Ok(None) if start.elapsed() >= SETTLE => {
                    // Still running: handed on. Reap it whenever it ends.
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                    break Ok(());
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(e) => break Err(format!("could not watch it: {e}")),
            }
        };
        let _ = std::fs::remove_file(&err_path);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        pairs.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect()
    }
    fn get<'a>(e: &'a [(OsString, OsString)], k: &str) -> Option<&'a str> {
        e.iter().find(|(n, _)| n == k).and_then(|(_, v)| v.to_str())
    }

    #[test]
    fn appimage_paths_are_removed_from_the_childs_environment() {
        let out = host_env(env(&[
            ("APPDIR", "/tmp/.mount_ZirtolXyZ"),
            ("APPIMAGE", "/home/p/Apps/Zirtola.AppImage"),
            ("ARGV0", "./Zirtola.AppImage"),
            ("OWD", "/home/p"),
            ("PATH", "/tmp/.mount_ZirtolXyZ/usr/bin:/usr/local/bin:/usr/bin"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_ZirtolXyZ/usr/lib:/tmp/.mount_ZirtolXyZ/usr/lib/x86_64-linux-gnu"),
            ("XDG_DATA_DIRS", "/tmp/.mount_ZirtolXyZ/usr/share:/usr/local/share:/usr/share"),
            ("GIO_MODULE_DIR", "/tmp/.mount_ZirtolXyZ/usr/lib/gio/modules"),
            ("GDK_PIXBUF_MODULE_FILE", "/tmp/.mount_ZirtolXyZ/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache"),
            ("GTK_PATH", "/tmp/.mount_ZirtolXyZ/usr/lib/gtk-3.0"),
            ("GDK_BACKEND", "x11"),
            ("HOME", "/home/p"),
            ("DISPLAY", ":0"),
            ("BROWSER", "firefox"),
        ]));
        for gone in ["APPDIR", "APPIMAGE", "ARGV0", "OWD", "LD_LIBRARY_PATH", "GIO_MODULE_DIR", "GDK_PIXBUF_MODULE_FILE", "GTK_PATH", "GDK_BACKEND"] {
            assert_eq!(get(&out, gone), None, "{gone} should be gone");
        }
        assert_eq!(get(&out, "PATH"), Some("/usr/local/bin:/usr/bin"));
        assert_eq!(get(&out, "XDG_DATA_DIRS"), Some("/usr/local/share:/usr/share"));
        assert_eq!(get(&out, "HOME"), Some("/home/p"));
        assert_eq!(get(&out, "DISPLAY"), Some(":0"));
        assert_eq!(get(&out, "BROWSER"), Some("firefox"));
    }

    #[test]
    fn the_players_own_settings_stay() {
        // Not an AppImage (the .deb / a plain binary): nothing but AppImage names changes.
        let vars = env(&[
            ("PATH", "/home/p/bin:/usr/bin"),
            ("LD_LIBRARY_PATH", "/opt/cuda/lib64"),
            ("GDK_BACKEND", "x11"),
            ("XDG_DATA_DIRS", "/usr/share"),
        ]);
        assert_eq!(host_env(vars.clone()), vars);
        // In an AppImage, the player's own LD_LIBRARY_PATH entries stay; the mount's go.
        let out = host_env(env(&[
            ("APPDIR", "/tmp/.mount_Z"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_Z/usr/lib:/opt/cuda/lib64"),
            ("GDK_BACKEND", "wayland"),
        ]));
        assert_eq!(get(&out, "LD_LIBRARY_PATH"), Some("/opt/cuda/lib64"));
        assert_eq!(get(&out, "GDK_BACKEND"), Some("wayland"));
        // A PATH made only of mount entries falls back to the system's.
        let out = host_env(env(&[("APPDIR", "/tmp/.mount_Z"), ("PATH", "/tmp/.mount_Z/usr/bin")]));
        assert_eq!(get(&out, "PATH"), Some("/usr/local/bin:/usr/bin:/bin"));
        // An APPDIR somewhere else (extracted AppImage) is matched by its own path, not a prefix of a sibling.
        let out = host_env(env(&[("APPDIR", "/home/p/squashfs-root"), ("PATH", "/home/p/squashfs-root/usr/bin:/home/p/squashfs-root2/bin:/usr/bin")]));
        assert_eq!(get(&out, "PATH"), Some("/home/p/squashfs-root2/bin:/usr/bin"));
    }

    #[test]
    fn browser_variable_and_opener_order() {
        let u = "https://example.test/a?b=1";
        assert_eq!(browser_var_commands("firefox", u), vec![vec!["firefox".to_string(), u.into()]]);
        assert_eq!(
            browser_var_commands("w3m:chromium --new-window %s", u),
            vec![vec!["w3m".to_string(), u.into()], vec!["chromium".into(), "--new-window".into(), u.into()]]
        );
        assert!(browser_var_commands(" : ", u).is_empty());
        let list = openers(u, Some("firefox"));
        let firsts: Vec<&str> = list.iter().map(|a| a[0].as_str()).collect();
        assert_eq!(&firsts[..5], &["xdg-open", "gio", "firefox", "gdbus", "busctl"]);
        assert!(list.iter().all(|a| a.iter().any(|w| w == u)), "every opener gets the link");
        assert_eq!(openers(u, None)[2][0], "gdbus");
    }
}
