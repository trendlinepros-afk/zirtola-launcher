//! Install, patch and repair: bring an install folder to a target manifest.

use super::*;
use crate::manifest::{FileEntry, Manifest, SignedManifest};
use futures::StreamExt;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("cancelled")]
    Cancelled,
    #[error("not enough disk space: {needed} bytes needed, {available} bytes free")]
    InsufficientSpace { needed: u64, available: u64 },
    #[error("the download link expired")]
    ChunkUrlExpired,
    #[error("{0} is in use. Close the game and try again.")]
    FileInUse(String),
    /// No chunk arrived for [`Patience::offline`]. What is done is kept.
    #[error("no connection to the download server: {0}")]
    ConnectionLost(String),
    /// Something else on the PC deleted a downloaded file before it was put in place (antivirus, mostly).
    #[error("{0} was removed by another program while it was being installed")]
    StagedFileGone(String),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl From<std::io::Error> for InstallError {
    fn from(e: std::io::Error) -> Self {
        InstallError::Other(e.into())
    }
}

/// How long a download may stand still.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    /// A transfer that brings fewer than `stall_bytes` in this time is dropped and started again. (A read
    /// timeout alone never ends one that trickles.)
    pub stall: Duration,
    pub stall_bytes: u64,
    /// Without one finished chunk for this long, the job ends with [`InstallError::ConnectionLost`].
    pub offline: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Patience { stall: Duration::from_secs(30), stall_bytes: 16 * 1024, offline: Duration::from_secs(5 * 60) }
    }
}

pub struct ApplyOptions {
    /// Concurrent chunk transfers.
    pub parallel: usize,
    /// HTTP client for chunk downloads (should have connect/read timeouts, no total timeout).
    pub http: reqwest::Client,
    /// URL template with `{hash}` and optionally `{prefix}`.
    pub chunk_url_template: String,
    /// Files to rebuild even if they look unchanged (repair after verify).
    pub force_rebuild: HashSet<String>,
    pub cancel: CancellationToken,
    pub progress: Option<ProgressFn>,
    /// Space to leave free on the volume after the job, in bytes.
    pub space_margin: u64,
    pub patience: Patience,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Journal {
    pub build_id: String,
    pub version: String,
    /// Set once every chunk is in place and renames have started.
    pub committing: bool,
    /// Files being rebuilt as `.zpart`.
    pub files: Vec<String>,
    /// Path -> indices of chunks already written and verified.
    pub done: HashMap<String, Vec<u32>>,
    /// The staged bytes were flushed before this was written, so `done` can be believed. False while a
    /// download runs: after a crash or power cut every chunk in `done` is read back and checked.
    #[serde(default)]
    pub flushed: bool,
    /// Files an unfinished swap may already have replaced: the installed manifest says nothing about them, so
    /// they are checked by content.
    #[serde(default)]
    pub unsure: Vec<String>,
}

impl Journal {
    pub fn path(root: &Path) -> PathBuf {
        state_dir(root).join("pending.json")
    }
    pub fn load(root: &Path) -> Option<Journal> {
        std::fs::read(Self::path(root))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
    }
    /// Chunks an unfinished job in `root` has done (to tell whether a job got any further).
    pub fn chunks_done(root: &Path) -> usize {
        Self::load(root).map_or(0, |j| j.done.values().map(|v| v.len()).sum())
    }
    fn save(&self, root: &Path) -> std::io::Result<()> {
        write_atomic(
            &Self::path(root),
            &serde_json::to_vec(self).unwrap_or_default(),
        )
    }
}

struct Task {
    file: usize,
    index: u32,
    hash: String,
    offset: u64,
    size: u64,
}

struct Ctx {
    http: reqwest::Client,
    template: String,
    parts: Vec<Arc<std::fs::File>>,
    names: Vec<String>,
    root: PathBuf,
    local: HashMap<String, (PathBuf, u64, u64)>,
    network: AtomicU64,
    reused: AtomicU64,
    patience: Patience,
    /// When the last chunk arrived whole.
    last_chunk: std::sync::Mutex<Instant>,
    /// Transfers that failed and are waiting to be tried again.
    retrying: AtomicU64,
}

/// Counts a transfer as waiting for the connection for as long as it lives.
struct Retrying<'a>(&'a AtomicU64);
impl<'a> Retrying<'a> {
    fn new(n: &'a AtomicU64) -> Self {
        n.fetch_add(1, Ordering::Relaxed);
        Retrying(n)
    }
}
impl Drop for Retrying<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn report(opts: &ApplyOptions, p: Progress) {
    if let Some(f) = &opts.progress {
        f(&p);
    }
}

fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

pub(crate) fn read_at(path: &Path, offset: u64, size: u64) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path)?;
    f.seek(SeekFrom::Start(offset))?;
    let mut buf = vec![0u8; size as usize];
    f.read_exact(&mut buf)?;
    Ok(buf)
}

#[cfg_attr(unix, allow(unused_mut))]
fn write_at(f: &std::fs::File, mut offset: u64, mut data: &[u8]) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        while !data.is_empty() {
            let n = f.seek_write(data, offset)?;
            if n == 0 {
                return Err(std::io::ErrorKind::WriteZero.into());
            }
            data = &data[n..];
            offset += n as u64;
        }
        Ok(())
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        f.write_all_at(data, offset)
    }
}

enum FetchFailure {
    /// No connection, cut off, stalled, or the server is having trouble: worth waiting for.
    Connection(String),
    /// The answer isn't the chunk.
    BadData(String),
}

impl Ctx {
    fn url_for(&self, hash: &str) -> String {
        self.template
            .replace("{hash}", hash)
            .replace("{prefix}", &hash[..2])
    }

    async fn fetch(&self, t: &Task) -> Result<Vec<u8>, InstallError> {
        let url = self.url_for(&t.hash);
        let mut bad_data = 0;
        let mut attempt = 0u32;
        let mut failing: Option<(Instant, Retrying)> = None;
        loop {
            let last_err = match self.fetch_once(&url, t).await? {
                Ok(data) => {
                    let (hash, data) = tokio::task::spawn_blocking(move || (sha256_hex(&data), data))
                        .await
                        .map_err(anyhow::Error::from)?;
                    if hash == t.hash {
                        *self.last_chunk.lock().unwrap() = Instant::now();
                        return Ok(data);
                    }
                    bad_data += 1;
                    "chunk failed hash check".to_string()
                }
                Err(FetchFailure::BadData(e)) => {
                    bad_data += 1;
                    e
                }
                Err(FetchFailure::Connection(e)) => e,
            };
            // Wrong bytes don't get better with time; a lost connection does.
            if bad_data >= 5 {
                return Err(anyhow::anyhow!("could not download chunk {}: {}", &t.hash[..12], last_err).into());
            }
            let since = failing.get_or_insert_with(|| (Instant::now(), Retrying::new(&self.retrying))).0;
            let quiet = since.max(*self.last_chunk.lock().unwrap()).elapsed();
            if quiet >= self.patience.offline {
                return Err(InstallError::ConnectionLost(last_err));
            }
            attempt += 1;
            let wait = Duration::from_millis(500 * 2u64.pow(attempt.min(4)));
            tokio::time::sleep(wait.min(self.patience.offline - quiet)).await;
        }
    }

