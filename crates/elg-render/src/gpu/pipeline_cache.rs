//! A disk cache for compiled pipelines, so a second run does not compile them again.
//!
//! The data inside is the driver's own and opaque. What this module adds around it is trust: a
//! file is used only if it was made for the same adapter, driver, wgpu and Elegance, and only if
//! its checksum holds. Anything else counts as missing and is removed. Files are written whole
//! to a temporary name and renamed, so a second run never reads half of one, and the directory
//! is kept under a size limit by removing the least recently used.

use elg_text::stable_hash;
use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

/// The default most the cache directory may hold: 32 MiB.
pub const DEFAULT_CAP: u64 = 32 << 20;

/// Hard upper bound on any single cache file read from disk (64 MiB).
const MAX_FILE_BYTES: u64 = 64 << 20;

static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

const MAGIC: &[u8; 8] = b"ELGPLCCH";

/// What a cache file was made for. Two runs share files only when all of it is equal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheIdentity {
    pub adapter: String,
    pub vendor: u32,
    pub device: u32,
    pub driver: String,
    pub driver_info: String,
    pub backend: String,
}

impl CacheIdentity {
    /// The identity of the adapter described by `info`, with this build's wgpu and Elegance
    /// versions folded in.
    pub fn of(info: &wgpu::AdapterInfo) -> Self {
        Self {
            adapter: info.name.clone(),
            vendor: info.vendor,
            device: info.device,
            driver: info.driver.clone(),
            driver_info: info.driver_info.clone(),
            backend: format!("{:?}", info.backend),
        }
    }

    /// A string that differs whenever any part of the identity does.
    fn text(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|wgpu {}|elegance {}",
            self.adapter,
            self.vendor,
            self.device,
            self.driver,
            self.driver_info,
            self.backend,
            WGPU_VERSION,
            env!("CARGO_PKG_VERSION"),
        )
    }
}

/// The wgpu version this is built against.
const WGPU_VERSION: &str = "31.0.1";

/// A directory of cache files, one per adapter identity.
#[derive(Debug, Clone)]
pub struct PipelineCacheStore {
    dir: PathBuf,
    identity: String,
    cap: u64,
}

impl PipelineCacheStore {
    /// A store in `dir` for `identity`, keeping the directory under `cap` bytes.
    pub fn new(dir: impl Into<PathBuf>, identity: &CacheIdentity, cap: u64) -> Self {
        Self {
            dir: dir.into(),
            identity: identity.text(),
            cap,
        }
    }

    /// A store in the same directory with the same limit, for another identity.
    pub fn for_identity(&self, identity: &CacheIdentity) -> Self {
        Self::new(self.dir.clone(), identity, self.cap)
    }

    /// The file this identity's data lives in.
    pub fn path(&self) -> PathBuf {
        let name = format!("{:016x}.pipelines", stable_hash(self.identity.as_bytes()));

        self.dir.join(name)
    }

    fn header(&self) -> Vec<u8> {
        let mut header = Vec::new();

        header.extend_from_slice(MAGIC);
        header.extend_from_slice(&stable_hash(self.identity.as_bytes()).to_le_bytes());

        header
    }

    /// The stored data, or `None` when there is none, it is for something else, or it is
    /// damaged (a file that cannot be used is removed). Reading counts as using the file, which
    /// keeps it from being the next one removed.
    pub fn load(&self) -> Option<Vec<u8>> {
        let path = self.path();
        let meta = fs::symlink_metadata(&path).ok()?;

        // Refuse symlinks and non-regular files to prevent following untrusted links.
        if meta.file_type().is_symlink() || !meta.is_file() {
            return None;
        }

        let max_bytes = self.cap.clamp(1 << 20, MAX_FILE_BYTES);
        if meta.len() > max_bytes {
            let _ = fs::remove_file(&path);
            return None;
        }

        let file = fs::File::open(&path).ok()?;
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        if file.take(max_bytes + 1).read_to_end(&mut bytes).is_err()
            || bytes.len() as u64 > max_bytes
        {
            let _ = fs::remove_file(&path);
            return None;
        }

        let data = self.parse(&bytes);

        match &data {
            Some(_) => touch(&path),
            None => {
                let _ = fs::remove_file(&path);
            }
        }

        data
    }

    fn parse(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        let rest = bytes.strip_prefix(self.header().as_slice())?;
        let (data, checksum) = rest.split_at_checked(rest.len().checked_sub(8)?)?;

        let stored = u64::from_le_bytes(checksum.try_into().ok()?);

        (!data.is_empty() && stored == self.data_checksum(data)).then(|| data.to_vec())
    }

    fn data_checksum(&self, data: &[u8]) -> u64 {
        // Key the data checksum with the full identity string to prevent cross-adapter collisions.
        let mut combined = Vec::with_capacity(self.identity.len() + 1 + data.len());
        combined.extend_from_slice(self.identity.as_bytes());
        combined.push(0);
        combined.extend_from_slice(data);
        stable_hash(&combined)
    }

    /// Stores `data`, then removes the least recently used other files while the directory is over
    /// its limit. Returns whether it was stored; failing is not an error, the data is just not kept.
    pub fn store(&self, data: &[u8]) -> bool {
        if data.is_empty() || fs::create_dir_all(&self.dir).is_err() {
            return false;
        }

        let mut bytes = self.header();

        bytes.extend_from_slice(data);
        bytes.extend_from_slice(&self.data_checksum(data).to_le_bytes());

        let target = self.path();
        if fs::symlink_metadata(&target).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return false;
        }

        let seq = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
        let temporary = target.with_extension(format!("{}.{seq}.tmp", std::process::id()));

        let written = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .and_then(|mut file| file.write_all(&bytes));

