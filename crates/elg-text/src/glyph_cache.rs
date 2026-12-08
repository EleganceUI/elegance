//! A disk cache of glyph fields, so a glyph made once is not made again by the next run.
//!
//! A cached field is used only if it was made with the same settings: the same font data, glyph,
//! kind of field, size and range. Anything unreadable counts as missing and is removed, and an
//! error writing never stops text from being drawn.

use crate::{FIELD_EM_PIXELS, FIELD_RANGE, FieldKind, GlyphField};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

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

/// FNV-1a over bytes: a hash that is the same on every machine and run.
pub fn stable_hash(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;

    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }

    hash
}

/// A directory of cached fields.
#[derive(Debug, Clone)]
pub struct GlyphCache {
    dir: PathBuf,
}

impl GlyphCache {
    /// A cache in `dir`, which is made when the first field is stored.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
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
        let path = self.dir.join(key.file_name());
        let bytes = fs::read(&path).ok()?;

        let field = Self::parse(key, &bytes);

        if field.is_none() {
            // Whatever it is, it is no use to anyone.
            let _ = fs::remove_file(&path);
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

        if width == 0 || height == 0 || stored != stable_hash(covered) {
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
        if fs::create_dir_all(&self.dir).is_err() {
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

        let target = self.dir.join(key.file_name());
        let unique = format!("{}.{:?}.tmp", key.file_name(), std::thread::current().id());
        let temporary = self.dir.join(unique);

        let written = fs::File::create(&temporary).and_then(|mut file| file.write_all(&bytes));

        if written.is_err() || fs::rename(&temporary, &target).is_err() {
            let _ = fs::remove_file(&temporary);

            return false;
        }

        true
    }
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
