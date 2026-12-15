//! Linux: registering the launcher for `zirtola://` links (the website's "open in launcher" links) without
//! desktop-file-utils or xdg-utils.
//!
//! tauri-plugin-deep-link's `register` writes the handler's .desktop file and then runs `update-desktop-database` and
//! `xdg-mime default`. On a desktop without those (Arch without desktop-file-utils / xdg-utils) the first command
//! fails ("exit status 127") and the default is never set. This does the same by writing the files directly:
//! `$XDG_DATA_HOME/applications/<bin>-handler.desktop` (the plugin's own file name, so an old file from it is
//! updated, not duplicated) and the `x-scheme-handler/zirtola` default in `$XDG_CONFIG_HOME/mimeapps.list`. It runs on
//! every start, so a moved or renamed AppImage is followed. `update-desktop-database` still runs when it's there (a
//! cache some desktops read), and its absence is not an error.
//!
//! Sign-in does not depend on any of this: it comes back over a loopback address (auth.rs).

pub const SCHEME_MIME: &str = "x-scheme-handler/zirtola";

/// A desktop-entry `Exec` argument, quoted per the Desktop Entry spec (inside double quotes, `"`, `` ` ``, `$` and
/// `\` are escaped with a backslash; then the file format's own escaping doubles every backslash). A `%` is doubled.
pub fn exec_arg(path: &str) -> String {
    let mut q = String::from("\"");
    for c in path.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                q.push('\\');
                q.push(c);
            }
            '%' => q.push_str("%%"),
            _ => q.push(c),
        }
    }
    q.push('"');
    q.replace('\\', "\\\\")
}

pub fn desktop_entry(name: &str, exec_path: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={name}\nExec={} %u\nTerminal=false\nMimeType={SCHEME_MIME};\nNoDisplay=true\n",
        exec_arg(exec_path)
    )
}

