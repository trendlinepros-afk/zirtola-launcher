//! Execute permissions for a Linux build.
//!
//! The signed manifest has no file-mode field (chunks are plain bytes), so a file the installer writes gets the
//! default mode (0644 under the usual umask) and a Linux game could not start. After every install, update and
//! verify, and again right before a launch, the files that must be executable are set to 0755:
//!
//! * the manifest's launch executable (`GranitePit.sh` for an Unreal Linux package),
//! * every `*.sh` file,
//! * every file under a `Binaries/Linux/` folder (the game's ELF and its `.so` libraries, including Unreal's
//!   `Engine/Binaries/Linux/` and `Engine/Binaries/ThirdParty/<lib>/Linux/...`).
//!
//! On Windows this does nothing.

use super::file_path;
use crate::manifest::Manifest;
use std::path::Path;

/// True when the file at manifest path `rel` must be executable for a game whose launch executable is
/// `launch_exe`. Paths use forward slashes (the manifest's form); matching ignores case for the folder names.
pub fn needs_exec(rel: &str, launch_exe: &str) -> bool {
    let rel = rel.trim_start_matches("./");
    if rel == launch_exe.trim_start_matches("./") {
        return true;
    }
    let lower = rel.to_ascii_lowercase();
    if lower.ends_with(".sh") {
        return true;
    }
    // any `.../Binaries/Linux/...` or `.../Binaries/ThirdParty/<lib>/Linux/...` folder
    let parts: Vec<&str> = lower.split('/').collect();
    let dirs = &parts[..parts.len().saturating_sub(1)];
    dirs.iter().position(|d| *d == "binaries").is_some_and(|b| dirs[b + 1..].contains(&"linux"))
}

/// Set 0755 on every file of `m` under `root` that [`needs_exec`]. Returns how many files were changed. Missing
/// files are skipped (verify reports them); other errors are returned after trying every file.
#[cfg(unix)]
pub fn fix_exec_permissions(root: &Path, m: &Manifest) -> std::io::Result<usize> {
    use std::os::unix::fs::PermissionsExt;
    let mut changed = 0;
    let mut first_err: Option<std::io::Error> = None;
    for f in m.files.iter().filter(|f| needs_exec(&f.path, &m.launch.executable)) {
        let Ok(p) = file_path(root, &f.path) else { continue };
        match std::fs::metadata(&p) {
            Ok(md) if md.is_file() => {
                if md.permissions().mode() & 0o777 != 0o755 {
                    match std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)) {
                        Ok(()) => changed += 1,
                        Err(e) => {
                            first_err.get_or_insert(e);
                        }
                    }
                }
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                first_err.get_or_insert(e);
            }
        }
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(changed),
    }
}

#[cfg(not(unix))]
pub fn fix_exec_permissions(_root: &Path, _m: &Manifest) -> std::io::Result<usize> {
    let _ = file_path;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_binaries_scripts_and_the_launch_file_are_executable() {
        let exe = "GranitePit.sh";
        for yes in [
            "GranitePit.sh",
            "GranitePit/Binaries/Linux/GranitePit-Linux-Shipping",
            "GranitePit/Binaries/Linux/libsteam_api.so",
            "Engine/Binaries/Linux/libEOSSDK-Linux-Shipping.so",
            "Engine/Binaries/ThirdParty/Vulkan/Linux/libVkLayer.so",
            "Engine/Binaries/ThirdParty/ICU/icu4c-64_1/Linux/x86_64-unknown-linux-gnu/libicu.so.64",
            "Engine/Extras/tool.SH",
        ] {
            assert!(needs_exec(yes, exe), "{yes}");
        }
        for no in [
            "GranitePit/Content/Paks/pak0.pak",
            "GranitePit/Binaries/Win64/GranitePit-Win64-Shipping.exe",
            "Engine/Binaries/ThirdParty/Vulkan/Win64/x.dll",
            "Linux/readme.txt",
            "GranitePit/Binaries/Linux",
            "Manifest_NonUFSFiles_Linux.txt",
        ] {
            assert!(!needs_exec(no, exe), "{no}");
        }
        assert!(needs_exec("Game/Start", "Game/Start"));
    }

    #[cfg(unix)]
    #[test]
    fn fixes_modes_on_disk() {
        use crate::manifest::{FileEntry, LaunchSpec};
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("G/Binaries/Linux");
        std::fs::create_dir_all(&bin).unwrap();
        for f in ["G.sh", "G/Binaries/Linux/G-Linux-Shipping", "data.pak"] {
            let p = dir.path().join(f);
            std::fs::write(&p, b"x").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        let fe = |p: &str| FileEntry { path: p.into(), size: 1, sha256: String::new(), chunks: vec![] };
        let m = Manifest {
            schema: 1,
            game_id: "g".into(),
            version: "1".into(),
            build_id: "b".into(),
            platform: "linux64".into(),
            created_at: String::new(),
            launch: LaunchSpec { executable: "G.sh".into(), args: vec![], working_dir: None },
            total_size: 3,
            files: vec![fe("G.sh"), fe("G/Binaries/Linux/G-Linux-Shipping"), fe("data.pak"), fe("gone.sh")],
        };
        assert_eq!(fix_exec_permissions(dir.path(), &m).unwrap(), 2);
        let mode = |f: &str| std::fs::metadata(dir.path().join(f)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode("G.sh"), 0o755);
        assert_eq!(mode("G/Binaries/Linux/G-Linux-Shipping"), 0o755);
        assert_eq!(mode("data.pak"), 0o644);
        assert_eq!(fix_exec_permissions(dir.path(), &m).unwrap(), 0);
    }
}
