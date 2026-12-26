//! A disk cache for compiled pipelines, so a second run does not compile them again.
//!
//! The data inside is the driver's own and opaque. What this module adds around it is trust: a
//! file is used only if it was made for the same adapter, driver, wgpu and Elegance, and only if
//! its checksum holds. Anything else counts as missing and is removed. Files are written whole
//! to a temporary name and renamed, so a second run never reads half of one, and the directory
//! is kept under a size limit by removing the least recently used.

use elg_core::disk_cache::{self, ReadOutcome, STALE_TMP_AGE, fnv1a_64};
use std::fs;
use std::path::PathBuf;

/// The default most the cache directory may hold: 32 MiB.
pub const DEFAULT_CAP: u64 = 32 << 20;

/// Hard upper bound on any single cache file read from disk (64 MiB).
const MAX_FILE_BYTES: u64 = 64 << 20;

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
        let name = format!("{:016x}.pipelines", fnv1a_64(self.identity.as_bytes()));

        self.dir.join(name)
    }

    fn header(&self) -> Vec<u8> {
        let mut header = Vec::new();

        header.extend_from_slice(MAGIC);
        header.extend_from_slice(&fnv1a_64(self.identity.as_bytes()).to_le_bytes());

        header
    }

    /// The stored data, or `None` when there is none, it is for something else, or it is
    /// damaged (a file that cannot be used is removed). Reading counts as using the file, which
    /// keeps it from being the next one removed.
    pub fn load(&self) -> Option<Vec<u8>> {
        let path = self.path();
        let max_bytes = self.cap.clamp(1 << 20, MAX_FILE_BYTES);
        let bytes = match disk_cache::read_bounded_regular(&path, max_bytes) {
            ReadOutcome::Ok(bytes) => bytes,
            ReadOutcome::TooLarge => {
                let _ = fs::remove_file(&path);
                return None;
            }
            ReadOutcome::Unusable => return None,
        };

        let data = self.parse(&bytes);

        match &data {
            Some(_) => {
                let _ = disk_cache::touch_regular(&path);
            }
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
        fnv1a_64(&combined)
    }

    /// Stores `data`, then removes the least recently used other files while the directory is over
    /// its limit. Returns whether it was stored; failing is not an error, the data is just not kept.
    pub fn store(&self, data: &[u8]) -> bool {
        if data.is_empty() {
            return false;
        }

        let mut bytes = self.header();

        bytes.extend_from_slice(data);
        bytes.extend_from_slice(&self.data_checksum(data).to_le_bytes());

        let target = self.path();

        if !disk_cache::write_atomic(&target, &bytes) {
            return false;
        }

        disk_cache::prune_lru(
            &self.dir,
            "pipelines",
            self.cap,
            self.cap,
            Some(&target),
            STALE_TMP_AGE,
        );

        true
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
