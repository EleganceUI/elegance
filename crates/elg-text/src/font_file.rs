//! Reading a font file. Most are read whole. A face of pictures that is larger than a budget, as a font of colour
//! emoji that has each picture at several sizes (Apple Color Emoji is 183 MB, in nine strikes of `sbix`), is read
//! with its tables but one strike: the largest that fits the budget. It draws the same glyphs from pictures of a
//! smaller size, which the atlas scales as it scales any picture.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// What a face read from a file may come to (32 MiB) before only some of its pictures are read.
pub(crate) const FONT_BUDGET: u64 = 32 * 1024 * 1024;

/// Hard upper bound on reading any single non-`sbix` font file into memory (128 MiB).
const MAX_FONT_FILE: u64 = 128 * 1024 * 1024;

/// The most tables a face is read with, and the most faces a collection is taken to have.
const MOST_TABLES: u16 = 128;
const MOST_FACES: u32 = 1024;

const SBIX: [u8; 4] = *b"sbix";
const MAXP: [u8; 4] = *b"maxp";

/// A table of a face: its tag, and where it is in the file.
#[derive(Clone, Copy)]
struct Table {
    tag: [u8; 4],
    offset: u64,
    length: u64,
}

fn read_whole_bounded(file: &mut File, limit: u64) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(invalid("a font file is larger than the read limit"));
    }
    Ok(bytes)
}

/// The bytes of the face `index` of the font at `path`: the file, or for a face of pictures larger than `budget`, a
/// collection whose face `index` is that face with one strike of pictures.
pub(crate) fn read_font_file(path: &Path, index: u32, budget: u64) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let max_read = MAX_FONT_FILE.max(budget.min(MAX_FONT_FILE));

    if size <= budget {
        return read_whole_bounded(&mut file, max_read);
    }

    // What cannot be made smaller is read as it is up to the hard limit, and is the font's to fail on.
    match smaller_face(&mut file, size, index, budget)? {
        Some(bytes) => Ok(bytes),
        None => read_whole_bounded(&mut file, max_read),
    }
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

