//! Install / patch / verify / repair / uninstall engine.
//!
//! Layout of an install folder:
//!
//! ```text
//! <install root>/
//!   <game files...>
//!   .zirtola/
//!     manifest.json   signed manifest of the installed build (written last, on commit)
//!     pending.json    journal of an unfinished install or patch (resume point)
//! ```
//!
//! Every changed file is rebuilt next to the original as `<file>.zpart` from
//! chunks that are either copied from the current install (when a chunk with
//! the same hash already exists locally) or downloaded. Each chunk is hashed
//! before it is written. When every chunk is in place the `.zpart` files are
//! renamed over the originals, files that no longer exist in the new build are
//! deleted and the new manifest is written. Until that commit the old build
//! stays playable, and an interrupted job resumes from the journal.

mod apply;
mod perms;
mod registry;
mod verify;

pub use apply::{apply, ApplyOptions, InstallError, Journal, Patience};
pub use perms::{fix_exec_permissions, needs_exec};
pub use registry::{InstallRecord, Registry};
pub use verify::{uninstall, verify, VerifyReport};

use crate::manifest::{safe_relative_path, Manifest, SignedManifest};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const STATE_DIR: &str = ".zirtola";
pub const PART_SUFFIX: &str = ".zpart";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Preparing,
    Downloading,
    Verifying,
    Committing,
    Uninstalling,
    Done,
}

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub phase: Phase,
    /// Bytes of work for this job (bytes to build, or bytes to verify).
    pub total_bytes: u64,
    pub done_bytes: u64,
    /// Bytes fetched over the network so far in this run.
    pub network_bytes: u64,
    /// Bytes reused from the existing install so far in this run.
    pub reused_bytes: u64,
    /// Bytes that must actually be downloaded for this job (excludes reuse), best effort.
    pub download_bytes: u64,
    /// Nothing is coming in: transfers failed and are being tried again.
    pub waiting: bool,
}

pub type ProgressFn = std::sync::Arc<dyn Fn(&Progress) + Send + Sync>;

pub fn state_dir(root: &Path) -> PathBuf {
    root.join(STATE_DIR)
}

/// Load the installed build's manifest, if any. It was verified when it was
/// installed, so it is parsed without re-checking the signature.
///
/// One that can't be understood (disk trouble) counts as no install: the next install or update then checks the
/// files that are there and writes a new one. As an error it blocked update, resume and repair for good.
pub fn installed_manifest(root: &Path) -> anyhow::Result<Option<(SignedManifest, Manifest)>> {
    match read_installed_manifest(root) {
        Err(e) if e.downcast_ref::<std::io::Error>().is_none() => {
            log::warn!("the manifest in {} is unreadable: {e:#}", root.display());
            Ok(None)
        }
        r => r,
    }
}

fn read_installed_manifest(root: &Path) -> anyhow::Result<Option<(SignedManifest, Manifest)>> {
    let p = state_dir(root).join("manifest.json");
    if !p.exists() {
        return Ok(None);
    }
    let env: SignedManifest = serde_json::from_slice(&std::fs::read(&p)?)?;
    let bytes = crate::b64::decode_any(&env.manifest)?;
    let m: Manifest = serde_json::from_slice(&bytes)?;
    m.validate()?;
    Ok(Some((env, m)))
}

/// Absolute path of a manifest file inside `root`. Refuses to go through a
/// symbolic link or junction inside the install folder, so a write or delete
/// can never land outside it (for example in the player's save folder).
pub fn file_path(root: &Path, rel: &str) -> anyhow::Result<PathBuf> {
    let rel = safe_relative_path(rel)?;
    let mut cur = root.to_path_buf();
    for c in rel.components() {
        cur.push(c);
        match std::fs::symlink_metadata(&cur) {
            Ok(md) if is_link(&md) => anyhow::bail!(
                "refusing to follow a link inside the install folder: {}",
                cur.display()
            ),
            Ok(_) => {}
            Err(_) => break, // doesn't exist yet: nothing below it can be a link
        }
    }
    Ok(root.join(rel))
}

