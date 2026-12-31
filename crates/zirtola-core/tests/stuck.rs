//! Ways an update can hang or fail for good: a chunk server that stalls, drops or comes and goes, files another
//! program holds or takes away, a full disk, and a launcher that was ended in the middle of its work.

use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;
use zirtola_core::install::{self, ApplyOptions, InstallError, Journal, Patience};
use zirtola_core::keys::generate;
use zirtola_core::manifest::{Chunk, FileEntry, LaunchSpec, Manifest, SignedManifest, SCHEMA};
use zirtola_core::TrustedKeys;

const CHUNK: usize = 64 * 1024;

/// A chunk server that can misbehave.
#[derive(Default)]
struct Server {
    chunks: Mutex<HashMap<String, Vec<u8>>>,
    hits: Mutex<Vec<String>>,
    /// Drop every connection without an answer (no internet).
    down: AtomicBool,
    /// This many answers stop half-way through a chunk and the connection drops.
    cut: AtomicUsize,
    /// This many answers send a few bytes a second and never get anywhere.
    drip: AtomicUsize,
    /// This many answers send half a chunk and then nothing, with the connection open.
    silent: AtomicUsize,
    /// Every answer comes this many ms late.
    late_ms: AtomicUsize,
}

fn take(n: &AtomicUsize) -> bool {
    n.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |v| v.checked_sub(1)).is_ok()
}

async fn serve(server: Arc<Server>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let server = server.clone();
            tokio::spawn(async move {
                if server.down.load(Ordering::SeqCst) {
                    return;
                }
                let mut buf = Vec::new();
                let mut tmp = [0u8; 2048];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                }
                let req = String::from_utf8_lossy(&buf);
                let hash = req.split_whitespace().nth(1).unwrap_or("").trim_start_matches("/c/").to_string();
                let Some(b) = server.chunks.lock().unwrap().get(&hash).cloned() else {
                    let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                    return;
                };
                server.hits.lock().unwrap().push(hash);
                tokio::time::sleep(Duration::from_millis(server.late_ms.load(Ordering::SeqCst) as u64)).await;
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len());
                let _ = sock.write_all(head.as_bytes()).await;
                if take(&server.cut) {
                    let _ = sock.write_all(&b[..b.len() / 2]).await;
                    return;
                }
                if take(&server.drip) {
                    for x in b.iter() {
                        if sock.write_all(&[*x]).await.is_err() {
                            return;
                        }
                        let _ = sock.flush().await;
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    return;
                }
                if take(&server.silent) {
                    let _ = sock.write_all(&b[..b.len() / 2]).await;
                    tokio::time::sleep(Duration::from_secs(600)).await;
                    return;
                }
                let _ = sock.write_all(&b).await;
            });
        }
    });
    format!("http://{addr}/c/{{hash}}")
}

fn bytes(seed: u64, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut x = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
    while out.len() < len {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        out.extend_from_slice(&x.to_le_bytes());
    }
    out.truncate(len);
    out
}

fn hex256(d: &[u8]) -> String {
    hex::encode(Sha256::digest(d))
}

/// Build a manifest from in-memory files, registering chunks with the server.
fn make_build(server: &Server, version: &str, files: &[(&str, Vec<u8>)]) -> Manifest {
    let mut entries = Vec::new();
    for (path, data) in files {
        let mut chunks = Vec::new();
        for (i, c) in data.chunks(CHUNK).enumerate() {
            let h = hex256(c);
            server.chunks.lock().unwrap().insert(h.clone(), c.to_vec());
            chunks.push(Chunk {
                hash: h,
                offset: (i * CHUNK) as u64,
                size: c.len() as u64,
            });
        }
        entries.push(FileEntry {
            path: path.to_string(),
            size: data.len() as u64,
            sha256: hex256(data),
            chunks,
        });
    }
    Manifest {
        schema: SCHEMA,
        game_id: "test-game".into(),
        version: version.into(),
        build_id: format!("build-{version}"),
        platform: "win64".into(),
        created_at: "2026-01-01T00:00:00Z".into(),
        launch: LaunchSpec {
            executable: files[0].0.into(),
            args: vec![],
            working_dir: None,
        },
        total_size: entries.iter().map(|e| e.size).sum(),
        files: entries,
    }
}

fn signed(m: &Manifest) -> (SignedManifest, TrustedKeys) {
    let (sk, jwk) = generate("k", Some("manifest"));
    let mut keys = TrustedKeys::new();
    keys.add_jwk(&jwk).unwrap();
    (SignedManifest::sign(m, "k", &sk).unwrap(), keys)
}

