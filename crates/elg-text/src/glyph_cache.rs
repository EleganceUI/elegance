//! A disk cache of glyph fields, so a glyph made once is not made again by the next run.
//!
//! A cached field is used only if it was made with the same settings: the same font data, glyph,
//! kind of field, size and range. Anything unreadable counts as missing and is removed, and an
//! error writing never stops text from being drawn.
//!
//! Where there is no folder (a page), the cache is kept in memory instead (`GlyphCache::in_memory`), in the same
//! format: what a run made is packed into one blob that the page keeps in the browser's storage, and the next run
//! starts from it.

use crate::{FIELD_EM_PIXELS, FIELD_RANGE, FieldKind, GlyphField};
use elg_core::cache_folder::{self, Lookup, Os, Switch};
use std::collections::HashMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Changes when the generator's output changes, so old files are not matched.
const FORMAT_VERSION: u32 = 2;

const MAGIC: &[u8; 8] = b"ELGGLYPH";

/// Everything a cached field must have been made with to be used for a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheKey {
    /// A hash of the font's data and face index.
    pub font: u64,
    /// The glyph.
    pub glyph: u32,
    /// The kind of field.
    pub kind: FieldKind,
}

impl CacheKey {
    fn kind_byte(self) -> u8 {
        match self.kind {
            FieldKind::Multi => 0,
            FieldKind::Single => 1,
        }
    }

    /// The file this key lives in, below the cache directory.
    fn file_name(self) -> String {
        format!(
            "{:016x}-{}-{:x}.glyph",
            self.font,
            self.kind_byte(),
            self.glyph
        )
    }
}

/// Where the system keeps the glyph fields of its apps, if it has a cache folder.
fn default_folder(os: Os, lookup: Lookup) -> Option<PathBuf> {
    let root = cache_folder::user_cache_root(os, lookup)?;

    Some(match os {
        Os::Linux => root.join("elegance").join("glyphs"),
        Os::MacOs | Os::Windows => root.join("Elegance").join("GlyphCache"),
    })
}

/// FNV-1a over bytes: a hash that is the same on every machine and run.
pub fn stable_hash(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;

    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }

    hash
}

/// The variable that moves the cache, or ends it with `off` (or nothing).
const FOLDER_VARIABLE: &str = "ELG_GLYPH_CACHE";

/// What the fields of a cache in memory may come to (32 MiB): the fields made after are not kept.
const MEMORY_BYTES: usize = 32 * 1024 * 1024;

/// What the fields of a cache on disk may come to (128 MiB) before the oldest files are pruned.
const DISK_BYTES: u64 = 128 * 1024 * 1024;

/// How many disk stores between eviction sweeps so writes stay O(1) amortized.
const DISK_PRUNE_INTERVAL: u32 = 256;

const PACKED_MAGIC: &[u8; 8] = b"ELGGLYPK";

/// A directory of cached fields, or the same in memory.
#[derive(Debug, Clone)]
pub struct GlyphCache {
    dir: PathBuf,
    /// The files of a cache in memory, by name; shared by its clones.
    memory: Option<Arc<Mutex<Memory>>>,
    /// Counts disk writes to trigger periodic size pruning.
    writes: Arc<std::sync::atomic::AtomicU32>,
}

#[derive(Debug, Default)]
struct Memory {
    files: HashMap<String, Vec<u8>>,
    bytes: usize,
    /// A field was stored since the cache was last packed.
    changed: bool,
}