// On Windows this is true for symbolic links and junctions (name-surrogate
// reparse points) but not for OneDrive placeholders and other reparse points.
fn is_link(md: &std::fs::Metadata) -> bool {
    md.file_type().is_symlink()
}

pub fn part_path(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(PART_SUFFIX);
    PathBuf::from(s)
}

/// Free bytes on the volume containing `path` (walks up to an existing ancestor).
pub fn available_space(path: &Path) -> anyhow::Result<u64> {
    let mut p = path.to_path_buf();
    while !p.exists() {
        if !p.pop() {
            anyhow::bail!("no existing ancestor for {}", path.display());
        }
    }
    Ok(fs2::available_space(&p)?)
}

/// Write `data` to `path` atomically (temp file + rename).
pub(crate) fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = part_path(path);
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    // (a scanner or backup tool can hold the old file for a moment)
    let mut tries = 0;
    loop {
        match std::fs::rename(&tmp, path) {
            Err(_) if tries < 10 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            r => return r,
        }
    }
}

/// Game ids are lowercase slugs; anything else is refused before it reaches a URL or a path.
pub fn valid_game_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Launch the installed game with a session token in its environment.
pub fn launch(
    root: &Path,
    m: &Manifest,
    session_token: &str,
    api_base: &str,
) -> anyhow::Result<std::process::Child> {
    launch_with_env(root, m, session_token, api_base, &[])
}

/// [`launch`] plus extra environment variables for the game (for example
/// `ZIRTOLA_PLAY_SESSION_ID`, see `docs/GAME_STATS_API.md`).
pub fn launch_with_env(
    root: &Path,
    m: &Manifest,
    session_token: &str,
    api_base: &str,
    extra_env: &[(&str, &str)],
) -> anyhow::Result<std::process::Child> {
    launch_with_env_args(root, m, session_token, api_base, extra_env, &[])
}

/// [`launch_with_env`] plus extra command-line arguments after the manifest's
/// own (for example `-join=<inviteId>` when accepting a multiplayer invite).
pub fn launch_with_env_args(
    root: &Path,
    m: &Manifest,
    session_token: &str,
    api_base: &str,
    extra_env: &[(&str, &str)],
    extra_args: &[String],
) -> anyhow::Result<std::process::Child> {
    let exe = file_path(root, &m.launch.executable)?;
    if !exe.is_file() {
        anyhow::bail!("game executable is missing; run Verify to repair the install");
    }
    Ok(launch_target(root, m, &LaunchTarget { exe, lead_args: vec![] }, session_token, api_base, extra_env, extra_args)?)
}

/// The program actually started for a game: normally the manifest's executable, but the launcher may start the
/// program an Unreal bootstrap would start (the `-Shipping` exe) itself, with the arguments the bootstrap puts
/// before the player's (see the launcher's `ue_launch.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchTarget {
    pub exe: PathBuf,
    /// Arguments before the manifest's own (the bootstrap's built-in arguments).
    pub lead_args: Vec<String>,
}

/// The working directory the manifest asks for: its `working_dir`, else the manifest executable's folder. A
/// bootstrap passes its own working directory on to the program it starts, so a [`LaunchTarget`] that stands in
/// for the bootstrap runs in this same folder.
pub fn working_dir(root: &Path, m: &Manifest) -> anyhow::Result<PathBuf> {
    Ok(match &m.launch.working_dir {
        Some(w) => file_path(root, w)?,
        None => {
            let exe = file_path(root, &m.launch.executable)?;
            exe.parent().unwrap_or(root).to_path_buf()
        }
    })
}