fn read_at(file: &mut File, offset: u64, length: u64, size: u64) -> io::Result<Vec<u8>> {
    let end = offset
        .checked_add(length)
        .ok_or_else(|| invalid("a table past the end"))?;

    if end > size {
        return Err(invalid("a table past the end of the file"));
    }

    let mut bytes = vec![0; usize::try_from(length).map_err(|_| invalid("a table too large"))?];

    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(&mut bytes)?;

    Ok(bytes)
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// The face `index` with one strike, or `None` for one that has no `sbix` to make smaller.
fn smaller_face(
    file: &mut File,
    size: u64,
    index: u32,
    budget: u64,
) -> io::Result<Option<Vec<u8>>> {
    let (version, raw_tables) = directory(file, size, index)?;
    // Deduplicate tags so crafted files cannot alias the same table offset 128x into RAM.
    let mut tables: Vec<Table> = Vec::with_capacity(raw_tables.len());
    for table in raw_tables {
        if !tables.iter().any(|seen| seen.tag == table.tag) {
            tables.push(table);
        }
    }
    let Some(sbix) = tables.iter().find(|table| table.tag == SBIX).copied() else {
        return Ok(None);
    };
    let mut rest = 0_u64;
    let table_cap = MAX_FONT_FILE.max(budget.min(MAX_FONT_FILE));
    for table in tables.iter().filter(|table| table.tag != SBIX) {
        rest = rest
            .checked_add(table.length)
            .ok_or_else(|| invalid("tables exceed size limit"))?;
        if rest > table_cap {
            return Err(invalid("non-sbix tables exceed font read limit"));
        }
    }
    let maxp = tables
        .iter()
        .find(|table| table.tag == MAXP)
        .ok_or_else(|| invalid("no maxp"))?;
    let glyphs = u16_at(&read_at(file, maxp.offset, 6.min(maxp.length), size)?, 4)
        .ok_or_else(|| invalid("a short maxp"))?;
    let mut strike = Some(one_strike(
        file,
        size,
        sbix,
        glyphs,
        budget.saturating_sub(rest),
    )?);
    let mut read = Vec::with_capacity(tables.len());

    for table in &tables {
        let bytes = if table.tag == SBIX {
            strike
                .take()
                .ok_or_else(|| invalid("duplicate sbix table"))?
        } else {
            read_at(file, table.offset, table.length, size)?
        };

        read.push((table.tag, bytes));
    }

    Ok(Some(collection(version, &read, index)?))
}

/// The version of the face `index` and its tables, of a font file or a collection of them.
fn directory(file: &mut File, size: u64, index: u32) -> io::Result<(u32, Vec<Table>)> {
    let head = read_at(file, 0, 12.min(size), size)?;
    let start = if head.get(..4) == Some(b"ttcf") {
        let faces = u32_at(&head, 8).ok_or_else(|| invalid("a short collection"))?;

        if index >= faces.min(MOST_FACES) {
            return Err(invalid("the collection has no such face"));
        }

        let offset = read_at(file, 12 + 4 * u64::from(index), 4, size)?;

        u64::from(u32_at(&offset, 0).unwrap_or(0))
    } else if index == 0 {
        0
    } else {
        return Err(invalid("a font file has one face"));
    };
    let header = read_at(file, start, 12, size)?;
    let version = u32_at(&header, 0).unwrap_or(0);
    let count = u16_at(&header, 4).unwrap_or(0).min(MOST_TABLES);
    let records = read_at(file, start + 12, 16 * u64::from(count), size)?;
    let tables = records
        .chunks_exact(16)
        .filter_map(|record| {
            Some(Table {
                tag: record.get(..4)?.try_into().ok()?,
                offset: u64::from(u32_at(record, 8)?),
                length: u64::from(u32_at(record, 12)?),
            })
        })
        .collect();

    Ok((version, tables))
}

/// The `sbix` table with only its largest strike whose pictures fit `room`, or its smallest where none fits.
fn one_strike(
    file: &mut File,
    size: u64,
    sbix: Table,
    glyphs: u16,
    room: u64,
) -> io::Result<Vec<u8>> {
    let header = read_at(file, sbix.offset, 8.min(sbix.length), size)?;
    let strikes = u32_at(&header, 4)
        .ok_or_else(|| invalid("a short sbix"))?
        .min(64);
    let offsets = read_at(file, sbix.offset + 8, 4 * u64::from(strikes), size)?;
    let mut found = Vec::new();

    // Each strike: its size to the em, and where its pictures are.
    for at in offsets.chunks_exact(4).filter_map(|at| u32_at(at, 0)) {
        let start = sbix.offset + u64::from(at);
        let head = read_at(file, start, 4 + 4 * (u64::from(glyphs) + 1), size)?;
        let ppem = u16_at(&head, 0).unwrap_or(0);
        let places: Vec<u32> = head[4..]
            .chunks_exact(4)
            .filter_map(|at| u32_at(at, 0))
            .collect();
        let (first, last) = (places[0], places[places.len() - 1]);

        if last < first || places.windows(2).any(|pair| pair[1] < pair[0]) {
            continue;
        }

        found.push((ppem, start, head, u64::from(last - first)));
    }

    let chosen = found
        .iter()
        .filter(|strike| strike.3 <= room)
        .max_by_key(|strike| strike.0)
        .or_else(|| found.iter().min_by_key(|strike| strike.3))
        .ok_or_else(|| invalid("no strike can be read"))?;
    let (ppem, start, head, length) = chosen;
    let places: Vec<u32> = head[4..]
        .chunks_exact(4)
        .filter_map(|at| u32_at(at, 0))
        .collect();
    let pictures = read_at(file, start + u64::from(places[0]), *length, size)?;

    // The table: its header, one strike at 12, and the places of the pictures from the strike's start.
    let first_picture = u32::try_from(places.len())
        .ok()
        .and_then(|n| n.checked_mul(4))
        .and_then(|n| n.checked_add(4))
        .ok_or_else(|| invalid("sbix glyph table too large"))?;
    let mut table = Vec::with_capacity(12 + first_picture as usize + pictures.len());

    table.extend_from_slice(&header[..4]);
    table.extend_from_slice(&1_u32.to_be_bytes());
    table.extend_from_slice(&12_u32.to_be_bytes());
    table.extend_from_slice(&ppem.to_be_bytes());
    table.extend_from_slice(&head[2..4]);

    for &place in &places {
        let rel = place
            .checked_sub(places[0])
            .and_then(|delta| first_picture.checked_add(delta))
            .ok_or_else(|| invalid("sbix picture offset overflow"))?;
        table.extend_from_slice(&rel.to_be_bytes());
    }

    table.extend_from_slice(&pictures);

    Ok(table)
}

/// A collection of `index + 1` faces that are all one, which has `tables`: so that the face is found by the index it
/// had in its file.
fn collection(version: u32, tables: &[([u8; 4], Vec<u8>)], index: u32) -> io::Result<Vec<u8>> {
    let faces = index
        .checked_add(1)
        .ok_or_else(|| invalid("collection face index overflow"))?;
    let directory = 12usize
        .checked_add(
            (faces as usize)
                .checked_mul(4)
                .ok_or_else(|| invalid("directory overflow"))?,
        )
        .ok_or_else(|| invalid("directory overflow"))?;
    let mut offset = directory
        .checked_add(12)
        .and_then(|o| o.checked_add(tables.len().checked_mul(16)?))
        .ok_or_else(|| invalid("table directory overflow"))?;
    let mut bytes = Vec::new();

    bytes.extend_from_slice(b"ttcf");
    bytes.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
    bytes.extend_from_slice(&faces.to_be_bytes());

    let directory_u32 =
        u32::try_from(directory).map_err(|_| invalid("directory offset overflow"))?;
    for _ in 0..faces {
        bytes.extend_from_slice(&directory_u32.to_be_bytes());
    }

    // The header of the face, with the numbers that help a binary search of its records.
    let count = u16::try_from(tables.len()).map_err(|_| invalid("too many tables"))?;
    let power = if count == 0 {
        0
    } else {
        15 - count.leading_zeros() as u16
    };
    let range = (1_u16 << power) * 16;

    bytes.extend_from_slice(&version.to_be_bytes());
    bytes.extend_from_slice(&count.to_be_bytes());
    bytes.extend_from_slice(&range.to_be_bytes());
    bytes.extend_from_slice(&power.to_be_bytes());
    bytes.extend_from_slice(&(count * 16).saturating_sub(range).to_be_bytes());

    let mut sorted: Vec<&([u8; 4], Vec<u8>)> = tables.iter().collect();

    sorted.sort_by_key(|(tag, _)| *tag);

    for (tag, table) in &sorted {
        let offset_u32 = u32::try_from(offset).map_err(|_| invalid("table offset overflow"))?;
        let len_u32 = u32::try_from(table.len()).map_err(|_| invalid("table length overflow"))?;
        bytes.extend_from_slice(tag);
        bytes.extend_from_slice(&checksum(table).to_be_bytes());
        bytes.extend_from_slice(&offset_u32.to_be_bytes());
        bytes.extend_from_slice(&len_u32.to_be_bytes());
        offset = offset
            .checked_add(table.len().next_multiple_of(4))
            .ok_or_else(|| invalid("table offset overflow"))?;
    }

    for (_, table) in &sorted {
        bytes.extend_from_slice(table);
        bytes.resize(bytes.len().next_multiple_of(4), 0);
    }

    Ok(bytes)
}

fn checksum(table: &[u8]) -> u32 {
    table.chunks(4).fold(0_u32, |sum, word| {
        let mut padded = [0; 4];

        padded[..word.len()].copy_from_slice(word);
        sum.wrapping_add(u32::from_be_bytes(padded))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;

    const BITMAP: &[u8] = include_bytes!("../tests/data/Bitmap.ttf");

    /// The tables of `font`, read with ttf-parser.
    fn tables_of(font: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
        let face = ttf_parser::RawFace::parse(font, 0).unwrap();

        face.table_records
            .into_iter()
            .map(|record| {
                let tag = record.tag.to_bytes();
                let table = face.table(record.tag).unwrap().to_vec();

                (tag, table)
            })
            .collect()
    }

    /// Bitmap.ttf with a second strike of 64 to the em, whose pictures are those of the first and a picture of
    /// `.notdef` of 4000 bytes; as the face 1 of a collection.
    fn two_strikes() -> Vec<u8> {
        let mut tables = tables_of(BITMAP);
        let (_, sbix) = tables.iter().find(|(tag, _)| *tag == SBIX).unwrap();
        let glyphs = usize::from(
            ttf_parser::Face::parse(BITMAP, 0)
                .unwrap()
                .number_of_glyphs(),
        );
        let first = u32_at(sbix, 8).unwrap() as usize;
        let strike = &sbix[first..];
        let places: Vec<u32> = (0..=glyphs)
            .map(|i| u32_at(strike, 4 + 4 * i).unwrap())
            .collect();
        let pictures = &strike[places[0] as usize..places[glyphs] as usize];
        let mut big = Vec::new();

        big.extend_from_slice(&64_u16.to_be_bytes());
        big.extend_from_slice(&72_u16.to_be_bytes());

        let start = 4 + 4 * (glyphs as u32 + 1);
        let notdef = 4000;

        big.extend_from_slice(&start.to_be_bytes());

        for place in &places[1..] {
            big.extend_from_slice(&(start + notdef + place - places[0]).to_be_bytes());
        }

        big.extend(std::iter::repeat_n(0, notdef as usize));
        big.extend_from_slice(pictures);

        let mut table = Vec::new();
        let second = 16 + strike.len();

        table.extend_from_slice(&sbix[..4]);
        table.extend_from_slice(&2_u32.to_be_bytes());
        table.extend_from_slice(&16_u32.to_be_bytes());
        table.extend_from_slice(&(second as u32).to_be_bytes());
        table.extend_from_slice(strike);
        table.extend_from_slice(&big);

        for (tag, bytes) in &mut tables {
            if *tag == SBIX {
                *bytes = table.clone();
            }
        }

        collection(0x0001_0000, &tables, 1).unwrap()
    }

    fn picture_size(font: Vec<u8>) -> u16 {
        let face = ttf_parser::Face::parse(&font, 1).unwrap();
        let glyph = face.glyph_index('\u{1F600}').unwrap();

        face.glyph_raster_image(glyph, u16::MAX)
            .unwrap()
            .pixels_per_em
    }

    fn written(name: &str, font: &[u8]) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("elg-font-file-{name}-{}.ttc", std::process::id()));

        std::fs::write(&path, font).unwrap();

        path
    }

    #[test]
    fn a_face_of_pictures_over_the_budget_is_read_with_the_largest_strike_that_fits() {
        let font = two_strikes();
        let path = written("strikes", &font);

        let whole = read_font_file(&path, 1, u64::MAX).unwrap();
        let smaller = read_font_file(&path, 1, 3000).unwrap();

        std::fs::remove_file(&path).unwrap();

        assert_eq!(whole, font);
        assert_eq!(picture_size(whole), 64);
        assert!(
            smaller.len() < font.len() - 4000,
            "{} of {}",
            smaller.len(),
            font.len()
        );
        assert_eq!(picture_size(smaller.clone()), 16);

        // It is the font it was, with its picture.
        let mut library = FontLibrary::new();
        let description = FontDescription {
            family: "Bitmap".into(),
            weight: Weight::REGULAR,
            italic: false,
        };
        let id = library.register(smaller, 1, description).unwrap();
        let glyph = library.shape(id, "\u{1F600}", 16.0).unwrap().glyphs[0].glyph;
        let picture = library.bitmap_glyph(id, glyph).expect("it has a picture");

        assert_eq!((picture.width, picture.height), (16, 8));
    }

    #[test]
    fn a_file_that_is_not_a_font_is_refused_and_not_read_past_its_end() {
        let path = written("broken", b"ttcf\0\x01\0\0\xff\xff\xff\xff\0\0\0\x0c");

        let read = smaller_face(&mut File::open(&path).unwrap(), 16, 3, 0);

        std::fs::remove_file(&path).unwrap();

        assert!(read.is_err());
    }
}