impl GlyphCache {
    /// A cache in `dir`, which is made when the first field is stored.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            memory: None,
            writes: Arc::new(std::sync::atomic::AtomicU32::new(0)),
        }
    }

    /// A cache in memory, which starts with the fields of `packed` (what [`pack`](Self::pack) gave a run before):
    /// for a page, which has no folder. A blob that is damaged or of another version starts it empty.
    pub fn in_memory(packed: Option<&[u8]>) -> Self {
        let memory = Memory {
            files: packed.and_then(unpack).unwrap_or_default(),
            ..Memory::default()
        };
        let bytes = memory
            .files
            .iter()
            .map(|(name, file)| name.len() + file.len())
            .sum();

        Self {
            dir: PathBuf::new(),
            memory: Some(Arc::new(Mutex::new(Memory { bytes, ..memory }))),
            writes: Arc::new(std::sync::atomic::AtomicU32::new(0)),
        }
    }

    /// The fields of a cache in memory as one blob, when one was stored since the last time: what
    /// [`in_memory`](Self::in_memory) starts the next run from. None for a cache in a folder.
    pub fn pack(&self) -> Option<Vec<u8>> {
        let mut memory = self.memory.as_ref()?.lock().ok()?;

        if !std::mem::take(&mut memory.changed) {
            return None;
        }

        let mut packed = PACKED_MAGIC.to_vec();

        packed.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        packed.extend_from_slice(&(memory.files.len() as u32).to_le_bytes());

        for (name, file) in &memory.files {
            packed.extend_from_slice(&(name.len() as u32).to_le_bytes());
            packed.extend_from_slice(name.as_bytes());
            packed.extend_from_slice(&(file.len() as u32).to_le_bytes());
            packed.extend_from_slice(file);
        }

        Some(packed)
    }

    /// The bytes of the file `name`, in the folder or in memory, capped to the maximum valid field file size.
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        match &self.memory {
            Some(memory) => memory.lock().ok()?.files.get(name).cloned(),
            None => {
                use std::io::Read;

                let path = self.dir.join(name);
                let max_bytes =
                    (crate::field::MAX_FIELD_SIDE as u64 * crate::field::MAX_FIELD_SIDE as u64 * 4)
                        + 128;
                let file = fs::File::open(path).ok()?;
                let mut bytes = Vec::new();
                let read = file.take(max_bytes + 1).read_to_end(&mut bytes).ok()?;

                if read as u64 > max_bytes {
                    return None;
                }

                Some(bytes)
            }
        }
    }

    fn remove(&self, name: &str) {
        match &self.memory {
            Some(memory) => {
                if let Ok(mut memory) = memory.lock()
                    && let Some(file) = memory.files.remove(name)
                {
                    memory.bytes = memory.bytes.saturating_sub(name.len() + file.len());
                    memory.changed = true;
                }
            }
            None => {
                let _ = fs::remove_file(self.dir.join(name));
            }
        }
    }

    /// The cache an app has on this system, which `ELG_GLYPH_CACHE` moves to a folder or turns off: none
    /// where the system has no cache folder (the web).
    pub fn from_environment() -> Option<Self> {
        Self::resolve(Os::current(), &|name| std::env::var(name).ok())
    }

    /// The cache for `os`, with what `lookup` says of the environment. It is the system's own for all apps:
    /// a field is made of a font and a glyph, and says which, so one app's fields serve another's.
    pub fn resolve(os: Os, lookup: Lookup) -> Option<Self> {
        match cache_folder::switch(FOLDER_VARIABLE, lookup) {
            Switch::Off => None,
            Switch::Folder(folder) => Some(Self::new(folder)),
            Switch::Unset => default_folder(os, lookup).map(Self::new),
        }
    }

    /// The cache's directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The header every file starts with: what the field was made with.
    fn header(key: CacheKey) -> Vec<u8> {
        let mut header = Vec::new();

        header.extend_from_slice(MAGIC);
        header.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        header.extend_from_slice(&key.font.to_le_bytes());
        header.extend_from_slice(&key.glyph.to_le_bytes());
        header.push(key.kind_byte());
        header.extend_from_slice(&FIELD_EM_PIXELS.to_le_bytes());
        header.extend_from_slice(&FIELD_RANGE.to_le_bytes());

        header
    }

    /// The field stored for `key`, or `None` when there is none, it was made with other settings,
    /// or the file is damaged (a damaged file is removed).
    pub fn load(&self, key: CacheKey) -> Option<GlyphField> {
        let name = key.file_name();
        let bytes = self.read(&name)?;

        let field = Self::parse(key, &bytes);

        if field.is_none() {
            // Whatever it is, it is no use to anyone.
            self.remove(&name);
        }

        field
    }

    fn parse(key: CacheKey, bytes: &[u8]) -> Option<GlyphField> {
        let header = Self::header(key);
        let body = bytes.strip_prefix(header.as_slice())?;

        let (numbers, rest) = body.split_at_checked(16)?;

        let width = u32::from_le_bytes(numbers[0..4].try_into().ok()?);
        let height = u32::from_le_bytes(numbers[4..8].try_into().ok()?);
        let left = f32::from_le_bytes(numbers[8..12].try_into().ok()?);
        let top = f32::from_le_bytes(numbers[12..16].try_into().ok()?);

        let size = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        let (pixels, checksum) = rest.split_at_checked(size)?;

        let stored = u64::from_le_bytes(checksum.try_into().ok()?);

        // The size and offsets are covered along with the pixels.
        let covered = &body[..16 + size];

        if width == 0
            || height == 0
            || width > crate::field::MAX_FIELD_SIDE
            || height > crate::field::MAX_FIELD_SIDE
            || !left.is_finite()
            || !top.is_finite()
            || stored != stable_hash(covered)
        {
            return None;
        }

        Some(GlyphField {
            width,
            height,
            rgba: pixels.to_vec(),
            left,
            top,
        })
    }

    /// Stores `field` for `key`. Written to a temporary file and renamed, so another run reading at
    /// the same time sees all of it or none. Failing is not an error: the field is just not kept.
    pub fn store(&self, key: CacheKey, field: &GlyphField) -> bool {
        if self.memory.is_none() && fs::create_dir_all(&self.dir).is_err() {
            return false;
        }

        let mut bytes = Self::header(key);
        let header_len = bytes.len();

        bytes.extend_from_slice(&field.width.to_le_bytes());
        bytes.extend_from_slice(&field.height.to_le_bytes());
        bytes.extend_from_slice(&field.left.to_le_bytes());
        bytes.extend_from_slice(&field.top.to_le_bytes());
        bytes.extend_from_slice(&field.rgba);

        let covered = &bytes[header_len..];
        let checksum = stable_hash(covered);

        bytes.extend_from_slice(&checksum.to_le_bytes());

        if let Some(memory) = &self.memory {
            return Self::keep(memory, key.file_name(), bytes);
        }

        let target = self.dir.join(key.file_name());
        // Another run may store the same field at the same moment, from a thread of the same number.
        let unique = format!(
            "{}.{}.{:?}.tmp",
            key.file_name(),
            std::process::id(),
            std::thread::current().id()
        );
        let temporary = self.dir.join(unique);

        let written = fs::File::create(&temporary).and_then(|mut file| file.write_all(&bytes));

        if written.is_err() || fs::rename(&temporary, &target).is_err() {
            let _ = fs::remove_file(&temporary);

            return false;
        }

        let count = self
            .writes
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if count.is_multiple_of(DISK_PRUNE_INTERVAL) {
            self.prune_disk();
        }

        true
    }

    /// Evicts oldest `.glyph` files when the on-disk directory exceeds [`DISK_BYTES`].
    fn prune_disk(&self) {
        let Ok(read_dir) = fs::read_dir(&self.dir) else {
            return;
        };
        let mut entries: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
        let mut total = 0_u64;
        for entry in read_dir.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("glyph") {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let len = meta.len();
            let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            total = total.saturating_add(len);
            entries.push((path, len, modified));
        }
        if total <= DISK_BYTES {
            return;
        }
        entries.sort_by_key(|(_, _, modified)| *modified);
        let target = DISK_BYTES * 3 / 4;
        for (path, len, _) in entries {
            if total <= target {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
            }
        }
    }
}