        if written.is_err() || fs::rename(&temporary, &target).is_err() {
            let _ = fs::remove_file(&temporary);

            return false;
        }

        self.prune(&target);

        true
    }

    /// Removes the least recently used cache files, but never `keep`, until the directory holds at
    /// most `cap` bytes.
    fn prune(&self, keep: &Path) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };

        let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();

        for entry in entries.flatten() {
            let path = entry.path();
            let extension = path.extension().and_then(|e| e.to_str());

            let Ok(meta) = entry.metadata() else { continue };
            let used = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);

            // A temporary file left by a run that stopped while writing.
            if extension == Some("tmp") && is_stale(used) {
                let _ = fs::remove_file(&path);

                continue;
            }

            if extension != Some("pipelines") {
                continue;
            }

            files.push((used, meta.len(), path));
        }

        let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();

        files.sort_by_key(|(used, _, _)| *used);

        for (_, size, path) in files {
            if total <= self.cap {
                break;
            }

            if path == keep {
                continue;
            }

            if fs::remove_file(&path).is_ok() {
                total -= size;
            }
        }
    }
}

/// How long a temporary file may sit before it counts as left behind by a run that stopped.
const STALE_AFTER: std::time::Duration = std::time::Duration::from_secs(3600);

fn is_stale(modified: SystemTime) -> bool {
    modified.elapsed().is_ok_and(|age| age > STALE_AFTER)
}

/// Marks a regular file as just used, by rewriting its modification time.
fn touch(path: &Path) {
    if fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return;
    }

    if let Ok(file) = fs::File::options().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("elg-pipelines-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);

            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn identity(driver: &str) -> CacheIdentity {
        CacheIdentity {
            adapter: "Test GPU".into(),
            vendor: 1,
            device: 2,
            driver: driver.into(),
            driver_info: "1.0".into(),
            backend: "Vulkan".into(),
        }
    }

    fn store(dir: &TempDir, driver: &str, cap: u64) -> PipelineCacheStore {
        PipelineCacheStore::new(&dir.0, &identity(driver), cap)
    }

    #[test]
    fn stored_data_comes_back_and_a_new_directory_is_made() {
        let dir = TempDir::new("roundtrip");
        let cache = store(&dir, "a", DEFAULT_CAP);

        assert!(cache.load().is_none());
        assert!(cache.store(b"compiled pipelines"));
        assert_eq!(cache.load().as_deref(), Some(&b"compiled pipelines"[..]));
    }

    #[test]
    fn data_made_for_another_adapter_driver_or_version_is_not_used() {
        let dir = TempDir::new("identity");

        store(&dir, "driver 1", DEFAULT_CAP).store(b"data");

        assert!(store(&dir, "driver 2", DEFAULT_CAP).load().is_none());
        assert!(store(&dir, "driver 1", DEFAULT_CAP).load().is_some());

        // Even under the same file name, a header for another identity is refused.
        let one = store(&dir, "driver 1", DEFAULT_CAP);
        let two = store(&dir, "driver 2", DEFAULT_CAP);

        fs::copy(one.path(), two.path()).unwrap();

        assert!(two.load().is_none());
        assert!(!two.path().exists(), "and the unusable file is removed");
    }

    #[test]
    fn damaged_files_count_as_missing_and_are_removed() {
        let dir = TempDir::new("damaged");
        let cache = store(&dir, "a", DEFAULT_CAP);

        for damage in [
            |bytes: &mut Vec<u8>| bytes.truncate(5),
            |bytes: &mut Vec<u8>| bytes.truncate(bytes.len() - 1),
            |bytes: &mut Vec<u8>| {
                let middle = bytes.len() - 12;

                bytes[middle] ^= 0xff;
            },
            |bytes: &mut Vec<u8>| bytes.clear(),
        ] {
            cache.store(b"some compiled data here");

            let mut bytes = fs::read(cache.path()).unwrap();

            damage(&mut bytes);
            fs::write(cache.path(), &bytes).unwrap();

            assert!(cache.load().is_none());
            assert!(!cache.path().exists());
        }
    }

    #[test]
    fn a_directory_over_its_limit_loses_its_least_recently_used_files() {
        let dir = TempDir::new("prune");
        let size = 100;

        let old = store(&dir, "old", 250);
        let middle = store(&dir, "middle", 250);
        let newest = store(&dir, "newest", 250);

        old.store(&[1; 100]);
        std::thread::sleep(Duration::from_millis(20));
        middle.store(&[2; 100]);
        std::thread::sleep(Duration::from_millis(20));

        // Using the oldest file makes it the most recently used.
        assert!(old.load().is_some());
        std::thread::sleep(Duration::from_millis(20));

        // Three files of 100 bytes plus headers are over 250: the middle one, now the least
        // recently used, goes.
        newest.store(&[3; 100]);

        assert!(old.load().is_some());
        assert!(newest.load().is_some());
        assert!(
            middle.load().is_none(),
            "removed to make room ({size} bytes each)"
        );
    }

    #[test]
    fn the_file_just_written_is_never_the_one_removed() {
        let dir = TempDir::new("keep");
        let cache = store(&dir, "big", 10);

        assert!(cache.store(&[7; 500]));
        assert!(
            cache.load().is_some(),
            "larger than the limit by itself, but kept"
        );
    }

    #[test]
    fn a_cache_that_cannot_be_written_is_not_an_error() {
        let dir = TempDir::new("unwritable");

        fs::write(&dir.0, b"a file where the directory should be").unwrap();

        let cache = PipelineCacheStore::new(dir.0.join("inside"), &identity("a"), DEFAULT_CAP);

        assert!(!cache.store(b"data"));
        assert!(cache.load().is_none());
        assert!(!cache.store(b""), "nothing to keep");

        let _ = fs::remove_file(&dir.0);
    }
}
