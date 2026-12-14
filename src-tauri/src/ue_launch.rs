//! Starting an Unreal game past its bootstrap, and plain advice when Windows refuses to start it.
//!
//! A packaged Unreal game's top-level `<Project>.exe` is a small bootstrap (BootstrapPackagedGame). It carries two
//! string resources written at packaging time: the program to run, relative to the bootstrap's folder
//! (`<Project>\Binaries\Win64\<Project>-Win64-Shipping.exe`, RCDATA id 201), and arguments to put before the
//! player's (the project name, id 202). It installs the VC++ runtime if it is missing, then calls
//! `CreateProcess("<folder>\<exe>" <args> <its own arguments>)` with its own working directory and returns the
//! game's exit code. When that `CreateProcess` fails (antivirus, Smart App Control) it shows a "Couldn't start ...
//! CreateProcess() returned %x" box and exits 9005, so whoever started it never learns why.
//!
//! The launcher therefore starts the program the bootstrap would start, itself, with the same arguments and working
//! directory (the VC++ runtime is checked by the Requirements screen before Play). When that fails it has Windows'
//! real error code and can say what happened and what to do. If the bootstrap's resources can't be read, the target
//! is missing, or the VC++ runtime is not there, it starts the bootstrap as before.

use std::path::{Path, PathBuf};
use zirtola_core::install::{self, LaunchTarget};
use crate::state::Msg;
use zirtola_core::manifest::Manifest;

/// The website's Windows install help (`/help/installing-on-windows`), the part about a blocked game.
pub const HELP_PATH: &str = "/help/installing-on-windows#game-blocked";

/// The bootstrap's exit code when its `CreateProcess` failed.
pub const BOOTSTRAP_COULD_NOT_START: i32 = 9005;

/// What an Unreal bootstrap would start: its two string resources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bootstrap {
    /// The program, relative to the bootstrap's folder, with backslashes as written by the packager.
    pub exec_file: String,
    /// Arguments put before the player's.
    pub exec_args: String,
}

/// Read the bootstrap resources of `exe`; `None` when it isn't an Unreal bootstrap (or can't be read).
#[cfg(windows)]
pub fn read_bootstrap(exe: &Path) -> Option<Bootstrap> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::FreeLibrary;
    use windows::Win32::System::LibraryLoader::{
        FindResourceW, LoadLibraryExW, LoadResource, LockResource, SizeofResource, LOAD_LIBRARY_AS_DATAFILE,
        LOAD_LIBRARY_AS_IMAGE_RESOURCE,
    };
    // RT_RCDATA (MAKEINTRESOURCE(10)); the windows crate only defines it behind a feature this crate doesn't need
    let rt_rcdata = PCWSTR(10usize as *const u16);

    let wide: Vec<u16> = exe.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: the file is mapped as a data file / image resource only (no code runs); every pointer read stays
    // inside the resource's reported size, and the module is freed before returning.
    unsafe {
        let module = LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE).ok()?;
        let read = |id: u16| -> Option<String> {
            let res = FindResourceW(Some(module), PCWSTR(id as usize as *const u16), rt_rcdata);
            if res.is_invalid() {
                return None;
            }
            let size = SizeofResource(Some(module), res) as usize;
            let data = LoadResource(Some(module), res).ok()?;
            let ptr = LockResource(data) as *const u8;
            if ptr.is_null() || size < 2 {
                return None;
            }
            let bytes = std::slice::from_raw_parts(ptr, size);
            Some(utf16z(bytes))
        };
        let exec_file = read(201);
        let exec_args = read(202);
        let _ = FreeLibrary(module);
        let exec_file = exec_file.filter(|s| !s.trim().is_empty())?;
        Some(Bootstrap { exec_file, exec_args: exec_args.unwrap_or_default() })
    }
}

#[cfg(not(windows))]
pub fn read_bootstrap(_exe: &Path) -> Option<Bootstrap> {
    None
}