fn assert_files(root: &Path, files: &[(&str, Vec<u8>)]) {
    for (p, data) in files {
        let got = std::fs::read(root.join(p)).unwrap_or_else(|_| panic!("{p} missing"));
        assert!(got == *data, "{p} content differs");
    }
}

fn opts(template: &str) -> ApplyOptions {
    ApplyOptions {
        parallel: 4,
        http: reqwest::Client::new(),
        chunk_url_template: template.to_string(),
        force_rebuild: HashSet::new(),
        cancel: CancellationToken::new(),
        progress: None,
        space_margin: 0,
        patience: Patience { stall: Duration::from_secs(1), stall_bytes: 1024, offline: Duration::from_secs(60) },
    }
}

struct World {
    server: Arc<Server>,
    template: String,
    _dir: tempfile::TempDir,
    root: std::path::PathBuf,
}

async fn world() -> World {
    let server = Arc::new(Server::default());
    let template = serve(server.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Game");
    World { server, template, _dir: dir, root }
}

impl World {
    async fn apply(&self, m: &Manifest) -> Result<(), InstallError> {
        install::apply(&self.root, &signed(m).0, m, opts(&self.template)).await
    }
    fn part(&self, p: &str) -> std::path::PathBuf {
        self.root.join(format!("{p}.zpart"))
    }
    /// The journal a launcher leaves behind when it is ended while downloading: these chunks were noted as done.
    fn journal(&self, j: &Journal) {
        std::fs::create_dir_all(self.root.join(".zirtola")).unwrap();
        std::fs::write(Journal::path(&self.root), serde_json::to_vec(j).unwrap()).unwrap();
    }
}

async fn within<T>(secs: u64, what: &str, f: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(secs), f).await.unwrap_or_else(|_| panic!("{what}: still going after {secs} s"))
}

// ---------------------------------------------------------------- connection

/// Handled before: a connection cut in the middle of a chunk is tried again.
#[tokio::test]
async fn a_connection_cut_in_a_chunk_is_retried() {
    let w = world().await;
    let files = vec![("Game.exe", bytes(1, 6 * CHUNK))];
    let m = make_build(&w.server, "1", &files);
    w.server.cut.store(3, Ordering::SeqCst);
    within(20, "cut", w.apply(&m)).await.unwrap();
    assert_files(&w.root, &files);
}

/// Bytes that keep trickling in reset a read timeout every time, so the update stood still with no error.
#[tokio::test]
async fn a_trickling_connection_is_dropped_and_retried() {
    let w = world().await;
    let files = vec![("Game.exe", bytes(2, 6 * CHUNK))];
    let m = make_build(&w.server, "1", &files);
    w.server.drip.store(2, Ordering::SeqCst);
    within(20, "trickle", w.apply(&m)).await.unwrap();
    assert_files(&w.root, &files);
}

/// The engine doesn't lean on the HTTP client's own timeouts.
#[tokio::test]
async fn a_silent_connection_is_dropped_and_retried() {
    let w = world().await;
    let files = vec![("Game.exe", bytes(3, 6 * CHUNK))];
    let m = make_build(&w.server, "1", &files);
    w.server.silent.store(2, Ordering::SeqCst);
    within(20, "silence", w.apply(&m)).await.unwrap();
    assert_files(&w.root, &files);
}

/// A router restart takes longer than the 15 s the old retries lasted: the update waits, says so, and goes on.
#[tokio::test]
async fn half_a_minute_without_internet_is_waited_out() {
    let w = world().await;
    let files = vec![("Game.exe", bytes(4, 6 * CHUNK))];
    let m = make_build(&w.server, "1", &files);
    w.server.down.store(true, Ordering::SeqCst);
    let s = w.server.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(25)).await;
        s.down.store(false, Ordering::SeqCst);
    });
    let said = Arc::new(AtomicBool::new(false));
    let said2 = said.clone();
    let mut o = opts(&w.template);
    o.progress = Some(Arc::new(move |p| {
        if p.waiting {
            said2.store(true, Ordering::SeqCst);
        }
    }));
    within(55, "offline", install::apply(&w.root, &signed(&m).0, &m, o)).await.unwrap();
    assert_files(&w.root, &files);
    assert!(said.load(Ordering::SeqCst), "the wait must be shown");
}