    /// One try at a chunk. The outer error ends the job; the inner one may be tried again.
    async fn fetch_once(&self, url: &str, t: &Task) -> Result<Result<Vec<u8>, FetchFailure>, InstallError> {
        use FetchFailure::*;
        let stall = self.patience.stall;
        let too_slow = || Ok(Err(Connection("the download server stopped sending".into())));
        // (without_url: the address carries the player's download link)
        let resp = match tokio::time::timeout(stall, self.http.get(url).send()).await {
            Err(_) => return too_slow(),
            Ok(Err(e)) => return Ok(Err(Connection(e.without_url().to_string()))),
            Ok(Ok(r)) => r,
        };
        let status = resp.status().as_u16();
        if status == 401 || status == 403 {
            return Err(InstallError::ChunkUrlExpired);
        }
        if status == 404 {
            return Err(anyhow::anyhow!("chunk {} is missing on the server", t.hash).into());
        }
        if !resp.status().is_success() {
            return Ok(Err(Connection(format!("HTTP {status}"))));
        }
        let mut buf = Vec::with_capacity(t.size as usize);
        let mut stream = resp.bytes_stream();
        let mut window = (Instant::now(), 0u64);
        loop {
            let b = match tokio::time::timeout(stall, stream.next()).await {
                Err(_) => return too_slow(),
                Ok(None) => return Ok(Ok(buf)),
                Ok(Some(Err(e))) => return Ok(Err(Connection(e.without_url().to_string()))),
                Ok(Some(Ok(b))) => b,
            };
            if (buf.len() + b.len()) as u64 > t.size {
                return Ok(Err(BadData("chunk larger than expected".into())));
            }
            self.network.fetch_add(b.len() as u64, Ordering::Relaxed);
            buf.extend_from_slice(&b);
            window.1 += b.len() as u64;
            if window.0.elapsed() >= stall {
                if window.1 < self.patience.stall_bytes && (buf.len() as u64) < t.size {
                    return too_slow();
                }
                window = (Instant::now(), 0);
            }
        }
    }

    /// Returns (file, index, size, reused).
    async fn run(self: Arc<Self>, t: Task) -> Result<(usize, u32, u64, bool), InstallError> {
        // 1. Reuse an identical chunk from the current install.
        if let Some((src, off, size)) = self.local.get(&t.hash).cloned() {
            if size == t.size {
                let want = t.hash.clone();
                let file = self.parts[t.file].clone();
                let offset = t.offset;
                let ok = tokio::task::spawn_blocking(move || -> bool {
                    match read_at(&src, off, size) {
                        Ok(data) if sha256_hex(&data) == want => {
                            write_at(&file, offset, &data).is_ok()
                        }
                        _ => false,
                    }
                })
                .await
                .unwrap_or(false);
                if ok {
                    self.reused.fetch_add(t.size, Ordering::Relaxed);
                    return Ok((t.file, t.index, t.size, true));
                }
            }
        }
        // 2. Download.
        let data = self.fetch(&t).await?;
        let file = self.parts[t.file].clone();
        let offset = t.offset;
        let name = self.names[t.file].clone();
        tokio::task::spawn_blocking(move || write_at(&file, offset, &data))
            .await
            .map_err(anyhow::Error::from)?
            .map_err(|e| disk_error(e, &name, &self.root, t.size))?;
        Ok((t.file, t.index, t.size, false))
    }
}

fn is_in_use(e: &std::io::Error) -> bool {
    // ERROR_SHARING_VIOLATION (32), ERROR_LOCK_VIOLATION (33), or access denied while a process holds the file.
    matches!(e.raw_os_error(), Some(32) | Some(33) | Some(5))
        || e.kind() == std::io::ErrorKind::PermissionDenied
}

fn is_disk_full(e: &std::io::Error) -> bool {
    // ERROR_HANDLE_DISK_FULL (39), ERROR_DISK_FULL (112); ENOSPC, EDQUOT
    #[cfg(windows)]
    let codes = [39, 112];
    #[cfg(not(windows))]
    let codes = [28, 122];
    e.raw_os_error().is_some_and(|c| codes.contains(&c))
}

/// An error while working on `name`, as something the player can act on. `needed`: bytes this step wanted.
fn disk_error(e: std::io::Error, name: &str, root: &Path, needed: u64) -> InstallError {
    if is_disk_full(&e) {
        let available = available_space(root).unwrap_or(0);
        return InstallError::InsufficientSpace { needed, available };
    }
    if is_in_use(&e) {
        return InstallError::FileInUse(name.to_string());
    }
    InstallError::Other(anyhow::Error::from(e).context(name.to_string()))
}