/// A NUL-terminated UTF-16LE string from resource bytes.
#[cfg_attr(not(windows), allow(dead_code))]
fn utf16z(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// Split the bootstrap's argument string the way Windows splits a command line for the common cases: spaces
/// separate, double quotes group (and are dropped).
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for ch in s.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

/// Why the launcher starts the bootstrap instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoDirect {
    /// The bootstrap names a path that isn't a plain path inside the install.
    UnsafePath(String),
    /// The program the bootstrap names isn't there.
    Missing(PathBuf),
}

/// The program the bootstrap at `m.launch.executable` would start, as a launch target: the path is resolved
/// against the bootstrap's folder inside `root` (refusing anything that leaves the install), and the bootstrap's
/// arguments go first.
pub fn plan(root: &Path, m: &Manifest, boot: &Bootstrap) -> Result<LaunchTarget, NoDirect> {
    let exec = boot.exec_file.trim().replace('\\', "/");
    let base = match m.launch.executable.rsplit_once('/') {
        Some((dir, _)) => format!("{dir}/"),
        None => String::new(),
    };
    let rel = format!("{base}{exec}");
    let exe = install::file_path(root, &rel).map_err(|_| NoDirect::UnsafePath(boot.exec_file.clone()))?;
    if !exe.is_file() {
        return Err(NoDirect::Missing(exe));
    }
    Ok(LaunchTarget { exe, lead_args: split_args(&boot.exec_args) })
}

/// What to start for this game: the Unreal game program past its bootstrap when that is possible, else `None`
/// (start the manifest's executable as before).
pub fn direct_target(root: &Path, m: &Manifest) -> Option<LaunchTarget> {
    let bootstrap = install::file_path(root, &m.launch.executable).ok()?;
    let boot = read_bootstrap(&bootstrap)?;
    if !crate::prereqs::vcrt_ok() {
        // the bootstrap installs the VC++ runtime itself before starting the game
        log::info!("VC++ runtime not found: starting the game through its bootstrap");
        return None;
    }
    match plan(root, m, &boot) {
        Ok(t) => Some(t),
        Err(e) => {
            log::warn!("starting the game through its bootstrap: {e:?}");
            None
        }
    }
}

/// Plain advice for a game Windows refused to start.
#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
pub struct LaunchHelp {
    /// Windows' error code (or the bootstrap's 9005 when it is all we have).
    pub code: i32,
    /// Short reason, used as the report's summary ("Windows blocked the game: antivirus"). Stays English.
    pub reason: String,
    pub title: String,
    pub message: String,
    pub steps: Vec<String>,
    pub help_url: Option<String>,
    // The texts above for the player's language (state::Msg); the English stays the fallback.
    pub title_msg: Msg,
    pub message_msg: Msg,
    pub steps_msg: Vec<Msg>,
}

/// The website's help page for a launcher whose API base is `api_base` (`https://www.zirtola.com/api/launcher`).
pub fn help_url(api_base: &str) -> Option<String> {
    let u = url::Url::parse(api_base).ok()?;
    match u.scheme() {
        "http" | "https" => Some(format!("{}{HELP_PATH}", u.origin().ascii_serialization())),
        _ => None,
    }
}