/// Start `target` with the manifest's arguments, `-zirtola`, `extra_args`, the session token and ids in its
/// environment and the manifest's working directory. Returns the spawn error as an `io::Error` so the caller can
/// read the Windows error code (`raw_os_error`).
pub fn launch_target(
    root: &Path,
    m: &Manifest,
    target: &LaunchTarget,
    session_token: &str,
    api_base: &str,
    extra_env: &[(&str, &str)],
    extra_args: &[String],
) -> std::io::Result<std::process::Child> {
    let wd = working_dir(root, m).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{e:#}")))?;
    let mut cmd = std::process::Command::new(&target.exe);
    cmd.args(&target.lead_args)
        .args(&m.launch.args)
        .arg("-zirtola")
        .args(extra_args)
        .current_dir(wd)
        .env("ZIRTOLA_SESSION_TOKEN", session_token)
        .env("ZIRTOLA_GAME_ID", &m.game_id)
        .env("ZIRTOLA_GAME_VERSION", &m.version)
        .env("ZIRTOLA_API_BASE", api_base);
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    #[cfg(unix)]
    {
        // Linux: the files must be executable (the manifest carries no modes; see perms.rs), and the game gets its
        // own process group so it is not ended with the launcher (or a terminal the launcher was started from).
        use std::os::unix::process::CommandExt;
        if let Err(e) = fix_exec_permissions(root, m) {
            log::warn!("could not set execute permissions in {}: {e}", root.display());
        }
        cmd.process_group(0).stdin(std::process::Stdio::null());
    }
    cmd.spawn()
}

#[cfg(all(test, windows))]
mod launch_tests {
    use super::*;
    use crate::manifest::LaunchSpec;

    /// The game gets the session token, ids and any extra variables
    /// (ZIRTOLA_PLAY_SESSION_ID for career stats) in its environment.
    #[test]
    fn launch_passes_session_and_extra_env() {
        let dir = tempfile::tempdir().unwrap();
        // A stand-in "game": a batch file that writes its ZIRTOLA_* variables next to itself.
        std::fs::write(dir.path().join("game.cmd"), "@set ZIRTOLA_ > \"%~dp0env.txt\"\r\n").unwrap();
        let m = Manifest {
            schema: 1,
            game_id: "dirt-simulator".into(),
            version: "0.6.0".into(),
            build_id: "test".into(),
            platform: "win64".into(),
            created_at: "2026-10-27T00:00:00Z".into(),
            launch: LaunchSpec { executable: "game.cmd".into(), args: vec![], working_dir: None },
            total_size: 0,
            files: vec![],
        };
        let mut child = launch_with_env(
            dir.path(),
            &m,
            "header.payload.sig",
            "http://127.0.0.1:8787",
            &[("ZIRTOLA_PLAY_SESSION_ID", "run-abcdefgh")],
        )
        .unwrap();
        assert!(child.wait().unwrap().success());
        let env = std::fs::read_to_string(dir.path().join("env.txt")).unwrap();
        for want in [
            "ZIRTOLA_SESSION_TOKEN=header.payload.sig",
            "ZIRTOLA_GAME_ID=dirt-simulator",
            "ZIRTOLA_GAME_VERSION=0.6.0",
            "ZIRTOLA_API_BASE=http://127.0.0.1:8787",
            "ZIRTOLA_PLAY_SESSION_ID=run-abcdefgh",
        ] {
            assert!(env.lines().any(|l| l.trim() == want), "missing {want} in {env}");
        }
    }

    /// A launch target that stands in for a bootstrap gets the bootstrap's own arguments first, then the
    /// manifest's, and runs in the manifest's working directory (the bootstrap's), not its own folder.
    #[test]
    fn launch_target_puts_lead_args_first_and_keeps_the_working_dir() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("Proj").join("Binaries");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(dir.path().join("boot.cmd"), "@rem bootstrap stand-in
").unwrap();
        std::fs::write(sub.join("real.cmd"), "@echo %* > \"%~dp0args.txt\"
@cd > \"%~dp0cwd.txt\"
").unwrap();
        let m = Manifest {
            schema: 1,
            game_id: "dirt-simulator".into(),
            version: "0.6.0".into(),
            build_id: "test".into(),
            platform: "win64".into(),
            created_at: "2026-10-27T00:00:00Z".into(),
            launch: LaunchSpec { executable: "boot.cmd".into(), args: vec!["-windowed".into()], working_dir: None },
            total_size: 0,
            files: vec![],
        };
        let target = LaunchTarget { exe: sub.join("real.cmd"), lead_args: vec!["Proj".into()] };
        let mut child = launch_target(dir.path(), &m, &target, "t", "http://x", &[], &["-nosplash".into()]).unwrap();
        assert!(child.wait().unwrap().success());
        let args = std::fs::read_to_string(sub.join("args.txt")).unwrap();
        assert_eq!(args.trim(), "Proj -windowed -zirtola -nosplash");
        let cwd = std::fs::read_to_string(sub.join("cwd.txt")).unwrap();
        assert_eq!(
            std::fs::canonicalize(cwd.trim()).unwrap(),
            std::fs::canonicalize(dir.path()).unwrap()
        );
    }

    /// A missing target fails with Windows' own error code (2), which the launcher turns into advice.
    #[test]
    fn a_missing_target_reports_the_windows_error_code() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("boot.cmd"), "@rem
").unwrap();
        let m = Manifest {
            schema: 1,
            game_id: "dirt-simulator".into(),
            version: "0.6.0".into(),
            build_id: "test".into(),
            platform: "win64".into(),
            created_at: "2026-10-27T00:00:00Z".into(),
            launch: LaunchSpec { executable: "boot.cmd".into(), args: vec![], working_dir: None },
            total_size: 0,
            files: vec![],
        };
        let target = LaunchTarget { exe: dir.path().join("nope.exe"), lead_args: vec![] };
        let err = launch_target(dir.path(), &m, &target, "t", "http://x", &[], &[]).unwrap_err();
        assert_eq!(err.raw_os_error(), Some(2));
    }
}

#[cfg(all(test, unix))]
mod launch_tests_unix {
    use super::*;
    use crate::manifest::{FileEntry, LaunchSpec};

    /// A Linux build: the launch script arrives without its execute bit (the manifest has no modes), is made
    /// executable at launch, runs in the install folder and gets the session variables.
    #[test]
    fn a_script_without_its_mode_starts_and_gets_the_session() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("Game.sh");
        std::fs::write(&script, "#!/bin/sh\nenv | grep ^ZIRTOLA_ > \"$(dirname \"$0\")/env.txt\"\necho \"$@\" > args.txt\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o644)).unwrap();
        let m = Manifest {
            schema: 1,
            game_id: "dirt-simulator".into(),
            version: "0.6.0".into(),
            build_id: "test".into(),
            platform: "linux64".into(),
            created_at: "2026-12-14T00:00:00Z".into(),
            launch: LaunchSpec { executable: "Game.sh".into(), args: vec!["-windowed".into()], working_dir: None },
            total_size: 0,
            files: vec![FileEntry { path: "Game.sh".into(), size: 0, sha256: String::new(), chunks: vec![] }],
        };
        let mut child = launch_with_env(dir.path(), &m, "header.payload.sig", "http://127.0.0.1:8787", &[("ZIRTOLA_PLAY_SESSION_ID", "run-abcdefgh")]).unwrap();
        assert!(child.wait().unwrap().success());
        let env = std::fs::read_to_string(dir.path().join("env.txt")).unwrap();
        for want in ["ZIRTOLA_SESSION_TOKEN=header.payload.sig", "ZIRTOLA_GAME_VERSION=0.6.0", "ZIRTOLA_PLAY_SESSION_ID=run-abcdefgh"] {
            assert!(env.lines().any(|l| l.trim() == want), "missing {want} in {env}");
        }
        assert_eq!(std::fs::read_to_string(dir.path().join("args.txt")).unwrap().trim(), "-windowed -zirtola");
    }
}
