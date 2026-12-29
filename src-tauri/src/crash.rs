//! Crash reports for games started from the launcher.
//!
//! Unreal Engine writes a folder per crash (`Saved/Crashes/UECC-Windows-<guid>_0000/`
//! with `<Project>.log`, `CrashContext.runtime-xml` and `UEMinidump.dmp`). For
//! packaged games that is under `%LOCALAPPDATA%\<Project>\Saved\Crashes`; some
//! setups write next to the game instead. The launcher watches those places:
//! when a game it started exits abnormally or leaves a new crash folder, it asks
//! the player whether to send a report (Settings → "Offer to send crash reports").
//! At start-up it also offers recent crash folders it has not seen yet.

use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use zirtola_core::manifest::Manifest;

/// Total cap for a report zip.
pub const MAX_ZIP_BYTES: u64 = 48 * 1024 * 1024;
const MAX_LOG_BYTES: u64 = 8 * 1024 * 1024;
const MAX_DUMP_BYTES: u64 = 40 * 1024 * 1024;
const MAX_OTHER_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct CrashFile {
    pub name: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CrashCandidate {
    pub id: String,
    pub game_id: String,
    pub game_title: String,
    pub game_version: String,
    pub build_id: String,
    pub exit_code: Option<i32>,
    /// First line of UE's error message, if a crash folder was found.
    pub error: String,
    pub files: Vec<CrashFile>,
    pub detected_at: String,
    /// Windows refused to start the game (the exit code is Windows' error code); see ue_launch.rs.
    pub launch_failed: bool,
    #[serde(skip)]
    pub dir: Option<PathBuf>,
    /// The game's own log from that run, sent when there is no crash folder (a bad exit UE didn't catch).
    #[serde(skip)]
    pub game_log: Option<PathBuf>,
}

/// The project name UE uses for its Saved folder: the executable name without
/// "-Win64-Shipping" style suffixes.
fn project_names(m: &Manifest) -> Vec<String> {
    let exe = Path::new(&m.launch.executable);
    let stem = exe
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let base = stem.split('-').next().unwrap_or(&stem).to_string();
    let mut v = vec![stem.clone()];
    if base != stem {
        v.push(base);
    }
    // The first folder in the build is usually the project folder.
    if let Some(first) = m.files.iter().find_map(|f| {
        let mut parts = f.path.split('/');
        let a = parts.next()?;
        parts.next().map(|_| a.to_string())
    }) {
        if first != "Engine" && !v.contains(&first) {
            v.push(first);
        }
    }
    v
}

/// Folders where this game's crash folders can appear.
pub fn crash_roots(install_root: &Path, m: &Manifest) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let local = crate::paths::unreal_user_dir();
    for name in project_names(m) {
        if let Some(l) = &local {
            roots.push(l.join(&name).join("Saved").join("Crashes"));
        }
        roots.push(install_root.join(&name).join("Saved").join("Crashes"));
    }
    roots.push(install_root.join("Saved").join("Crashes"));
    roots
}

/// The game's own log (`%LOCALAPPDATA%\<Project>\Saved\Logs\<Project>.log`) if it was written since `since`:
/// what a report for a bad exit with no crash folder can carry.
pub fn game_log_since(install_root: &Path, m: &Manifest, since: SystemTime) -> Option<PathBuf> {
    let local = crate::paths::unreal_user_dir();
    let mut found: Option<(PathBuf, SystemTime)> = None;
    for name in project_names(m) {
        let mut dirs = vec![install_root.join(&name).join("Saved").join("Logs")];
        if let Some(l) = &local {
            dirs.insert(0, l.join(&name).join("Saved").join("Logs"));
        }
        for d in dirs {
            let p = d.join(format!("{name}.log"));
            if let Ok(t) = std::fs::metadata(&p).and_then(|md| md.modified()) {
                if t >= since && found.as_ref().map_or(true, |(_, ft)| t > *ft) {
                    found = Some((p, t));
                }
            }
        }
    }
    found.map(|(p, _)| p)
}