/// Map a Windows error from starting the game (or the bootstrap's 9005) to what the player should do.
/// Each text is (key in ui/src/i18n/en.ts, the same English with `{exe}` and `{code}` as placeholders).
pub fn launch_help(code: i32, exe_name: &str, help_url: Option<String>) -> LaunchHelp {
    type Line = (&'static str, &'static str);
    const VERIFY_THEN_PLAY: Line = ("lh.verifyThenPlay", "In the launcher, press Verify and repair files, then press Play.");
    const COULD_NOT_START: Line = ("lh.couldNotStart.title", "Windows couldn't start the game");
    let (reason, title, message, steps): (&str, Line, Line, Vec<Line>) = match code {
        // ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_BAD_EXE_FORMAT
        2 | 3 | 193 => (
            "game file missing",
            ("lh.missing.title", "A game file is missing"),
            ("lh.missing.message", "Windows couldn't find {exe} in the game's folder. An antivirus may have removed it, or the install is incomplete."),
            vec![
                ("lh.missing.step1", "Open your antivirus' quarantine (Windows Security > Virus & threat protection > Protection history) and restore {exe} if it is listed."),
                ("lh.missing.step2", "In the launcher, press Verify and repair files (the check-mark button next to Play) to download any missing files."),
                ("lh.missing.step3", "Press Play again."),
            ],
        ),
        // ERROR_ACCESS_DENIED
        5 => (
            "access denied",
            ("lh.denied.title", "Windows denied access to the game"),
            ("lh.denied.message", "Windows refused to start {exe} (access denied). This is usually an antivirus or Controlled folder access holding the file."),
            vec![
                ("lh.denied.step1", "Open Windows Security > Virus & threat protection > Protection history and allow {exe} if it was blocked."),
                ("lh.denied.step2", "If Controlled folder access is on (Ransomware protection), allow the game through it, or install games outside protected folders."),
                ("lh.denied.step3", "Make sure your antivirus isn't scanning a just-updated file: wait a minute and press Play again."),
                ("lh.denied.step4", "If it still fails, press Verify and repair files in the launcher."),
            ],
        ),
        // ERROR_VIRUS_INFECTED, ERROR_VIRUS_DELETED
        225 | 226 => (
            "antivirus",
            ("lh.antivirus.title", "Your antivirus blocked the game"),
            ("lh.antivirus.message", "Windows reported that an antivirus blocked {exe} as a threat. The game is safe; new games are often flagged before antivirus vendors have seen them."),
            vec![
                ("lh.antivirus.step1", "Open Windows Security > Virus & threat protection > Protection history (or your antivirus' quarantine)."),
                ("lh.antivirus.step2", "Find the entry for {exe}, choose Actions > Allow (or Restore)."),
                ("lh.antivirus.step3", "Optionally add the game's install folder as an exclusion so updates aren't flagged again."),
                ("lh.antivirus.step4", "In the launcher, press Verify and repair files in case the file was removed, then press Play."),
            ],
        ),
        // ERROR_SYSTEM_INTEGRITY_POLICY_VIOLATION
        4551 => (
            "Smart App Control",
            ("lh.sac.title", "Smart App Control blocked the game"),
            ("lh.sac.message", "Windows' Smart App Control refused to start {exe}. It blocks programs it doesn't recognise yet, even when they are safe."),
            vec![
                ("lh.sac.step1", "Open Windows Security > App & browser control > Smart App Control settings."),
                ("lh.sac.step2", "Smart App Control can only be switched to Off there (Windows can't switch it back on without resetting the PC); decide whether you want that."),
                ("lh.sac.step3", "The help page below explains the choice and other options."),
            ],
        ),
        // ERROR_ACCESS_DISABLED_BY_POLICY
        1260 => (
            "blocked by policy",
            ("lh.policy.title", "A Windows policy blocked the game"),
            ("lh.policy.message", "A Windows policy on this PC (for example AppLocker or a school or work policy) blocked {exe}."),
            vec![("lh.policy.step1", "Ask whoever manages this PC to allow the game, or play on a PC you manage.")],
        ),
        BOOTSTRAP_COULD_NOT_START => (
            "game could not start",
            COULD_NOT_START,
            ("lh.starter.message", "The game's starter couldn't start the game itself. This is usually an antivirus or Smart App Control blocking it."),
            vec![
                ("lh.starter.step1", "Open Windows Security > Virus & threat protection > Protection history and allow the game if it is listed."),
                ("lh.starter.step2", "Check Windows Security > App & browser control > Smart App Control."),
                VERIFY_THEN_PLAY,
            ],
        ),
        _ => (
            "game could not start",
            COULD_NOT_START,
            ("lh.couldNotStart.message", "Windows refused to start {exe} (error {code})."),
            vec![("lh.couldNotStart.step1", "Check your antivirus for a blocked or quarantined game file and allow it."), VERIFY_THEN_PLAY],
        ),
    };
    // The English with the values in, and the key with the same values.
    let fill = |(key, text): Line| -> (String, Msg) {
        let mut m = Msg::new(key);
        if text.contains("{exe}") {
            m = m.var("exe", exe_name);
        }
        if text.contains("{code}") {
            m = m.var("code", code);
        }
        (text.replace("{exe}", exe_name).replace("{code}", &code.to_string()), m)
    };
    let (title, title_msg) = fill(title);
    let (message, message_msg) = fill(message);
    let (steps, steps_msg) = steps.into_iter().map(fill).unzip();
    LaunchHelp {
        code,
        reason: format!("Windows blocked the game: {reason} (Windows error {code})"),
        title,
        message,
        steps,
        help_url,
        title_msg,
        message_msg,
        steps_msg,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use zirtola_core::manifest::LaunchSpec;

    fn manifest(exe: &str) -> Manifest {
        Manifest {
            schema: 1,
            game_id: "dirt-simulator".into(),
            version: "0.4.26".into(),
            build_id: "t".into(),
            platform: "win64".into(),
            created_at: "2026-11-27T00:00:00Z".into(),
            launch: LaunchSpec { executable: exe.into(), args: vec![], working_dir: None },
            total_size: 0,
            files: vec![],
        }
    }

    fn boot() -> Bootstrap {
        Bootstrap {
            exec_file: "GranitePit\\Binaries\\Win64\\GranitePit-Win64-Shipping.exe".into(),
            exec_args: "GranitePit".into(),
        }
    }

    #[test]
    fn plan_resolves_the_shipping_exe_next_to_the_bootstrap() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("GranitePit").join("Binaries").join("Win64");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("GranitePit-Win64-Shipping.exe"), b"MZ").unwrap();
        let t = plan(dir.path(), &manifest("GranitePit.exe"), &boot()).unwrap();
        assert_eq!(t.exe, dir.path().join("GranitePit/Binaries/Win64/GranitePit-Win64-Shipping.exe"));
        assert_eq!(t.lead_args, vec!["GranitePit".to_string()]);
    }

    #[test]
    fn plan_is_relative_to_a_bootstrap_in_a_subfolder() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("Game").join("GranitePit").join("Binaries").join("Win64");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("GranitePit-Win64-Shipping.exe"), b"MZ").unwrap();
        let t = plan(dir.path(), &manifest("Game/GranitePit.exe"), &boot()).unwrap();
        assert_eq!(t.exe, dir.path().join("Game/GranitePit/Binaries/Win64/GranitePit-Win64-Shipping.exe"));
    }

    #[test]
    fn plan_falls_back_when_the_shipping_exe_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        match plan(dir.path(), &manifest("GranitePit.exe"), &boot()) {
            Err(NoDirect::Missing(p)) => assert!(p.ends_with("GranitePit-Win64-Shipping.exe")),
            other => panic!("expected Missing, got {other:?}"),
        }
    }

    #[test]
    fn plan_refuses_paths_that_leave_the_install() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["..\\..\\Windows\\System32\\cmd.exe", "C:\\Windows\\System32\\cmd.exe", "\\\\server\\share\\x.exe"] {
            let b = Bootstrap { exec_file: bad.into(), exec_args: String::new() };
            assert!(matches!(plan(dir.path(), &manifest("GranitePit.exe"), &b), Err(NoDirect::UnsafePath(_))), "{bad}");
        }
    }

    #[test]
    fn split_args_handles_quotes_and_spaces() {
        assert_eq!(split_args("GranitePit"), vec!["GranitePit"]);
        assert_eq!(split_args(""), Vec::<String>::new());
        assert_eq!(split_args("  a  b "), vec!["a", "b"]);
        assert_eq!(
            split_args("\"..\\..\\..\\My Game\\My Game.uproject\" -x"),
            vec!["..\\..\\..\\My Game\\My Game.uproject", "-x"]
        );
        assert_eq!(split_args("\"\""), vec![""]);
    }

    #[test]
    fn utf16z_stops_at_the_terminator() {
        let mut b: Vec<u8> = "GranitePit".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        b.extend([0, 0, b'P', 0]);
        assert_eq!(utf16z(&b), "GranitePit");
    }

    #[test]
    fn error_codes_map_to_their_advice() {
        let url = help_url("https://www.zirtola.com/api/launcher");
        assert_eq!(url.as_deref(), Some("https://www.zirtola.com/help/installing-on-windows#game-blocked"));
        let exe = "GranitePit-Win64-Shipping.exe";
        let cases = [
            (2, "A game file is missing", "game file missing"),
            (5, "Windows denied access to the game", "access denied"),
            (225, "Your antivirus blocked the game", "antivirus"),
            (4551, "Smart App Control blocked the game", "Smart App Control"),
            (9005, "Windows couldn't start the game", "game could not start"),
            (1234, "Windows couldn't start the game", "game could not start"),
        ];
        for (code, title, reason) in cases {
            let h = launch_help(code, exe, url.clone());
            assert_eq!(h.code, code);
            assert_eq!(h.title, title, "code {code}");
            assert_eq!(h.reason, format!("Windows blocked the game: {reason} (Windows error {code})"));
            assert!(!h.steps.is_empty());
            assert!(h.steps.iter().all(|s| !s.contains("{exe}")));
            assert_eq!(h.help_url, url);
        }
        assert!(launch_help(2, exe, None).steps.iter().any(|s| s.contains("Verify and repair files")));
        assert!(launch_help(225, exe, None).steps.iter().any(|s| s.contains(exe)));
        assert!(launch_help(1234, exe, None).message.contains("error 1234"));
    }

    /// Every text of every advice has a key whose English (ui/src/i18n/en.ts) says the same thing.
    #[test]
    fn advice_carries_keys_that_say_the_same_in_english() {
        use crate::state::msg_test::assert_says;
        for code in [2, 3, 193, 5, 225, 226, 4551, 1260, BOOTSTRAP_COULD_NOT_START, 1234] {
            let h = launch_help(code, "GranitePit-Win64-Shipping.exe", None);
            assert_says(&h.title_msg, &h.title);
            assert_says(&h.message_msg, &h.message);
            assert_eq!(h.steps.len(), h.steps_msg.len(), "code {code}");
            for (m, s) in h.steps_msg.iter().zip(&h.steps) {
                assert_says(m, s);
            }
        }
    }

    #[test]
    fn help_url_needs_a_web_base() {
        assert_eq!(help_url("http://127.0.0.1:8787").as_deref(), Some("http://127.0.0.1:8787/help/installing-on-windows#game-blocked"));
        assert_eq!(help_url("not a url"), None);
        assert_eq!(help_url("file:///c:/x"), None);
    }

    /// The installed Dirt Digger's real bootstrap, when this PC has it: its resources name the Shipping exe and
    /// the project name (what UE's packager writes for a code project).
    #[cfg(windows)]
    #[test]
    fn reads_a_real_unreal_bootstrap_when_installed() {
        let p = Path::new("C:\\Zirtola Games\\Dirt Digger\\GranitePit.exe");
        if !p.is_file() {
            eprintln!("skipped: no installed bootstrap");
            return;
        }
        let b = read_bootstrap(p).expect("bootstrap resources");
        assert_eq!(b.exec_file, "GranitePit\\Binaries\\Win64\\GranitePit-Win64-Shipping.exe");
        assert_eq!(b.exec_args, "GranitePit");
    }

    /// An ordinary program has no bootstrap resources: the launcher starts it as it is.
    #[cfg(windows)]
    #[test]
    fn an_ordinary_exe_is_not_a_bootstrap() {
        let sys = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows"));
        assert_eq!(read_bootstrap(&sys.join("System32").join("notepad.exe")), None);
        assert_eq!(read_bootstrap(Path::new("C:\\definitely\\not\\here.exe")), None);
    }
}