/// It doesn't wait for ever either, and what ends it is named as the connection.
#[tokio::test]
async fn no_internet_ends_with_a_connection_error() {
    let w = world().await;
    let m = make_build(&w.server, "1", &[("Game.exe", bytes(5, 2 * CHUNK))]);
    w.server.down.store(true, Ordering::SeqCst);
    let mut o = opts(&w.template);
    o.patience.offline = Duration::from_secs(3);
    let r = within(20, "offline", install::apply(&w.root, &signed(&m).0, &m, o)).await;
    assert!(matches!(r, Err(InstallError::ConnectionLost(_))), "{r:?}");
    assert!(Journal::load(&w.root).is_some(), "kept for resume");
}

// ---------------------------------------------------------------- resume after the launcher or the PC went down

fn half_done(m: &Manifest) -> Journal {
    Journal {
        build_id: m.build_id.clone(),
        version: m.version.clone(),
        files: m.files.iter().map(|f| f.path.clone()).collect(),
        done: m.files.iter().map(|f| (f.path.clone(), vec![0, 1])).collect(),
        ..Default::default()
    }
}

/// The journal said two chunks were done, but their bytes never reached the disk (power cut): the damaged file
/// was put in place as a finished install.
#[tokio::test]
async fn chunks_lost_in_a_power_cut_are_fetched_again() {
    let w = world().await;
    let files = vec![("Game.exe", bytes(6, 5 * CHUNK))];
    let m = make_build(&w.server, "1", &files);
    w.journal(&half_done(&m));
    let mut part = files[0].1.clone();
    part[CHUNK..].fill(0); // chunk 0 arrived, chunk 1 didn't
    std::fs::write(w.part("Game.exe"), part).unwrap();
    w.apply(&m).await.unwrap();
    assert_files(&w.root, &files);
    assert_eq!(w.server.hits.lock().unwrap().len(), 4, "the chunk that did arrive is kept");
}

/// The staged file itself is gone (antivirus, a player tidying up): its chunks were still counted as done.
#[tokio::test]
async fn a_staged_file_that_vanished_is_fetched_again() {
    let w = world().await;
    let files = vec![("Game.exe", bytes(7, 5 * CHUNK))];
    let m = make_build(&w.server, "1", &files);
    w.journal(&half_done(&m));
    w.apply(&m).await.unwrap();
    assert_files(&w.root, &files);
}

/// Gone between the download and the swap: every later try failed with "staged file is missing", for good.
#[tokio::test]
async fn a_staged_file_taken_before_the_swap_does_not_block_later_tries() {
    let w = world().await;
    let files = vec![("Game.exe", bytes(8, 3 * CHUNK)), ("b.pak", bytes(9, 3 * CHUNK))];
    let m = make_build(&w.server, "1", &files);
    w.journal(&Journal { committing: true, ..half_done(&m) });
    std::fs::write(w.part("b.pak"), &files[1].1).unwrap();
    let first = w.apply(&m).await;
    assert!(matches!(first, Err(InstallError::StagedFileGone(ref p)) if p == "Game.exe"), "{first:?}");
    w.apply(&m).await.unwrap();
    assert_files(&w.root, &files);
}

/// The same with an older copy of the file in place: the old file was taken for the new one.
#[tokio::test]
async fn an_old_file_is_not_taken_for_the_new_one_after_a_broken_swap() {
    let w = world().await;
    let v1 = vec![("Game.exe", bytes(10, 3 * CHUNK)), ("b.pak", bytes(11, 3 * CHUNK))];
    w.apply(&make_build(&w.server, "1", &v1)).await.unwrap();
    let v2 = vec![("Game.exe", bytes(12, 3 * CHUNK)), ("b.pak", bytes(13, 3 * CHUNK))];
    let m2 = make_build(&w.server, "2", &v2);
    w.journal(&Journal { committing: true, ..half_done(&m2) });
    std::fs::write(w.root.join("b.pak"), &v2[1].1).unwrap(); // already swapped
    let _ = w.apply(&m2).await;
    w.server.hits.lock().unwrap().clear();
    w.apply(&m2).await.unwrap();
    assert_files(&w.root, &v2);
    assert_eq!(w.server.hits.lock().unwrap().len(), 3, "the file already in place is not fetched again");
}

