//! Installing a launcher update: start the setup, then get out of its way.
//!
//! The setup's first step is Tauri's "is it running?" check (Windows Restart Manager on
//! `zirtola-launcher.exe`). The updater plugin used to start the setup and then call
//! `std::process::exit` from a worker thread while the window, WebView2 and our background
//! threads were all still alive. A process that is part-way through exiting can't be ended by
//! anyone (TerminateProcess answers "access denied"), and if that exit stalls the setup reports
//! "Failed to kill Zirtola Launcher" and the uninstaller keeps saying the launcher is running
//! with nothing on screen. So this closes the window first (WebView2 shuts its processes down),
//! notes it in startup.log, and then ends the process outright: there is nothing left to save
//! (settings, installs and playtime are written as they change; downloads must be finished or
//! paused before an update starts; an update never starts while a game runs).
//! The setup itself also waits for, and if needed ends, a launcher still running from its folder
//! (installer/hooks.nsh), so a launcher left over from anything else can't block it either.

use std::path::Path;
use std::sync::atomic::AtomicBool;
#[cfg(windows)]
use std::sync::atomic::Ordering;
use tauri::AppHandle;
#[cfg(windows)]
use tauri::Manager;

/// Set once the update's setup is running: the launcher's exit then ends the process outright (lib.rs).
pub static QUITTING: AtomicBool = AtomicBool::new(false);

/// Starts `setup` like the updater plugin does (passive, update mode, relaunch when done),
/// then closes the launcher. Only returns if the setup could not be started.
#[cfg(windows)]
pub fn run_setup_and_quit(app: &AppHandle, setup: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;

    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let file = wide(setup.as_os_str());
    let params = wide(std::ffi::OsStr::new("/P /R /UPDATE"));
    let r = unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(file.as_ptr()), PCWSTR(params.as_ptr()), PCWSTR::null(), SW_SHOW)
    };
    if r.0 as isize <= 32 {
        return Err(format!("couldn't start the update setup (ShellExecute {})", r.0 as isize));
    }
    crate::startup::note(format!("launcher update: setup started ({}), closing the launcher for it", setup.display()));

    QUITTING.store(true, Ordering::SeqCst);
    // Close the window: WebView2 ends its browser processes with it, and closing the last window ends the
    // event loop (lib.rs then calls end_this_process). The sleep is only a fallback for an exit that never comes.
    for (_, w) in app.webview_windows() {
        let _ = w.destroy();
    }
    std::thread::sleep(std::time::Duration::from_millis(1500));
    crate::startup::note("launcher update: the launcher had not closed after 1.5 s: ending it");
    end_this_process()
}

#[cfg(not(windows))]
pub fn run_setup_and_quit(_app: &AppHandle, _setup: &Path) -> Result<(), String> {
    Err("launcher updates are only installed on Windows".into())
}

/// Ends this process at once. Unlike `std::process::exit` it runs no DLL shutdown code, so it
/// can't hang half-way through exiting (a state in which nothing can end the process any more).
#[cfg(windows)]
pub fn end_this_process() -> ! {
    use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
    // (TerminateProcess on our own process doesn't return)
    std::process::exit(0)
}

#[cfg(not(windows))]
pub fn end_this_process() -> ! {
    std::process::exit(0)
}