/// Do `f` on a file of the install. A scanner or backup tool can hold a file for a moment: tried for a few
/// seconds before it is called in use.
async fn patiently<T>(mut f: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let mut tries = 0;
    loop {
        match f() {
            Err(e) if is_in_use(&e) && tries < 8 => {
                tries += 1;
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            r => return r,
        }
    }
}

/// Windows refuses to replace or delete a file marked read-only (a game copied from a backup can be).
fn clear_readonly(p: &Path) {
    #[cfg(windows)]
    if let Ok(md) = std::fs::symlink_metadata(p) {
        let mut perm = md.permissions();
        if md.is_file() && perm.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            let _ = std::fs::set_permissions(p, perm);
        }
    }
    #[cfg(not(windows))]
    let _ = p;
}

/// Is `p` exactly the file `f` describes?
fn has_content(p: &Path, f: &FileEntry, read: &AtomicU64, cancel: &CancellationToken) -> bool {
    use super::verify::{check_file, FileState};
    matches!(check_file(p, f, read, cancel), Ok(FileState::Ok))
}

/// Checks that read a lot of the disk run off the async threads and show how far they are.
async fn with_progress<T: Send + 'static>(
    opts: &ApplyOptions,
    total: u64,
    work: impl FnOnce(&AtomicU64, &CancellationToken) -> T + Send + 'static,
) -> Result<T, InstallError> {
    let read = Arc::new(AtomicU64::new(0));
    let (r, c) = (read.clone(), opts.cancel.clone());
    let mut job = tokio::task::spawn_blocking(move || work(&r, &c));
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let out = loop {
        tokio::select! {
            r = &mut job => break r.map_err(anyhow::Error::from)?,
            _ = tick.tick() => report(opts, Progress {
                phase: Phase::Verifying,
                total_bytes: total,
                done_bytes: read.load(Ordering::Relaxed).min(total),
                network_bytes: 0,
                reused_bytes: 0,
                download_bytes: 0,
                waiting: false,
            }),
        }
    };
    if opts.cancel.is_cancelled() {
        return Err(InstallError::Cancelled);
    }
    Ok(out)
}