/// An update stopped in the swap (game open) and a newer version came out: files of the skipped version stayed.
#[tokio::test]
async fn a_newer_version_after_a_half_done_swap_leaves_nothing_of_the_skipped_one() {
    let w = world().await;
    let v1 = vec![("Game.exe", bytes(14, 3 * CHUNK)), ("b.pak", bytes(15, 3 * CHUNK))];
    w.apply(&make_build(&w.server, "1", &v1)).await.unwrap();
    let v2 = vec![("Game.exe", bytes(16, 3 * CHUNK)), ("b.pak", bytes(17, 3 * CHUNK)), ("extra.pak", bytes(18, CHUNK))];
    let m2 = make_build(&w.server, "2", &v2);
    w.journal(&Journal { committing: true, ..half_done(&m2) });
    std::fs::write(w.root.join("Game.exe"), &v2[0].1).unwrap(); // swapped
    std::fs::write(w.root.join("extra.pak"), &v2[2].1).unwrap(); // swapped
    std::fs::write(w.part("b.pak"), &v2[1].1).unwrap(); // not yet
    // version 3 has version 1's exe again (the small starter program often doesn't change)
    let v3 = vec![("Game.exe", v1[0].1.clone()), ("b.pak", bytes(19, 3 * CHUNK))];
    w.apply(&make_build(&w.server, "3", &v3)).await.unwrap();
    assert_files(&w.root, &v3);
    assert!(!w.root.join("extra.pak").exists(), "a pak of the skipped version must not stay in the game");
    assert!(!w.part("b.pak").exists());
}

/// The note of the installed version is unreadable (disk trouble): update, repair and resume all failed for good.
#[tokio::test]
async fn an_unreadable_install_note_is_rebuilt_from_the_files() {
    let w = world().await;
    let files = vec![("Game.exe", bytes(20, 3 * CHUNK)), ("b.pak", bytes(21, 3 * CHUNK))];
    let m = make_build(&w.server, "1", &files);
    w.apply(&m).await.unwrap();
    std::fs::write(w.root.join(".zirtola/manifest.json"), vec![0u8; 500]).unwrap();
    w.server.hits.lock().unwrap().clear();
    w.apply(&m).await.unwrap();
    assert_files(&w.root, &files);
    assert_eq!(w.server.hits.lock().unwrap().len(), 0, "good files are not fetched again");
    assert!(install::installed_manifest(&w.root).unwrap().is_some());
}

// ---------------------------------------------------------------- disk full

/// A full disk left an empty staged file; the next try counted it as space already taken and got past the check.
#[tokio::test]
async fn a_full_disk_is_named_on_the_second_try_too() {
    let w = world().await;
    let mut m = make_build(&w.server, "1", &[("Game.exe", bytes(22, CHUNK))]);
    m.files[0].size = 1 << 50; // 1 PB: no disk has it
    for n in 1..=2 {
        let r = w.apply(&m).await;
        assert!(matches!(r, Err(InstallError::InsufficientSpace { .. })), "try {n}: {r:?}");
        std::fs::write(w.part("Game.exe"), b"").unwrap();
    }
}

/// The disk really fills up in the middle of a download (something else writes to it), then there is room again.
/// Needs a small disk of its own: a folder on one of about 8 MB in ZIRTOLA_SMALL_DISK, for example (no root needed)
/// `unshare -rm sh -c 'mount -t tmpfs -o size=8m none /mnt && ZIRTOLA_SMALL_DISK=/mnt cargo test -p zirtola-core --test stuck full'`
#[tokio::test]
async fn a_disk_that_fills_up_during_the_download() {
    let Some(disk) = std::env::var_os("ZIRTOLA_SMALL_DISK").map(std::path::PathBuf::from) else { return };
    let mut w = world().await;
    w.root = disk.join("Game");
    let files = vec![("Game.exe", bytes(40, 80 * CHUNK))]; // 5 MB
    let m = make_build(&w.server, "1", &files);
    w.server.late_ms.store(100, Ordering::SeqCst);
    let (s, filler) = (w.server.clone(), disk.join("filler"));
    let f2 = filler.clone();
    tokio::spawn(async move {
        while s.hits.lock().unwrap().len() < 12 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        use std::io::Write;
        let mut f = std::fs::File::create(f2).unwrap();
        while f.write_all(&[1; 4096]).is_ok() {}
    });
    let r = within(60, "full disk", w.apply(&m)).await;
    assert!(matches!(r, Err(InstallError::InsufficientSpace { .. })), "{r:?}");
    assert!(filler.metadata().unwrap().len() > 0);
    std::fs::remove_file(&filler).unwrap();
    within(60, "room again", w.apply(&m)).await.unwrap();
    assert_files(&w.root, &files);
    std::fs::remove_dir_all(&w.root).unwrap();
}