/// Lines a game's log ends with when it shut down cleanly: Dirt Digger's own last line ("The game closed normally",
/// written as the engine exits), and Unreal's ("LogExit: Exiting." then "Log file closed").
const CLEAN_EXIT_MARKERS: [&str; 2] = ["The game closed normally", "LogExit: Exiting."];
const LOG_TAIL_BYTES: u64 = 64 * 1024;

/// Whether the log's last 64 KB show the game shut down cleanly. A process can still end with an error code after that
/// (a fault in the C++ runtime's teardown, once the log is closed and nothing is left to lose): such a run quit normally.
/// An unreadable or missing log is not clean.
pub fn log_shows_clean_exit(path: &Path) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    if size > LOG_TAIL_BYTES && f.seek(SeekFrom::Start(size - LOG_TAIL_BYTES)).is_err() {
        return false;
    }
    let mut buf = Vec::new();
    if f.take(LOG_TAIL_BYTES).read_to_end(&mut buf).is_err() {
        return false;
    }
    let tail = String::from_utf8_lossy(&buf);
    // (the marker must be in the last lines: a log that goes on after one, e.g. an error during the rest of the shutdown,
    // ends with those lines instead)
    let last: Vec<&str> = tail.lines().rev().filter(|l| !l.trim().is_empty()).take(40).collect();
    let has_marker = last.iter().any(|l| CLEAN_EXIT_MARKERS.iter().any(|m| l.contains(m)));
    let has_fatal = last.iter().any(|l| {
        l.contains("Fatal error") || l.contains("Assertion failed") || l.contains("Unhandled Exception") || l.contains("=== Critical error")
    });
    has_marker && !has_fatal
}

/// How a game the launcher started ended, for the crash offer: exit code 0, or (with no crash folder) a log that shows a
/// clean shutdown, is a normal exit. A crash folder always counts as a crash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitKind {
    /// Exit code 0.
    Clean,
    /// A non-zero exit code after the game's log closed normally (no crash folder): a quit, reported nowhere.
    CleanWithCode(i32),
    Crashed,
}

pub fn judge_exit(code: Option<i32>, crash_folder: bool, game_log: Option<&Path>) -> ExitKind {
    if crash_folder {
        return ExitKind::Crashed;
    }
    match code {
        Some(0) => ExitKind::Clean,
        Some(c) if game_log.is_some_and(log_shows_clean_exit) => ExitKind::CleanWithCode(c),
        _ => ExitKind::Crashed,
    }
}

/// Zip one log file (its last 8 MB).
pub fn zip_log_file(path: &Path) -> anyhow::Result<Vec<u8>> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let size = std::fs::metadata(path)?.len();
        let take = size.min(MAX_LOG_BYTES);
        let mut file = std::fs::File::open(path)?;
        if size > take {
            file.seek(SeekFrom::Start(size - take))?;
        }
        let mut data = Vec::with_capacity(take as usize);
        file.take(take).read_to_end(&mut data)?;
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "game.log".into());
        zip.start_file(name.as_str(), opts)?;
        zip.write_all(&data)?;
        zip.finish()?;
    }
    Ok(buf.into_inner())
}

/// Crash folders under `roots`, with their modification time.
pub fn list_crash_dirs(roots: &[PathBuf]) -> Vec<(PathBuf, SystemTime)> {
    let mut out = Vec::new();
    for r in roots {
        let Ok(rd) = std::fs::read_dir(r) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                let t = e
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                out.push((p, t));
            }
        }
    }
    out.sort_by_key(|(_, t)| std::cmp::Reverse(*t));
    out
}

fn tag(xml: &str, name: &str) -> String {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let Some(a) = xml.find(&open) else {
        return String::new();
    };
    let rest = &xml[a + open.len()..];
    let Some(b) = rest.find(&close) else {
        return String::new();
    };
    rest[..b]
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
        .trim()
        .to_string()
}