/// `mimeapps` with `mime` defaulting to `desktop` in [Default Applications] (the line replaced if it is there, the
/// section made if not) and listed first in [Added Associations]. Every other line stays as it was.
pub fn set_default(mimeapps: &str, mime: &str, desktop: &str) -> String {
    let mut lines: Vec<String> = mimeapps.lines().map(str::to_string).collect();
    let key = format!("{mime}=");

    // [Default Applications]: one value, ours.
    set_in_section(&mut lines, "[Default Applications]", &key, |_| format!("{key}{desktop};"));
    // [Added Associations]: ours first, the others kept.
    set_in_section(&mut lines, "[Added Associations]", &key, |old| {
        let rest: Vec<&str> = old
            .map(|v| v.split(';').map(str::trim).filter(|d| !d.is_empty() && *d != desktop).collect())
            .unwrap_or_default();
        let mut all = vec![desktop];
        all.extend(rest);
        format!("{key}{};", all.join(";"))
    });
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn set_in_section(lines: &mut Vec<String>, header: &str, key: &str, value: impl FnOnce(Option<&str>) -> String) {
    let start = lines.iter().position(|l| l.trim() == header);
    let Some(start) = start else {
        if lines.last().is_some_and(|l| !l.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push(header.to_string());
        lines.push(value(None));
        return;
    };
    let end = lines[start + 1..]
        .iter()
        .position(|l| l.trim_start().starts_with('['))
        .map(|i| start + 1 + i)
        .unwrap_or(lines.len());
    if let Some(i) = (start + 1..end).find(|&i| lines[i].trim_start().starts_with(key)) {
        let old = lines[i].trim_start()[key.len()..].to_string();
        lines[i] = value(Some(&old));
        // A second line for the same key would win in some readers: drop it.
        let dups: Vec<usize> = (i + 1..end).filter(|&j| lines[j].trim_start().starts_with(key)).collect();
        for j in dups.into_iter().rev() {
            lines.remove(j);
        }
    } else {
        // after the section's last non-blank line
        let mut at = end;
        while at > start + 1 && lines[at - 1].trim().is_empty() {
            at -= 1;
        }
        lines.insert(at, value(None));
    }
}

/// Register for `zirtola://` (Linux only; elsewhere the installer does it). Never fails the start: returns what
/// happened for the startup log.
#[cfg(target_os = "linux")]
pub fn register(product_name: &str) -> String {
    use std::path::PathBuf;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let dir_from = |var: &str, rel: &str| {
        std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| home.as_ref().map(|h| h.join(rel)))
    };
    let (Some(data), Some(config)) = (dir_from("XDG_DATA_HOME", ".local/share"), dir_from("XDG_CONFIG_HOME", ".config")) else {
        return "zirtola:// links: no home folder".into();
    };
    // The AppImage file itself, not its temporary mount.
    let exe = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok());
    let Some(exe) = exe else { return "zirtola:// links: can't tell where the launcher is".into() };
    let bin = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_else(|| "zirtola-launcher".into());
    let file_name = format!("{bin}-handler.desktop");
    let apps = data.join("applications");
    let desktop_path = apps.join(&file_name);
    let entry = desktop_entry(product_name, &exe.to_string_lossy());
    let mut notes = Vec::new();
    if std::fs::read_to_string(&desktop_path).ok().as_deref() != Some(entry.as_str()) {
        if let Err(e) = std::fs::create_dir_all(&apps).and_then(|_| std::fs::write(&desktop_path, &entry)) {
            return format!("zirtola:// links: could not write {}: {e}", desktop_path.display());
        }
        notes.push(format!("wrote {}", desktop_path.display()));
    }
    let mimeapps = config.join("mimeapps.list");
    let old = std::fs::read_to_string(&mimeapps).unwrap_or_default();
    let new = set_default(&old, SCHEME_MIME, &file_name);
    if new != old {
        let tmp = mimeapps.with_extension("list.zirtola-tmp");
        let res = std::fs::create_dir_all(&config)
            .and_then(|_| std::fs::write(&tmp, &new))
            .and_then(|_| std::fs::rename(&tmp, &mimeapps));
        match res {
            Ok(()) => notes.push(format!("set the default in {}", mimeapps.display())),
            Err(e) => return format!("zirtola:// links: could not write {}: {e}", mimeapps.display()),
        }
    }
    // The old per-user location some desktops still read: fix an entry there, never create the file.
    let legacy = apps.join("mimeapps.list");
    if let Ok(old) = std::fs::read_to_string(&legacy) {
        if old.contains(&format!("{SCHEME_MIME}=")) {
            let new = set_default(&old, SCHEME_MIME, &file_name);
            if new != old && std::fs::write(&legacy, new).is_ok() {
                notes.push(format!("fixed {}", legacy.display()));
            }
        }
    }
    // Optional cache; fine when the tool isn't installed.
    if !notes.is_empty() {
        let _ = std::process::Command::new("update-desktop-database")
            .arg(&apps)
            .env_clear()
            .envs(crate::browser::host_env(std::env::vars_os()))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    if notes.is_empty() {
        "zirtola:// links: already registered".into()
    } else {
        format!("zirtola:// links: {}", notes.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_file_quotes_odd_paths() {
        assert_eq!(exec_arg("/home/p/Apps/Zirtola.AppImage"), "\"/home/p/Apps/Zirtola.AppImage\"");
        assert_eq!(exec_arg("/home/p/My Apps/Z$1 \"x\" 100%.AppImage"), r#""/home/p/My Apps/Z\\$1 \\"x\\" 100%%.AppImage""#);
        let e = desktop_entry("Zirtola Launcher", "/opt/z/zirtola-launcher");
        assert!(e.contains("Exec=\"/opt/z/zirtola-launcher\" %u\n"));
        assert!(e.contains("MimeType=x-scheme-handler/zirtola;\n"));
    }

    #[test]
    fn mimeapps_gets_the_default_and_keeps_everything_else() {
        let d = "zirtola-launcher-handler.desktop";
        // no file yet
        assert_eq!(
            set_default("", SCHEME_MIME, d),
            "[Default Applications]\nx-scheme-handler/zirtola=zirtola-launcher-handler.desktop;\n\n[Added Associations]\nx-scheme-handler/zirtola=zirtola-launcher-handler.desktop;\n"
        );
        // a stale default (an old AppImage's handler, twice) and other apps' lines
        let old = "[Default Applications]\ntext/html=firefox.desktop\nx-scheme-handler/zirtola=old.desktop\nx-scheme-handler/zirtola=older.desktop\n\n[Added Associations]\nx-scheme-handler/zirtola=old.desktop;\nimage/png=gimp.desktop;\n";
        let new = set_default(old, SCHEME_MIME, d);
        assert_eq!(
            new,
            "[Default Applications]\ntext/html=firefox.desktop\nx-scheme-handler/zirtola=zirtola-launcher-handler.desktop;\n\n[Added Associations]\nx-scheme-handler/zirtola=zirtola-launcher-handler.desktop;old.desktop;\nimage/png=gimp.desktop;\n"
        );
        // running again changes nothing (so the launcher rewrites nothing on later starts)
        assert_eq!(set_default(&new, SCHEME_MIME, d), new);
        // only [Added Associations] there: the default section is added, that one is kept
        let new = set_default("[Added Associations]\ntext/plain=gedit.desktop;\n", SCHEME_MIME, d);
        assert!(new.starts_with("[Added Associations]\ntext/plain=gedit.desktop;\nx-scheme-handler/zirtola=zirtola-launcher-handler.desktop;\n"));
        assert!(new.contains("[Default Applications]\nx-scheme-handler/zirtola=zirtola-launcher-handler.desktop;\n"));
    }
}