impl GlyphCache {
    /// Keeps `bytes` as the file `name` of a cache in memory, while there is room.
    fn keep(memory: &Mutex<Memory>, name: String, bytes: Vec<u8>) -> bool {
        let Ok(mut memory) = memory.lock() else {
            return false;
        };
        let before = memory
            .files
            .get(&name)
            .map_or(0, |old| name.len() + old.len());
        let added = name.len() + bytes.len();

        if memory.bytes.saturating_sub(before).saturating_add(added) > MEMORY_BYTES {
            return false;
        }

        memory.bytes = memory.bytes.saturating_sub(before) + added;
        memory.changed = true;
        memory.files.insert(name, bytes);

        true
    }
}

/// The files of a packed cache, or none for a blob that is damaged or of another version. Each file is checked as it
/// is loaded, as one of a folder is.
fn unpack(packed: &[u8]) -> Option<HashMap<String, Vec<u8>>> {
    let mut rest = packed.strip_prefix(PACKED_MAGIC.as_slice())?;
    let mut take = |length: usize| -> Option<&[u8]> {
        let (taken, after) = rest.split_at_checked(length)?;

        rest = after;

        Some(taken)
    };
    let mut number = || Some(u32::from_le_bytes(take(4)?.try_into().ok()?));

    if number()? != FORMAT_VERSION {
        return None;
    }

    let count = number()?;
    let mut files = HashMap::new();
    let mut bytes = 0_usize;

    for _ in 0..count {
        let name_len = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
        let name_bytes = take(name_len)?;
        let file_len = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
        let file_bytes = take(file_len)?;

        let entry_bytes = name_len.checked_add(file_len)?;
        let next_bytes = bytes.checked_add(entry_bytes)?;
        if next_bytes > MEMORY_BYTES {
            break;
        }

        let name = String::from_utf8(name_bytes.to_vec()).ok()?;
        let prev = files.insert(name, file_bytes.to_vec());
        if let Some(old) = prev {
            bytes = next_bytes.saturating_sub(name_len + old.len());
        } else {
            bytes = next_bytes;
        }
    }

    Some(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory that is removed when the test ends.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("elg-glyph-cache-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);

            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn lookup<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string())
        }
    }

    #[test]
    fn the_cache_is_in_the_systems_cache_folder_as_the_cpp_has_it() {
        let linux = lookup(&[("XDG_CACHE_HOME", "/cache")]);
        let home = lookup(&[("HOME", "/home/a")]);
        let mac = lookup(&[("HOME", "/Users/a")]);
        let windows = lookup(&[("LOCALAPPDATA", "/local")]);

        let dir = |cache: Option<GlyphCache>| cache.map(|cache| cache.dir().to_path_buf());

        assert_eq!(
            dir(GlyphCache::resolve(Os::Linux, &linux)),
            Some(PathBuf::from("/cache/elegance/glyphs"))
        );
        assert_eq!(
            dir(GlyphCache::resolve(Os::Linux, &home)),
            Some(PathBuf::from("/home/a/.cache/elegance/glyphs"))
        );
        assert_eq!(
            dir(GlyphCache::resolve(Os::MacOs, &mac)),
            Some(PathBuf::from("/Users/a/Library/Caches/Elegance/GlyphCache"))
        );
        assert_eq!(
            dir(GlyphCache::resolve(Os::Windows, &windows)),
            Some(PathBuf::from("/local/Elegance/GlyphCache"))
        );
    }

    #[test]
    fn the_variable_moves_the_cache_or_ends_it_and_a_system_with_no_cache_folder_has_none() {
        let moved = lookup(&[("ELG_GLYPH_CACHE", "/elsewhere"), ("HOME", "/home/a")]);
        let off = lookup(&[("ELG_GLYPH_CACHE", "off"), ("HOME", "/home/a")]);
        let empty = lookup(&[("ELG_GLYPH_CACHE", ""), ("HOME", "/home/a")]);
        let nowhere = lookup(&[]);

        assert_eq!(
            GlyphCache::resolve(Os::Linux, &moved).map(|cache| cache.dir().to_path_buf()),
            Some(PathBuf::from("/elsewhere"))
        );
        assert!(GlyphCache::resolve(Os::Linux, &off).is_none());
        assert!(GlyphCache::resolve(Os::Linux, &empty).is_none());
        assert!(GlyphCache::resolve(Os::Linux, &nowhere).is_none());
    }

    fn field() -> GlyphField {
        GlyphField {
            width: 3,
            height: 2,
            rgba: (0..24).collect(),
            left: -0.5,
            top: 0.75,
        }
    }

    fn key() -> CacheKey {
        CacheKey {
            font: 0xabcdef,
            glyph: 42,
            kind: FieldKind::Multi,
        }
    }

    #[test]
    fn a_cache_in_memory_starts_the_next_run_from_what_it_packed() {
        let first = GlyphCache::in_memory(None);

        assert!(first.pack().is_none(), "nothing was stored");
        assert!(first.store(key(), &field()));

        let packed = first.pack().expect("a field was stored");

        assert!(first.pack().is_none(), "nothing was stored since");

        let second = GlyphCache::in_memory(Some(&packed));

        assert_eq!(second.load(key()), Some(field()));
        assert!(second.pack().is_none(), "what it started with is not new");
    }

    #[test]
    fn a_damaged_blob_or_field_in_memory_counts_as_missing() {
        let first = GlyphCache::in_memory(None);

        first.store(key(), &field());

        let mut packed = first.pack().unwrap();

        assert!(
            GlyphCache::in_memory(Some(&packed[..20]))
                .load(key())
                .is_none()
        );

        // The last byte is of the field's checksum.
        let last = packed.len() - 1;

        packed[last] ^= 0xff;

        let damaged = GlyphCache::in_memory(Some(&packed));

        assert!(damaged.load(key()).is_none());
        assert!(
            damaged
                .memory
                .as_ref()
                .unwrap()
                .lock()
                .unwrap()
                .files
                .is_empty(),
            "it was removed"
        );
    }

    #[test]
    fn a_stored_field_comes_back_exactly() {
        let dir = TempDir::new("roundtrip");
        let cache = GlyphCache::new(&dir.0);

        assert!(
            cache.load(key()).is_none(),
            "nothing yet, and no directory either"
        );
        assert!(cache.store(key(), &field()));
        assert_eq!(cache.load(key()), Some(field()));
    }

    #[test]
    fn a_field_made_with_other_settings_is_not_used() {
        let dir = TempDir::new("settings");
        let cache = GlyphCache::new(&dir.0);

        cache.store(key(), &field());

        for other in [
            CacheKey { font: 1, ..key() },
            CacheKey { glyph: 43, ..key() },
            CacheKey {
                kind: FieldKind::Single,
                ..key()
            },
        ] {
            assert!(cache.load(other).is_none(), "{other:?}");
        }

        assert!(
            cache.load(key()).is_some(),
            "and the right one is untouched"
        );
    }

    #[test]
    fn a_file_from_a_run_with_another_size_or_range_does_not_match() {
        let dir = TempDir::new("size");
        let cache = GlyphCache::new(&dir.0);

        cache.store(key(), &field());

        // Change the size in the header, as a build with another em size would have written.
        let path = dir.0.join(key().file_name());
        let mut bytes = fs::read(&path).unwrap();
        let size_at = MAGIC.len() + 4 + 8 + 4 + 1;

        bytes[size_at..size_at + 4].copy_from_slice(&64.0_f32.to_le_bytes());
        fs::write(&path, &bytes).unwrap();

        assert!(cache.load(key()).is_none());
        assert!(!path.exists(), "an unusable file is removed");
    }

    #[test]
    fn damaged_files_count_as_missing_and_are_removed() {
        let dir = TempDir::new("damaged");
        let cache = GlyphCache::new(&dir.0);

        for damage in [
            |bytes: &mut Vec<u8>| bytes.truncate(10),
            |bytes: &mut Vec<u8>| bytes.truncate(bytes.len() - 3),
            |bytes: &mut Vec<u8>| {
                let middle = bytes.len() - 20;

                bytes[middle] ^= 0xff;
            },
            |bytes: &mut Vec<u8>| bytes.clear(),
        ] {
            cache.store(key(), &field());

            let path = dir.0.join(key().file_name());
            let mut bytes = fs::read(&path).unwrap();

            damage(&mut bytes);
            fs::write(&path, &bytes).unwrap();

            assert!(cache.load(key()).is_none());
            assert!(!path.exists());
        }
    }

    #[test]
    fn a_cache_that_cannot_be_written_is_not_an_error() {
        // A directory path that is a file cannot be created.
        let dir = TempDir::new("unwritable");

        fs::write(&dir.0, b"a file where the directory should be").unwrap();

        let cache = GlyphCache::new(dir.0.join("inside"));

        assert!(!cache.store(key(), &field()));
        assert!(cache.load(key()).is_none());

        let _ = fs::remove_file(&dir.0);
    }

    #[test]
    fn the_hash_is_stable_and_tells_font_data_apart() {
        assert_eq!(stable_hash(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(stable_hash(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_ne!(stable_hash(b"font one"), stable_hash(b"font two"));
    }
}
