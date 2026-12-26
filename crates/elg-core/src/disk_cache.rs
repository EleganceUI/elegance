//! Shared on-disk cache primitives: deterministic FNV-1a hashing, symlink-safe bounded reads,
//! atomic temp-file writes, mtime touches, and LRU pruning.

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// Default age after which an orphaned `.tmp` file is treated as left behind by a crashed run.
pub const STALE_TMP_AGE: Duration = Duration::from_secs(3600);

static NEXT_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Deterministic 64-bit FNV-1a hash over `bytes`.
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;

    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }

    hash
}

/// Outcome of a symlink-safe, size-bounded read of a cache file.
#[derive(Debug)]
pub enum ReadOutcome {
    /// Regular file read completely within the byte limit.
    Ok(Vec<u8>),
    /// Missing file, symlink/non-regular file, or I/O error.
    Unusable,
    /// Regular file exceeded the byte limit.
    TooLarge,
}

/// Reads `path` only if it is a regular file (refusing symlinks) and does not exceed `max_bytes`.
pub fn read_bounded_regular(path: &Path, max_bytes: u64) -> ReadOutcome {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return ReadOutcome::Unusable;
    };

    if meta.file_type().is_symlink() || !meta.is_file() {
        return ReadOutcome::Unusable;
    }

    if meta.len() > max_bytes {
        return ReadOutcome::TooLarge;
    }

    let Ok(file) = fs::File::open(path) else {
        return ReadOutcome::Unusable;
    };

    let capacity = usize::try_from(meta.len()).unwrap_or(0);
    let mut bytes = Vec::with_capacity(capacity);
    let read_limit = max_bytes.saturating_add(1);

    if file.take(read_limit).read_to_end(&mut bytes).is_err() {
        return ReadOutcome::Unusable;
    }

    if bytes.len() as u64 > max_bytes {
        return ReadOutcome::TooLarge;
    }

    ReadOutcome::Ok(bytes)
}

/// Creates parent directories if needed, verifies `target` is not a symlink, writes `bytes` to a
/// unique `create_new` temporary sibling file, and returns its path. Cleans up on failure.
pub fn write_temp_file(target: &Path, bytes: &[u8]) -> Option<PathBuf> {
    if fs::symlink_metadata(target).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return None;
    }

    if let Some(parent) = target.parent()
        && fs::create_dir_all(parent).is_err()
    {
        return None;
    }

    let seq = NEXT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("entry");
    let temporary = target.with_file_name(format!("{file_name}.{pid}.{seq}.tmp"));

    let written = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .and_then(|mut file| file.write_all(bytes));

    if written.is_err() {
        let _ = fs::remove_file(&temporary);

        return None;
    }

    Some(temporary)
}

/// Atomically renames `temporary` into `target` (refusing symlink targets), removing `temporary`
/// if the rename fails.
pub fn rename_temp(temporary: &Path, target: &Path) -> bool {
    if fs::symlink_metadata(target).is_ok_and(|meta| meta.file_type().is_symlink())
        || fs::rename(temporary, target).is_err()
    {
        let _ = fs::remove_file(temporary);

        return false;
    }

    true
}

/// Atomically writes `bytes` to `target` via a unique sibling temp file and rename.
pub fn write_atomic(target: &Path, bytes: &[u8]) -> bool {
    let Some(temporary) = write_temp_file(target, bytes) else {
        return false;
    };

    rename_temp(&temporary, target)
}

/// Marks a regular (non-symlink) file as just used by updating its modification time.
pub fn touch_regular(path: &Path) -> Option<SystemTime> {
    let meta = fs::symlink_metadata(path).ok()?;

    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }

    let now = SystemTime::now();
    let file = fs::File::options().write(true).open(path).ok()?;
    file.set_modified(now).ok()?;

    Some(now)
}

/// Sweeps stale `.tmp` files in `dir` and, when regular files with extension `ext` exceed `limit`
/// bytes in total, evicts the least recently modified ones down to `target_bytes` (never removing
/// `keep`).
pub fn prune_lru(
    dir: &Path,
    ext: &str,
    limit: u64,
    target_bytes: u64,
    keep: Option<&Path>,
    stale_tmp_age: Duration,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut total: u64 = 0;

    for entry in entries.flatten() {
        let path = entry.path();
        let extension = path.extension().and_then(|e| e.to_str());

        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };

        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }

        let used = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);

        if extension == Some("tmp") {
            if used.elapsed().is_ok_and(|age| age > stale_tmp_age) {
                let _ = fs::remove_file(&path);
            }

            continue;
        }

        if extension != Some(ext) {
            continue;
        }

        let len = meta.len();
        total = total.saturating_add(len);
        files.push((used, len, path));
    }

    if total <= limit {
        return;
    }

    files.sort_by_key(|(used, _, _)| *used);

    for (_, size, path) in files {
        if total <= target_bytes {
            break;
        }

        if keep.is_some_and(|kept| path == kept) {
            continue;
        }

        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("elg-disk-cache-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn fnv1a_matches_standard_test_vectors() {
        assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_ne!(fnv1a_64(b"one"), fnv1a_64(b"two"));
    }

    #[test]
    fn write_atomic_read_bounded_and_prune_lru_work_together() {
        let dir = TempDir::new("basic");
        let a = dir.0.join("a.cache");
        let b = dir.0.join("b.cache");
        let c = dir.0.join("c.cache");

        assert!(write_atomic(&a, &[1; 100]));
        std::thread::sleep(Duration::from_millis(20));
        assert!(write_atomic(&b, &[2; 100]));
        std::thread::sleep(Duration::from_millis(20));

        // Reading + touching `a` promotes it over `b`.
        match read_bounded_regular(&a, 200) {
            ReadOutcome::Ok(bytes) => assert_eq!(bytes.len(), 100),
            other => panic!("expected Ok, got {other:?}"),
        }
        assert!(touch_regular(&a).is_some());
        assert!(matches!(
            read_bounded_regular(&a, 50),
            ReadOutcome::TooLarge
        ));

        std::thread::sleep(Duration::from_millis(20));
        assert!(write_atomic(&c, &[3; 100]));

        // Stale temp file is swept during prune.
        let stale = dir.0.join("orphan.tmp");
        assert!(write_atomic(&stale, b"stale"));

        prune_lru(&dir.0, "cache", 250, 250, Some(&c), Duration::ZERO);

        assert!(a.exists(), "touched file stays");
        assert!(c.exists(), "kept file stays");
        assert!(!b.exists(), "least recently used file evicted");
        assert!(!stale.exists(), "stale tmp file swept");
    }
}
