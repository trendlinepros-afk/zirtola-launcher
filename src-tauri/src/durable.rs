//! Small files the launcher keeps (queued playtime, the last stats it showed) written so a crash, a power cut or a
//! second writer can never leave one empty or half there: the bytes go to `<file>.tmp`, are flushed to the disk and
//! renamed over the file in one step, then copied to `<file>.bak` (the last good one). Reading takes the file, or the
//! `.bak` when the file is missing, empty or doesn't parse; nothing here ever panics on what's on the disk.

use serde::de::DeserializeOwned;
use std::io::Write;
use std::path::{Path, PathBuf};

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

pub fn tmp_path(path: &Path) -> PathBuf {
    with_suffix(path, ".tmp")
}

pub fn bak_path(path: &Path) -> PathBuf {
    with_suffix(path, ".bak")
}

/// Write `bytes` to `path` whole or not at all; a copy of it stays as `<path>.bak`.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = tmp_path(path);
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    // (std::fs::rename replaces the target in one step on Windows: MoveFileExW with MOVEFILE_REPLACE_EXISTING)
    std::fs::rename(&tmp, path)?;
    // the file just written, known good, kept as the .bak for whatever damages `path` later (another program, a disk
    // error, an older launcher's plain write); a crash before this copy leaves the .bak one write older
    let _ = std::fs::copy(path, bak_path(path));
    Ok(())
}

/// Serialize `value` as JSON and write it with [`write_atomic`].
pub fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    write_atomic(path, &bytes)
}

fn parse<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.iter().all(|b| b.is_ascii_whitespace() || *b == 0) {
        return None; // empty, or the zeros a hard crash can leave
    }
    serde_json::from_slice(&bytes).ok()
}

/// The JSON in `path`, or in `<path>.bak` when `path` is missing, empty, zeroed or cut short. None when neither reads.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    parse(path).or_else(|| {
        let bak = bak_path(path);
        let v = parse(&bak);
        if v.is_some() {
            log::warn!("{} unreadable: using {}", path.display(), bak.display());
        }
        v
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("zl-durable-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_write_cut_short_reads_back_the_last_good_values() {
        let d = dir("cut");
        let p = d.join("stats-cache.json");
        write_json(&p, &serde_json::json!({"hours": 12.25})).unwrap();
        write_json(&p, &serde_json::json!({"hours": 12.5})).unwrap();
        // a crash in the middle of a later write that didn't go through write_atomic: half the bytes, then zeros
        std::fs::write(&p, b"{\"hours\": 13").unwrap();
        let v: serde_json::Value = read_json(&p).unwrap();
        assert_eq!(v["hours"], 12.5, "the .bak (the last good write) is read");
        std::fs::write(&p, [0u8; 64]).unwrap();
        assert!(read_json::<serde_json::Value>(&p).is_some());
        std::fs::write(&p, b"").unwrap();
        assert!(read_json::<serde_json::Value>(&p).is_some());
        // a .tmp left by a crash before the rename never replaces anything
        std::fs::write(tmp_path(&p), b"{\"hours\":").unwrap();
        write_json(&p, &serde_json::json!({"hours": 14})).unwrap();
        let v: serde_json::Value = read_json(&p).unwrap();
        assert_eq!(v["hours"], 14);
    }

    #[test]
    fn nothing_on_the_disk_is_none_not_a_panic() {
        let d = dir("none");
        assert!(read_json::<serde_json::Value>(&d.join("missing.json")).is_none());
        std::fs::write(d.join("bad.json"), b"not json").unwrap();
        std::fs::write(bak_path(&d.join("bad.json")), b"also not").unwrap();
        assert!(read_json::<serde_json::Value>(&d.join("bad.json")).is_none());
    }
}