// ---------------------------------------------------------------- files held by another program (Windows)

#[cfg(windows)]
mod held {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    /// Opens `p` the way a scanner or backup tool does: others may read it, nobody may replace it.
    fn hold(p: &Path) -> std::fs::File {
        std::fs::OpenOptions::new().read(true).share_mode(1).open(p).unwrap()
    }

    /// The journal is written every 2 s. A scanner reading it at that moment ended the whole download.
    #[tokio::test]
    async fn a_scanner_on_the_journal_does_not_end_the_download() {
        let w = world().await;
        let files = vec![("Game.exe", bytes(30, 4 * CHUNK))];
        let m = make_build(&w.server, "1", &files);
        w.server.down.store(true, Ordering::SeqCst);
        let (s, root) = (w.server.clone(), w.root.clone());
        let holder = tokio::spawn(async move {
            while !Journal::path(&root).exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let f = hold(&Journal::path(&root));
            tokio::time::sleep(Duration::from_millis(2500)).await; // (the next save is due at the first chunk)
            s.down.store(false, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(1500)).await;
            drop(f);
        });
        within(30, "journal held", w.apply(&m)).await.unwrap();
        holder.await.unwrap();
        assert_files(&w.root, &files);
    }

    /// Handled before: a file held for a moment at the swap.
    #[tokio::test]
    async fn a_file_held_for_a_moment_at_the_swap_is_waited_for() {
        let w = world().await;
        w.apply(&make_build(&w.server, "1", &[("Game.exe", bytes(31, CHUNK))])).await.unwrap();
        let f = hold(&w.root.join("Game.exe"));
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            drop(f);
        });
        let v2 = vec![("Game.exe", bytes(32, CHUNK))];
        w.apply(&make_build(&w.server, "2", &v2)).await.unwrap();
        assert_files(&w.root, &v2);
    }

    /// Handled before: held for good (the game is open) is reported with the file's name, and a later try goes on
    /// without downloading again.
    #[tokio::test]
    async fn a_file_in_use_is_named_and_the_next_try_finishes() {
        let w = world().await;
        w.apply(&make_build(&w.server, "1", &[("Game.exe", bytes(33, CHUNK))])).await.unwrap();
        let f = hold(&w.root.join("Game.exe"));
        let v2 = vec![("Game.exe", bytes(34, CHUNK))];
        let m2 = make_build(&w.server, "2", &v2);
        let t = Instant::now();
        let r = w.apply(&m2).await;
        assert!(matches!(r, Err(InstallError::FileInUse(ref p)) if p == "Game.exe"), "{r:?}");
        assert!(t.elapsed() < Duration::from_secs(15));
        drop(f);
        w.server.hits.lock().unwrap().clear();
        w.apply(&m2).await.unwrap();
        assert_files(&w.root, &v2);
        assert_eq!(w.server.hits.lock().unwrap().len(), 0);
    }

    /// The staged file of a paused update held for a moment when it goes on: a bare "os error 32" before.
    #[tokio::test]
    async fn a_staged_file_held_at_the_start_is_waited_for() {
        let w = world().await;
        let files = vec![("Game.exe", bytes(35, 3 * CHUNK))];
        let m = make_build(&w.server, "1", &files);
        w.journal(&half_done(&m));
        std::fs::write(w.part("Game.exe"), &files[0].1).unwrap();
        let f = hold(&w.part("Game.exe"));
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            drop(f);
        });
        w.apply(&m).await.unwrap();
        assert_files(&w.root, &files);
    }

    /// A game copied from a backup or a CD can be marked read-only: Windows refused the swap every time.
    #[tokio::test]
    async fn read_only_game_files_are_replaced_and_removed() {
        let w = world().await;
        let v1 = vec![("Game.exe", bytes(36, CHUNK)), ("old.pak", bytes(37, CHUNK))];
        w.apply(&make_build(&w.server, "1", &v1)).await.unwrap();
        for f in ["Game.exe", "old.pak"] {
            let mut p = std::fs::metadata(w.root.join(f)).unwrap().permissions();
            p.set_readonly(true);
            std::fs::set_permissions(w.root.join(f), p).unwrap();
        }
        let v2 = vec![("Game.exe", bytes(38, CHUNK))];
        w.apply(&make_build(&w.server, "2", &v2)).await.unwrap();
        assert_files(&w.root, &v2);
        assert!(!w.root.join("old.pak").exists());
    }
}