/// UE's error message from CrashContext.runtime-xml (first line).
pub fn error_message(dir: &Path) -> String {
    let xml = std::fs::read_to_string(dir.join("CrashContext.runtime-xml")).unwrap_or_default();
    tag(&xml, "ErrorMessage")
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(300)
        .collect()
}

pub fn files_of(dir: &Path) -> Vec<CrashFile> {
    let mut v: Vec<CrashFile> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_file())
                .map(|e| CrashFile {
                    name: e.file_name().to_string_lossy().to_string(),
                    size: e.metadata().map(|m| m.len()).unwrap_or(0),
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// The crash folder zipped, with the game's own log added when the folder has no log of its own.
pub fn zip_crash_dir_with_log(dir: &Path, game_log: Option<&Path>) -> anyhow::Result<Vec<u8>> {
    let has_log = files_of(dir).iter().any(|f| f.name.to_ascii_lowercase().ends_with(".log"));
    let Some(log) = game_log.filter(|_| !has_log) else {
        return zip_crash_dir(dir);
    };
    // (both into one zip: the folder's files, then the log)
    let folder = zip_crash_dir(dir)?;
    let single = zip_log_file(log)?;
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut out);
        for src in [folder, single] {
            let mut r = zip::ZipArchive::new(std::io::Cursor::new(src))?;
            for i in 0..r.len() {
                w.raw_copy_file(r.by_index_raw(i)?)?;
            }
        }
        w.finish()?;
    }
    Ok(out.into_inner())
}

/// The graphics driver's own dump of a GPU crash (NVIDIA Aftermath), which UE puts in the crash folder.
fn is_gpu_dump(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".nv-gpudmp")
}

/// Zip the crash folder: logs (last 8 MB), crash context and other small text
/// files, and the minidump and GPU dump if each is under 40 MB. Total stays under
/// 48 MB. The GPU dump goes in last and only into the room that is left, so it
/// never pushes out the log, the crash context or the minidump.
pub fn zip_crash_dir(dir: &Path) -> anyhow::Result<Vec<u8>> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut total = 0u64;
        let (gpu, mut files): (Vec<_>, Vec<_>) = files_of(dir).into_iter().partition(|f| is_gpu_dump(&f.name));
        // (a folder without a log gets the game's own log added afterwards: keep room for it)
        let has_log = files.iter().any(|f| f.name.to_ascii_lowercase().ends_with(".log"));
        let gpu_room = if has_log { MAX_ZIP_BYTES } else { MAX_ZIP_BYTES - MAX_LOG_BYTES };
        files.extend(gpu);
        for f in files {
            let lower = f.name.to_ascii_lowercase();
            let (limit, tail) = if lower.ends_with(".log") {
                (MAX_LOG_BYTES, true)
            } else if lower.ends_with(".dmp") || is_gpu_dump(&lower) {
                (MAX_DUMP_BYTES, false)
            } else if lower.ends_with(".xml")
                || lower.ends_with(".runtime-xml")
                || lower.ends_with(".txt")
                || lower.ends_with(".json")
            {
                (MAX_OTHER_BYTES, true)
            } else {
                continue;
            };
            if !tail && f.size > limit {
                continue; // too big a dump: skip rather than truncate a binary
            }
            let take = f.size.min(limit);
            let room = if is_gpu_dump(&lower) { gpu_room } else { MAX_ZIP_BYTES };
            if total + take > room {
                continue;
            }
            let mut file = std::fs::File::open(dir.join(&f.name))?;
            if f.size > take {
                file.seek(SeekFrom::Start(f.size - take))?;
            }
            let mut data = Vec::with_capacity(take as usize);
            file.take(take).read_to_end(&mut data)?;
            zip.start_file(f.name.as_str(), opts)?;
            zip.write_all(&data)?;
            total += take;
        }
        zip.finish()?;
    }
    Ok(buf.into_inner())
}