/// Bring `root` to `target`. Resumes an interrupted job for the same build.
pub async fn apply(
    root: &Path,
    target_env: &SignedManifest,
    target: &Manifest,
    opts: ApplyOptions,
) -> Result<(), InstallError> {
    let root = root.to_path_buf();
    let mut prog = Progress {
        phase: Phase::Preparing,
        total_bytes: 0,
        done_bytes: 0,
        network_bytes: 0,
        reused_bytes: 0,
        download_bytes: 0,
        waiting: false,
    };
    report(&opts, prog.clone());
    std::fs::create_dir_all(state_dir(&root))?;

    let current = installed_manifest(&root)?.map(|(_, m)| m);

    // Journal: resume the same build, otherwise clean up the old attempt.
    let mut journal = match Journal::load(&root) {
        Some(j) if j.build_id == target.build_id => j,
        Some(old) => {
            for f in &old.files {
                if let Ok(p) = file_path(&root, f) {
                    let _ = std::fs::remove_file(part_path(&p));
                }
            }
            let mut unsure = old.unsure;
            if old.committing {
                unsure.extend(old.files);
            }
            Journal { unsure, ..Default::default() }
        }
        None => Journal::default(),
    };
    journal.build_id = target.build_id.clone();
    journal.version = target.version.clone();

    let build: Vec<&FileEntry> = if journal.committing {
        target
            .files
            .iter()
            .filter(|f| journal.files.contains(&f.path))
            .collect()
    } else {
        // What is on disk can't be told from the manifest: an unfinished swap may have replaced these files, or
        // there is no readable manifest at all. Compare their content.
        let unsure: HashSet<&String> = journal.unsure.iter().collect();
        let mut look = Vec::new();
        for f in &target.files {
            let p = file_path(&root, &f.path)?;
            if (current.is_none() || unsure.contains(&f.path)) && p.is_file() {
                look.push((p, f.clone()));
            }
        }
        let by_content: HashMap<String, bool> = if look.is_empty() {
            HashMap::new()
        } else {
            let total = look.iter().map(|(_, f)| f.size).sum();
            with_progress(&opts, total, move |read, cancel| {
                look.into_iter().map(|(p, f)| (f.path.clone(), has_content(&p, &f, read, cancel))).collect()
            })
            .await?
        };

        let mut v = Vec::new();
        for f in &target.files {
            let same_as_current = current
                .as_ref()
                .and_then(|c| c.file(&f.path))
                .map(|cf| cf.size == f.size && cf.chunks == f.chunks)
                .unwrap_or(false);
            let same_as_current = by_content.get(&f.path).copied().unwrap_or(same_as_current);
            let on_disk = file_path(&root, &f.path)?
                .metadata()
                .map(|m| m.is_file() && m.len() == f.size)
                .unwrap_or(false);
            if opts.force_rebuild.contains(&f.path) || !same_as_current || !on_disk {
                v.push(f);
            }
        }
        journal.files = v.iter().map(|f| f.path.clone()).collect();
        // Drop journal entries for files that are no longer being rebuilt.
        let keep: HashSet<&String> = journal.files.iter().collect();
        journal.done.retain(|k, _| keep.contains(k));
        v
    };

    if !journal.committing && !journal.done.is_empty() {
        // Chunks noted as done only count if they are still there.
        let mut look = Vec::new();
        for f in &build {
            let part = part_path(&file_path(&root, &f.path)?);
            if !part.metadata().is_ok_and(|m| m.is_file() && m.len() == f.size) {
                journal.done.remove(&f.path);
            } else if !journal.flushed {
                if let Some(d) = journal.done.get(&f.path) {
                    look.push((part, (*f).clone(), d.clone()));
                }
            }
        }
        if !look.is_empty() {
            let total = look.iter().flat_map(|(_, f, d)| d.iter().filter_map(|i| f.chunks.get(*i as usize))).map(|c| c.size).sum();
            let good: HashMap<String, Vec<u32>> = with_progress(&opts, total, move |read, cancel| {
                let mut good = HashMap::new();
                for (part, f, mut done) in look {
                    done.retain(|i| {
                        let Some(c) = f.chunks.get(*i as usize) else { return false };
                        let ok = !cancel.is_cancelled()
                            && read_at(&part, c.offset, c.size).is_ok_and(|d| sha256_hex(&d) == c.hash);
                        read.fetch_add(c.size, Ordering::Relaxed);
                        ok
                    });
                    good.insert(f.path, done);
                }
                good
            })
            .await?;
            journal.done.extend(good);
        }
    }

    if !journal.committing {
        // Chunks the current install already has, by hash.
        let mut local = HashMap::new();
        if let Some(c) = &current {
            for f in &c.files {
                let p = file_path(&root, &f.path)?;
                if p.is_file() {
                    for ch in &f.chunks {
                        local
                            .entry(ch.hash.clone())
                            .or_insert((p.clone(), ch.offset, ch.size));
                    }
                }
            }
        }

        // Work list, in file/offset order so writes stay close to each file's
        // written region (avoids NTFS zero-filling far ahead of the data).
        let mut tasks = Vec::new();
        let mut total = 0u64;
        let mut done = 0u64;
        let mut to_download = 0u64;
        let mut new_space = 0u64;
        let mut parts = Vec::with_capacity(build.len());
        for (i, f) in build.iter().enumerate() {
            total += f.size;
            let fin = file_path(&root, &f.path)?;
            let part = part_path(&fin);
            // (a try that ran out of space can leave a staged file shorter than it has to be)
            new_space += f.size.saturating_sub(part.metadata().map(|m| m.len()).unwrap_or(0));
            let done_set: HashSet<u32> = journal
                .done
                .get(&f.path)
                .map(|v| v.iter().copied().collect())
                .unwrap_or_default();
            for (ci, ch) in f.chunks.iter().enumerate() {
                if done_set.contains(&(ci as u32)) {
                    done += ch.size;
                } else {
                    if !local.contains_key(&ch.hash) {
                        to_download += ch.size;
                    }
                    tasks.push(Task {
                        file: i,
                        index: ci as u32,
                        hash: ch.hash.clone(),
                        offset: ch.offset,
                        size: ch.size,
                    });
                }
            }
        }

        let available = available_space(&root)?;
        let needed = new_space + opts.space_margin;
        if needed > available {
            return Err(InstallError::InsufficientSpace { needed, available });
        }

        for f in &build {
            let fin = file_path(&root, &f.path)?;
            if let Some(dir) = fin.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let part = part_path(&fin);
            clear_readonly(&part);
            let file = patiently(|| {
                let file = std::fs::OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .read(true)
                    .write(true)
                    .open(&part)?;
                if file.metadata()?.len() != f.size {
                    file.set_len(f.size)?;
                }
                Ok(file)
            })
            .await
            .map_err(|e| disk_error(e, &f.path, &root, needed))?;
            parts.push(Arc::new(file));
        }

        prog.phase = Phase::Downloading;
        prog.total_bytes = total;
        prog.done_bytes = done;
        prog.download_bytes = to_download;
        report(&opts, prog.clone());
        journal.flushed = false;
        journal.save(&root).map_err(|e| disk_error(e, "pending.json", &root, opts.space_margin))?;

        let ctx = Arc::new(Ctx {
            http: opts.http.clone(),
            template: opts.chunk_url_template.clone(),
            parts,
            names: build.iter().map(|f| f.path.clone()).collect(),
            root: root.clone(),
            local,
            network: AtomicU64::new(0),
            reused: AtomicU64::new(0),
            patience: opts.patience,
            last_chunk: std::sync::Mutex::new(Instant::now()),
            retrying: AtomicU64::new(0),
        });

        let parallel = opts.parallel.clamp(1, 32);
        let mut stream = futures::stream::iter(tasks.into_iter().map(|t| ctx.clone().run(t)))
            .buffer_unordered(parallel);
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        let mut last_save = Instant::now();
        let paths: Vec<String> = build.iter().map(|f| f.path.clone()).collect();

        let stopped = loop {
            tokio::select! {
                _ = opts.cancel.cancelled() => break Some(InstallError::Cancelled),
                _ = tick.tick() => {
                    prog.network_bytes = ctx.network.load(Ordering::Relaxed);
                    prog.reused_bytes = ctx.reused.load(Ordering::Relaxed);
                    prog.waiting = ctx.retrying.load(Ordering::Relaxed) > 0
                        && ctx.last_chunk.lock().unwrap().elapsed() > Duration::from_secs(3);
                    report(&opts, prog.clone());
                }
                next = stream.next() => {
                    match next {
                        None => break None,
                        Some(Ok((file, index, size, _reused))) => {
                            journal.done.entry(paths[file].clone()).or_default().push(index);
                            prog.done_bytes += size;
                            if last_save.elapsed() > Duration::from_secs(2) {
                                // Only a note for a later resume: a file held or a full disk for a moment
                                // mustn't end the download over it. The next save comes in 2 s.
                                if let Err(e) = journal.save(&root) {
                                    log::warn!("could not note the progress of {}: {e}", root.display());
                                }
                                last_save = Instant::now();
                            }
                        }
                        Some(Err(e)) => break Some(e),
                    }
                }
            }
        };
        drop(stream);
        prog.waiting = false;
        if let Some(why) = stopped {
            // What `done` says is on the disk before it is noted as such, so the resume needn't read it all back.
            let c = ctx.clone();
            journal.flushed = tokio::task::spawn_blocking(move || c.parts.iter().all(|f| f.sync_all().is_ok()))
                .await
                .unwrap_or(false);
            if let Err(e) = journal.save(&root) {
                log::warn!("could not note the progress of {}: {e}", root.display());
            }
            return Err(why);
        }
        prog.network_bytes = ctx.network.load(Ordering::Relaxed);
        prog.reused_bytes = ctx.reused.load(Ordering::Relaxed);

        // Flush staged files and release handles before renaming.
        let ctx = Arc::try_unwrap(ctx)
            .map_err(|_| anyhow::anyhow!("internal: chunk tasks still running"))?;
        // (minutes on a slow disk: shown as finishing, not as a download standing at 100%)
        prog.phase = Phase::Committing;
        report(&opts, prog.clone());
        let parts = ctx.parts;
        tokio::task::spawn_blocking(move || parts.iter().try_for_each(|f| f.sync_all()))
            .await
            .map_err(anyhow::Error::from)?
            .map_err(|e| disk_error(e, "the game's files", &root, opts.space_margin))?;
        journal.committing = true;
        journal.flushed = true;
        journal.save(&root).map_err(|e| disk_error(e, "pending.json", &root, opts.space_margin))?;
    }

    // Commit.
    prog.phase = Phase::Committing;
    report(&opts, prog.clone());
    for f in &build {
        let fin = file_path(&root, &f.path)?;
        let part = part_path(&fin);
        if part.exists() {
            clear_readonly(&fin);
            patiently(|| std::fs::rename(&part, &fin)).await.map_err(|e| disk_error(e, &f.path, &root, f.size))?;
            continue;
        }
        // Swapped by an earlier try, or taken away by something else on this PC. Then the staging is not
        // complete any more: note that, so the next try fetches the file instead of failing here for ever.
        let there = {
            let (fin, f) = (fin.clone(), (*f).clone());
            with_progress(&opts, f.size, move |read, cancel| has_content(&fin, &f, read, cancel)).await?
        };
        if !there {
            journal.committing = false;
            journal.unsure = journal.files.clone();
            journal.done.remove(&f.path);
            journal.save(&root)?;
            return Err(InstallError::StagedFileGone(f.path.clone()));
        }
    }
    // Files the new build doesn't have: the old build's, and those an unfinished swap to another build put here.
    let keep: HashSet<&str> = target.files.iter().map(|f| f.path.as_str()).collect();
    let mut old: Vec<&String> = journal.unsure.iter().collect();
    if let Some(c) = &current {
        old.extend(c.files.iter().map(|f| &f.path));
    }
    old.retain(|p| !keep.contains(p.as_str()));
    for path in old {
        let p = file_path(&root, path)?;
        clear_readonly(&p);
        match patiently(|| std::fs::remove_file(&p)).await {
            Ok(()) => super::verify::prune_empty_dirs(&root, &p),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(disk_error(e, path, &root, 0)),
        }
    }
    // (Linux: the manifest has no file modes; the game's programs and libraries are made executable here)
    if let Err(e) = super::fix_exec_permissions(&root, target) {
        log::warn!("could not set execute permissions in {}: {e}", root.display());
    }
    write_atomic(
        &state_dir(&root).join("manifest.json"),
        &serde_json::to_vec_pretty(target_env).map_err(anyhow::Error::from)?,
    )
    .map_err(|e| disk_error(e, "manifest.json", &root, opts.space_margin))?;
    let _ = std::fs::remove_file(Journal::path(&root));

    prog.phase = Phase::Done;
    prog.done_bytes = prog.total_bytes;
    report(&opts, prog);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_errors_say_what_the_player_can_do() {
        let root = std::env::temp_dir();
        #[cfg(windows)]
        let (full, held) = (vec![39, 112], vec![5, 32, 33]);
        #[cfg(not(windows))]
        let (full, held) = (vec![28, 122], vec![13]);
        for c in full {
            let e = disk_error(std::io::Error::from_raw_os_error(c), "a.pak", &root, 7);
            assert!(matches!(e, InstallError::InsufficientSpace { needed: 7, .. }), "{c}: {e:?}");
        }
        for c in held {
            let e = disk_error(std::io::Error::from_raw_os_error(c), "a.pak", &root, 7);
            assert!(matches!(e, InstallError::FileInUse(ref p) if p == "a.pak"), "{c}: {e:?}");
        }
    }

    /// Paused by 0.2.22 or older: no `flushed` in the note, so its chunks are checked.
    #[test]
    fn an_older_launchers_note_is_read_and_checked() {
        let j: Journal = serde_json::from_str(
            r#"{"build_id":"b","version":"1","committing":false,"files":["a"],"done":{"a":[0]}}"#,
        )
        .unwrap();
        assert!(!j.flushed && j.unsure.is_empty());
    }
}