/// Crash folders for these roots created after `since` and not in `seen`.
pub fn new_crash_dirs(
    roots: &[PathBuf],
    since: SystemTime,
    seen: &HashSet<String>,
) -> Vec<PathBuf> {
    list_crash_dirs(roots)
        .into_iter()
        .filter(|(p, t)| {
            *t + Duration::from_secs(5) >= since
                && !seen.contains(
                    &p.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string(),
                )
        })
        .map(|(p, _)| p)
        .collect()
}

pub fn seen_key(dir: &Path) -> String {
    dir.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string()
}

// ---------------------------------------------------------------- decided crash folders

/// The file listing crash folders the player already decided about (sent or declined).
pub fn seen_file(data_dir: &Path) -> PathBuf {
    data_dir.join("crash-seen.json")
}

pub fn read_seen(data_dir: &Path) -> HashSet<String> {
    std::fs::read(seen_file(data_dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn add_seen(data_dir: &Path, key: &str) {
    let mut seen = read_seen(data_dir);
    if seen.insert(key.to_string()) {
        let _ = std::fs::write(seen_file(data_dir), serde_json::to_vec(&seen).unwrap_or_default());
    }
}

fn dir_key(c: &CrashCandidate) -> Option<String> {
    c.dir.as_deref().map(seen_key)
}

/// The player decided about the report `id` (sent it, or declined it): it leaves the pending list together with
/// any other pending report for the same crash folder, and that folder is never offered again.
pub fn decide(data_dir: &Path, pending: &mut HashMap<String, CrashCandidate>, id: &str) -> Option<CrashCandidate> {
    let c = pending.remove(id)?;
    if let Some(key) = dir_key(&c) {
        pending.retain(|_, o| dir_key(o).as_deref() != Some(key.as_str()));
        add_seen(data_dir, &key);
    }
    Some(c)
}

/// A report already pending for this crash folder (so start-up doesn't offer the same folder twice).
pub fn pending_for(pending: &HashMap<String, CrashCandidate>, dir: &Path) -> Option<CrashCandidate> {
    let key = seen_key(dir);
    pending.values().find(|c| dir_key(c).as_deref() == Some(key.as_str())).cloned()
}

/// The summary a report carries when there is no crash folder to read one from: why the game didn't start, or
/// the bootstrap's "couldn't start" exit. With a crash folder the website reads UE's own error message.
pub fn report_summary(c: &CrashCandidate) -> Option<String> {
    (c.dir.is_none() && !c.error.is_empty()).then(|| c.error.clone())
}

#[cfg(test)]
mod decided_tests {
    use super::*;

    fn cand(id: &str, dir: Option<PathBuf>, version: &str) -> CrashCandidate {
        CrashCandidate {
            id: id.into(),
            game_id: "dirt-simulator".into(),
            game_title: "Dirt Digger".into(),
            game_version: version.into(),
            build_id: String::new(),
            exit_code: None,
            error: String::new(),
            files: vec![],
            detected_at: String::new(),
            launch_failed: false,
            dir,
            game_log: None,
        }
    }

    /// Start-up offer, then Send: the folder is marked decided and the next start-up (any installed version)
    /// doesn't offer it again. One hang was stored 8 times under 8 versions before this.
    #[test]
    fn a_sent_crash_folder_is_not_offered_again() {
        let data = tempfile::tempdir().unwrap();
        let crashes = tempfile::tempdir().unwrap();
        let folder = crashes.path().join("UECC-Windows-ABC_0000");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("CrashContext.runtime-xml"), "<x/>").unwrap();
        let roots = vec![crashes.path().to_path_buf()];
        let week_ago = SystemTime::now() - Duration::from_secs(7 * 86_400);

        // first start-up: offered
        let found = new_crash_dirs(&roots, week_ago, &read_seen(data.path()));
        assert_eq!(found, vec![folder.clone()]);
        let mut pending = HashMap::new();
        pending.insert("a".to_string(), cand("a", Some(folder.clone()), "0.4.25"));
        // a second offer of the same folder in the same run is the same report
        assert_eq!(pending_for(&pending, &folder).map(|c| c.id), Some("a".to_string()));
        pending.insert("b".to_string(), cand("b", Some(folder.clone()), "0.4.25"));

        // sent (upload succeeded): decided
        let sent = decide(data.path(), &mut pending, "a").unwrap();
        assert_eq!(sent.id, "a");
        assert!(pending.is_empty(), "the duplicate for the same folder is gone too");

        // next start-up, after an update to another version: nothing to offer
        assert!(new_crash_dirs(&roots, week_ago, &read_seen(data.path())).is_empty());
    }

    /// Declining ("Don't send", closing the dialog) also stops the offer.
    #[test]
    fn a_declined_crash_folder_is_not_offered_again() {
        let data = tempfile::tempdir().unwrap();
        let crashes = tempfile::tempdir().unwrap();
        let folder = crashes.path().join("UECC-Windows-DEF_0000");
        std::fs::create_dir_all(&folder).unwrap();
        let other = crashes.path().join("UECC-Windows-GHI_0000");
        std::fs::create_dir_all(&other).unwrap();
        let roots = vec![crashes.path().to_path_buf()];
        let week_ago = SystemTime::now() - Duration::from_secs(7 * 86_400);
        let mut pending = HashMap::new();
        pending.insert("d".to_string(), cand("d", Some(folder.clone()), "0.4.26"));
        pending.insert("o".to_string(), cand("o", Some(other.clone()), "0.4.26"));
        decide(data.path(), &mut pending, "d").unwrap();
        assert_eq!(pending.keys().collect::<Vec<_>>(), vec!["o"], "other folders stay pending");
        assert_eq!(new_crash_dirs(&roots, week_ago, &read_seen(data.path())), vec![other]);
        // deciding again (a second click, or an id that is gone) changes nothing
        assert!(decide(data.path(), &mut pending, "d").is_none());
    }

    /// A report without a crash folder (a bad exit) has nothing to mark, and decided keys survive a restart.
    #[test]
    fn decisions_without_a_folder_and_across_restarts() {
        let data = tempfile::tempdir().unwrap();
        let mut pending = HashMap::new();
        pending.insert("x".to_string(), cand("x", None, "0.4.26"));
        assert!(decide(data.path(), &mut pending, "x").is_some());
        assert!(read_seen(data.path()).is_empty());
        add_seen(data.path(), "UECC-1");
        add_seen(data.path(), "UECC-2");
        add_seen(data.path(), "UECC-1");
        let seen = read_seen(data.path());
        assert_eq!(seen.len(), 2);
        assert!(seen.contains("UECC-1") && seen.contains("UECC-2"));
    }

    #[test]
    fn summary_only_without_a_crash_folder() {
        let mut c = cand("x", None, "0.4.26");
        assert_eq!(report_summary(&c), None);
        c.error = "Windows blocked the game: antivirus (Windows error 225)".into();
        assert_eq!(report_summary(&c).as_deref(), Some("Windows blocked the game: antivirus (Windows error 225)"));
        c.dir = Some(PathBuf::from("C:/x/UECC-1"));
        assert_eq!(report_summary(&c), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(name: &str, text: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("zl-crash-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join(name);
        std::fs::write(&p, text).unwrap();
        p
    }

    /// A file of `mb` megabytes of zeros.
    fn sized(dir: &Path, name: &str, mb: u64) {
        std::fs::File::create(dir.join(name)).unwrap().set_len(mb * 1024 * 1024).unwrap();
    }

    fn names(zip: Vec<u8>) -> Vec<String> {
        let mut r = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
        (0..r.len()).map(|i| r.by_index(i).unwrap().name().to_string()).collect()
    }

    #[test]
    fn the_gpu_dump_goes_along_in_the_room_that_is_left() {
        const GPU: &str = "D3D12.0.2026.12.29-09.00.00.nv-gpudmp";
        let crash = |dump_mb: u64, gpu_mb: u64, with_log: bool| {
            let d = tempfile::tempdir().unwrap();
            std::fs::write(d.path().join("CrashContext.runtime-xml"), "<x/>").unwrap();
            if with_log {
                std::fs::write(d.path().join("Game.log"), "log").unwrap();
            }
            sized(d.path(), "UEMinidump.dmp", dump_mb);
            sized(d.path(), GPU, gpu_mb);
            d
        };
        let has = |v: &[String], n: &str| v.iter().any(|x| x == n);

        // the usual sizes: everything goes along
        let v = names(zip_crash_dir(crash(1, 5, true).path()).unwrap());
        assert_eq!(v.len(), 4, "{v:?}");
        assert!(has(&v, GPU));

        // no room for both: the GPU dump stays out, although its name comes first
        let v = names(zip_crash_dir(crash(30, 30, true).path()).unwrap());
        assert!(has(&v, "UEMinidump.dmp") && has(&v, "Game.log") && has(&v, "CrashContext.runtime-xml"), "{v:?}");
        assert!(!has(&v, GPU), "{v:?}");

        // over the size limit for a dump
        assert!(!has(&names(zip_crash_dir(crash(1, 41, true).path()).unwrap()), GPU));

        // no log in the folder: room is kept for the game's own, which is added afterwards
        let game_log = log("own.log", "the game's log");
        let v = names(zip_crash_dir_with_log(crash(5, 37, false).path(), Some(&game_log)).unwrap());
        assert!(has(&v, "own.log") && has(&v, "UEMinidump.dmp") && !has(&v, GPU), "{v:?}");
        let v = names(zip_crash_dir_with_log(crash(5, 30, false).path(), Some(&game_log)).unwrap());
        assert!(has(&v, "own.log") && has(&v, GPU), "{v:?}");
    }

    #[test]
    fn a_teardown_fault_after_a_clean_shutdown_is_a_quit() {
        let clean = log(
            "clean.log",
            "[2026.11.28-16.19.43:386][  1]LogGranitePit: The game closed normally
[2026.11.28-16.19.43:439][  1]LogExit: Exiting.
Log file closed, 11/28/26 11:19:43
",
        );
        // 0xC0000005 as Windows hands it to the launcher
        assert_eq!(judge_exit(Some(0xC0000005u32 as i32), false, Some(&clean)), ExitKind::CleanWithCode(0xC0000005u32 as i32));
        assert_eq!(judge_exit(Some(0), false, Some(&clean)), ExitKind::Clean);
        assert_eq!(judge_exit(Some(0), false, None), ExitKind::Clean);
        // a crash folder is a crash whatever the log says
        assert_eq!(judge_exit(Some(0xC0000005u32 as i32), true, Some(&clean)), ExitKind::Crashed);
    }

    #[test]
    fn a_real_crash_is_still_a_crash() {
        let mid = log("mid.log", "[..]LogGranitePit: Saved site 'x'
[..]LogWindows: Error: === Critical error: ===
");
        assert_eq!(judge_exit(Some(0xC0000005u32 as i32), false, Some(&mid)), ExitKind::Crashed);
        let fatal = log("fatal.log", "LogExit: Exiting.
LogWindows: Error: Fatal error: [File:x.cpp]
");
        assert_eq!(judge_exit(Some(3), false, Some(&fatal)), ExitKind::Crashed);
        assert_eq!(judge_exit(Some(1), false, None), ExitKind::Crashed);
        assert_eq!(judge_exit(None, false, None), ExitKind::Crashed);
        assert!(!log_shows_clean_exit(&std::env::temp_dir().join("zl-crash-missing.log")));
    }
}
