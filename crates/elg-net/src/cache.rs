//! The HTTP cache: what a response is worth later, by the rules of RFC 9111, and the files it is
//! kept in on disk.

use crate::sha256::sha256_hex;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// The first line of a cache file, which names the version of the format.
const MAGIC: &str = "ELGCACHE 3";
/// What is taken for how long a response with no lifetime may be used, at most, if it says when it
/// was last modified: a day.
const HEURISTIC_CAP: i64 = 24 * 60 * 60;
/// The most that a number of seconds counts for: 2^31.
const MAX_DELTA_SECONDS: i64 = 1 << 31;
/// A time received after this is of a file that is damaged.
const MAX_RECEIVED: i64 = 1 << 40;

/// The header fields that freshness is worked out from, as the server sent them: those that may
/// occur more than once are joined with `, `.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheHeaders {
    pub cache_control: String,
    pub expires: String,
    pub date: String,
    pub age: String,
    pub etag: String,
    pub last_modified: String,
    pub vary: String,
}

/// A response that was kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEntry {
    /// The URL that returned it.
    pub url: String,
    /// 200, or the status of a redirect.
    pub status: u32,
    /// Where a redirect goes, as the server wrote it.
    pub location: String,
    pub headers: CacheHeaders,
    /// When it arrived, in Unix seconds.
    pub received: i64,
    /// What is worked out from the header fields and `received`:
    pub initial_age: i64,
    pub lifetime: i64,
    /// A 301 or 308 with no lifetime of its own: it is fresh until it is evicted.
    pub permanent: bool,
    pub no_cache: bool,
    pub must_revalidate: bool,
    /// The body of a 200.
    pub body: Vec<u8>,
}

pub fn is_redirect_status(status: u32) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

impl CacheEntry {
    pub fn redirect(&self) -> bool {
        self.status != 200
    }

    /// Whether it may be used as it is at `now`.
    pub fn fresh(&self, now: i64) -> bool {
        let resident = now.saturating_sub(self.received).max(0);
        !self.no_cache
            && (self.permanent || self.initial_age.saturating_add(resident) < self.lifetime)
    }

    /// Whether the server can be asked if it is still good.
    pub fn revalidates(&self) -> bool {
        !self.headers.etag.is_empty() || !self.headers.last_modified.is_empty()
    }

    /// Whether, with no server to ask, a stale copy is better than none: unless the server said
    /// otherwise.
    pub fn usable_stale(&self) -> bool {
        !self.no_cache && !self.must_revalidate
    }
}

/// Seconds since the epoch.
pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

#[derive(Default)]
struct Directives {
    no_store: bool,
    no_cache: bool,
    must_revalidate: bool,
    max_age: Option<i64>,
}

fn parse_cache_control(text: &str) -> Directives {
    let mut directives = Directives::default();

    for part in text.split(',') {
        let part = part.trim();
        let (name, value) = match part.split_once('=') {
            Some((name, value)) => (name.trim(), value.trim().trim_matches('"')),
            None => (part, ""),
        };

        match name.to_ascii_lowercase().as_str() {
            "no-store" => directives.no_store = true,
            "no-cache" => directives.no_cache = true,
            "must-revalidate" | "proxy-revalidate" => directives.must_revalidate = true,
            // One that is not valid makes the response stale.
            "max-age" => directives.max_age = Some(parse_delta_seconds(value).unwrap_or(0)),
            _ => {}
        }
    }

    directives
}

/// A number of seconds: not negative, and no more than 2^31, which a larger one counts for.
fn parse_delta_seconds(text: &str) -> Option<i64> {
    let text = text.trim();

    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    Some(
        text.parse::<i64>()
            .map_or(MAX_DELTA_SECONDS, |value| value.min(MAX_DELTA_SECONDS)),
    )
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// Days from 1970-01-01 to a date of the proleptic Gregorian calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_of_year = (month + 9) % 12;
    let day_of_year = (153 * month_of_year + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;

    era * 146_097 + day_of_era - 719_468
}

/// The date of a number of days since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_part + 2) / 5 + 1;
    let month = if month_part < 10 {
        month_part + 3
    } else {
        month_part - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);

    (year, month, day)
}

fn parse_number(text: &str) -> Option<i64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    text.parse().ok()
}

/// A date in the formats that HTTP has: `Sun, 06 Nov 1994 08:49:37 GMT`, `Sunday, 06-Nov-94
/// 08:49:37 GMT`, and `Sun Nov  6 08:49:37 1994`.
pub fn parse_http_date(text: &str) -> Option<i64> {
    let text = text.trim();

    if text.is_empty() {
        return None;
    }

    let rest = text.split_once(',').map_or(text, |(_, rest)| rest);
    let tokens: Vec<&str> = rest
        .split([' ', '-'])
        .filter(|token| !token.is_empty())
        .collect();
    let (day, month, year, time) = if text.contains(',') {
        if tokens.len() != 5 || tokens[4] != "GMT" {
            return None;
        }

        (tokens[0], tokens[1], tokens[2], tokens[3])
    } else {
        // asctime: weekday, month, day, time, year.
        if tokens.len() != 5 {
            return None;
        }

        (tokens[2], tokens[1], tokens[4], tokens[3])
    };
    let day = parse_number(day)?;
    let month = MONTHS
        .iter()
        .position(|name| name.eq_ignore_ascii_case(month))? as i64
        + 1;
    if year.len() != 4 && year.len() != 2 {
        return None;
    }

    let mut year_number = parse_number(year)?;

    if year.len() == 2 {
        year_number += if year_number < 70 { 2000 } else { 1900 };
    }

    if !(1..=9999).contains(&year_number) {
        return None;
    }

    let time = time.as_bytes();

    if time.len() != 8 || time[2] != b':' || time[5] != b':' {
        return None;
    }

    let field = |from: usize| parse_number(std::str::from_utf8(&time[from..from + 2]).ok()?);
    let (hour, minute, second) = (field(0)?, field(3)?, field(6)?);

    if hour > 23 || minute > 59 || second > 60 || !(1..=31).contains(&day) {
        return None;
    }

    // A day that the month does not have is no date.
    let days = days_from_civil(year_number, month, day);

    if civil_from_days(days) != (year_number, month, day) {
        return None;
    }

    days.checked_mul(86_400)?
        .checked_add(hour * 3600 + minute * 60 + second)
}

/// A time as HTTP writes it: `Sun, 06 Nov 1994 08:49:37 GMT`.
pub fn format_http_date(time: i64) -> String {
    let days = time.div_euclid(86_400);
    let seconds = time.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let weekday = DAYS[(days + 4).rem_euclid(7) as usize];

    format!(
        "{weekday}, {day:02} {} {year:04} {:02}:{:02}:{:02} GMT",
        MONTHS[(month - 1) as usize],
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

/// Works out what a response is worth from its header fields and when it arrived.
fn apply_freshness(entry: &mut CacheEntry) {
    let directives = parse_cache_control(&entry.headers.cache_control);
    let now = entry.received;
    let date = parse_http_date(&entry.headers.date).unwrap_or(now);
    let apparent_age = now.saturating_sub(date).max(0);

    entry.initial_age = apparent_age
        .max(parse_delta_seconds(&entry.headers.age).unwrap_or(0))
        .min(MAX_DELTA_SECONDS);
    entry.permanent = false;

    entry.lifetime = if let Some(max_age) = directives.max_age {
        max_age
    } else if !entry.headers.expires.is_empty() {
        // One that is not a date, such as 0, is already over.
        parse_http_date(&entry.headers.expires)
            .unwrap_or(0)
            .saturating_sub(date)
            .max(0)
    } else if entry.redirect() {
        entry.permanent = matches!(entry.status, 301 | 308);

        0
    } else if let Some(modified) =
        parse_http_date(&entry.headers.last_modified).filter(|m| *m < date)
    {
        // A tenth of the time since it was modified, at most a day.
        (date.saturating_sub(modified) / 10).min(HEURISTIC_CAP)
    } else {
        0
    }
    .min(MAX_DELTA_SECONDS);
    entry.no_cache = directives.no_cache;
    entry.must_revalidate = directives.must_revalidate;
}

/// Whether the response may not be kept: `no-store`, or it varies on everything.
pub fn forbids_storing(headers: &CacheHeaders) -> bool {
    parse_cache_control(&headers.cache_control).no_store
        || headers.vary.split(',').any(|member| member.trim() == "*")
}

/// A value that can be a line of a cache file: no line ends and no NUL.
fn writable(text: &str) -> bool {
    !text.contains(['\r', '\n', '\0'])
}

/// The entry for a response, or none if it is not to be kept: not a 200 or a redirect, no place to
/// go for a redirect, forbidden, a redirect with no lifetime of its own that is not permanent, or
/// something that would never be used.
pub fn make_cache_entry(
    url: &str,
    status: u32,
    location: &str,
    headers: &CacheHeaders,
    body: Vec<u8>,
    now: i64,
) -> Option<CacheEntry> {
    let directives = parse_cache_control(&headers.cache_control);
    let redirect = is_redirect_status(status);

    if (status != 200 && !redirect) || (redirect && location.is_empty()) || forbids_storing(headers)
    {
        return None;
    }

    if redirect
        && directives.max_age.is_none()
        && headers.expires.is_empty()
        && !matches!(status, 301 | 308)
    {
        return None;
    }

    let mut entry = CacheEntry {
        url: url.to_owned(),
        status,
        location: location.to_owned(),
        headers: headers.clone(),
        received: now,
        initial_age: 0,
        lifetime: 0,
        permanent: false,
        no_cache: false,
        must_revalidate: false,
        body: Vec::new(),
    };
    let fields = [
        &entry.url,
        &entry.location,
        &headers.cache_control,
        &headers.expires,
        &headers.date,
        &headers.age,
        &headers.etag,
        &headers.last_modified,
        &headers.vary,
    ];

    if !fields.iter().all(|field| writable(field)) {
        return None;
    }

    apply_freshness(&mut entry);

    if !redirect && !entry.fresh(now) && !entry.revalidates() {
        return None;
    }

    if !redirect {
        entry.body = body;
    }

    Some(entry)
}

/// A 304 validated the entry: the header fields it carries replace those that were kept, and
/// `Age` and `Date` are its own: without `Age` there is none, and without `Date` it is now.
pub fn refresh_cache_entry(entry: &mut CacheEntry, headers: &CacheHeaders, now: i64) {
    fn update(stored: &mut String, value: &str) {
        if !value.is_empty() && writable(value) {
            *stored = value.to_owned();
        }
    }

    update(&mut entry.headers.cache_control, &headers.cache_control);
    update(&mut entry.headers.expires, &headers.expires);
    update(&mut entry.headers.etag, &headers.etag);
    update(&mut entry.headers.last_modified, &headers.last_modified);
    update(&mut entry.headers.vary, &headers.vary);

    entry.headers.age = if writable(&headers.age) {
        headers.age.clone()
    } else {
        String::new()
    };
    entry.headers.date = if !headers.date.is_empty() && writable(&headers.date) {
        headers.date.clone()
    } else {
        format_http_date(now)
    };
    entry.received = now;

    apply_freshness(entry);
}

fn write_entry(entry: &CacheEntry) -> Vec<u8> {
    let headers = &entry.headers;
    let mut out = format!(
        "{MAGIC}\nurl {}\nstatus {}\nlocation {}\nreceived {}\ncache-control {}\nexpires {}\ndate {}\nage {}\netag {}\nlast-modified {}\nvary {}\nsize {}\n\n",
        entry.url,
        entry.status,
        entry.location,
        entry.received,
        headers.cache_control,
        headers.expires,
        headers.date,
        headers.age,
        headers.etag,
        headers.last_modified,
        headers.vary,
        entry.body.len()
    )
    .into_bytes();

    out.extend_from_slice(&entry.body);

    out
}

/// The entry in a cache file, if it is one for `url` that is whole.
fn read_entry(data: &[u8], url: &str) -> Option<CacheEntry> {
    let split = data.windows(2).position(|pair| pair == b"\n\n")?;
    let head = std::str::from_utf8(&data[..split]).ok()?;
    let body = &data[split + 2..];
    let mut lines = head.split('\n');

    if lines.next()? != MAGIC {
        return None;
    }

    let mut fields: HashMap<&str, &str> = HashMap::new();

    for line in lines {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));

        fields.insert(key, value);
    }

    if fields.get("url").copied() != Some(url) {
        return None;
    }

    let number = |key: &str| -> Option<i64> { parse_number(fields.get(key)?) };
    let size = number("size")?;
    let status = number("status")?.min(999) as u32;
    let received = number("received")?;
    let field = |key: &str| fields.get(key).copied().unwrap_or("").to_owned();
    let location = field("location");

    if (status != 200 && !is_redirect_status(status))
        || (is_redirect_status(status) && location.is_empty())
        || received > MAX_RECEIVED
        || body.len() as i64 != size
    {
        return None;
    }

    let mut entry = CacheEntry {
        url: url.to_owned(),
        status,
        location,
        headers: CacheHeaders {
            cache_control: field("cache-control"),
            expires: field("expires"),
            date: field("date"),
            age: field("age"),
            etag: field("etag"),
            last_modified: field("last-modified"),
            vary: field("vary"),
        },
        received,
        initial_age: 0,
        lifetime: 0,
        permanent: false,
        no_cache: false,
        must_revalidate: false,
        body: body.to_vec(),
    };

    apply_freshness(&mut entry);

    Some(entry)
}

struct File {
    size: u64,
    used: SystemTime,
}

struct Files {
    indexed: bool,
    files: HashMap<PathBuf, File>,
    total: u64,
}

/// The responses kept on disk, one file for each URL, no more than a limit in all: what is used
/// least recently goes first. Calls block, so they are made away from threads that must not.
pub struct HttpCache {
    directory: PathBuf,
    limit: u64,
    generation: AtomicU64,
    retired: AtomicBool,
    files: Mutex<Files>,
}

fn is_hex_name(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl HttpCache {
    pub fn new(directory: impl Into<PathBuf>, limit: u64) -> Self {
        Self {
            directory: directory.into(),
            limit,
            generation: AtomicU64::new(0),
            retired: AtomicBool::new(false),
            files: Mutex::new(Files {
                indexed: false,
                files: HashMap::new(),
                total: 0,
            }),
        }
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Changes each time the cache is cleared, so that what was on its way then can be told.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// The cache is replaced by another: this stores nothing more.
    pub fn retire(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.retired.store(true, Ordering::SeqCst);
    }

    fn path_for(&self, url: &str) -> PathBuf {
        let name = sha256_hex(url.as_bytes());

        self.directory.join(&name[..2]).join(name)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Files> {
        self.files
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Learns what is on disk, once.
    fn index(&self, files: &mut Files) {
        if files.indexed {
            return;
        }

        files.indexed = true;

        let Ok(buckets) = fs::read_dir(&self.directory) else {
            return;
        };

        for bucket in buckets.flatten() {
            let name = bucket.file_name().to_string_lossy().into_owned();

            if name.len() != 2 || !bucket.path().is_dir() {
                continue;
            }

            let Ok(entries) = fs::read_dir(bucket.path()) else {
                continue;
            };

            for file in entries.flatten() {
                let file_name = file.file_name().to_string_lossy().into_owned();

                if is_hex_name(&file_name) {
                    if let Ok(meta) = file.metadata() {
                        files.total += meta.len();
                        files.files.insert(
                            file.path(),
                            File {
                                size: meta.len(),
                                used: meta.modified().unwrap_or(UNIX_EPOCH),
                            },
                        );
                    }
                } else if file_name.ends_with(".tmp") {
                    // A write that did not finish.
                    let _ = fs::remove_file(file.path());
                }
            }
        }
    }

    fn discard(files: &mut Files, path: &Path) {
        let _ = fs::remove_file(path);

        if let Some(file) = files.files.remove(path) {
            files.total = files.total.saturating_sub(file.size);
        }
    }

    /// The entry for `url`. A file that is missing, damaged, short or of another format is a miss,
    /// and goes.
    pub fn find(&self, url: &str) -> Option<CacheEntry> {
        {
            let mut files = self.lock();
            self.index(&mut files);
        }

        let path = self.path_for(url);
        let meta = fs::metadata(&path).ok()?;

        // Refuse oversized files before allocating to prevent OOM on corrupted/tampered entries.
        if self.limit == 0 || meta.len() > self.limit {
            let mut files = self.lock();
            Self::discard(&mut files, &path);

            return None;
        }

        let data = fs::read(&path).ok()?;

        match read_entry(&data, url) {
            Some(entry) => {
                // It was used just now (touch disk outside the mutex).
                let now = SystemTime::now();

                if let Ok(file) = fs::File::options().write(true).open(&path) {
                    let _ = file.set_modified(now);
                }

                let mut files = self.lock();

                if let Some(file) = files.files.get_mut(&path) {
                    file.used = now;
                }

                Some(entry)
            }
            None => {
                let mut files = self.lock();
                Self::discard(&mut files, &path);

                None
            }
        }
    }

    /// Whether a body of `bytes` could fit within this cache's single-entry limit.
    pub(crate) fn fits_body(&self, bytes: usize) -> bool {
        self.limit > 0 && (bytes as u64) <= self.limit / 8
    }

    /// Keeps the entry, if the cache was not cleared or replaced since `generation`, and it is not
    /// larger than an eighth of the limit.
    pub fn store(&self, entry: &CacheEntry, generation: u64) {
        static TEMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

        if self.limit == 0
            || self.retired.load(Ordering::SeqCst)
            || generation != self.generation.load(Ordering::SeqCst)
        {
            return;
        }

        let serialized = write_entry(entry);

        if serialized.len() as u64 > self.limit / 8 {
            return;
        }

        // Index before writing the temporary file so startup `.tmp` cleanup never deletes it.
        {
            let mut files = self.lock();
            self.index(&mut files);
        }

        let path = self.path_for(&entry.url);
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("entry");
        let temporary = path.with_file_name(format!("{file_name}.{pid}.{seq}.tmp"));

        // Perform temp-file creation and serialization I/O outside `self.files` mutex.
        let written = path
            .parent()
            .map(fs::create_dir_all)
            .transpose()
            .and_then(|_| {
                fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&temporary)
            })
            .and_then(|mut file| file.write_all(&serialized));

        if written.is_err() {
            let _ = fs::remove_file(&temporary);

            return;
        }

        let mut files = self.lock();

        if self.retired.load(Ordering::SeqCst)
            || generation != self.generation.load(Ordering::SeqCst)
        {
            drop(files);
            let _ = fs::remove_file(&temporary);

            return;
        }

        self.index(&mut files);

        if fs::rename(&temporary, &path).is_err() {
            drop(files);
            let _ = fs::remove_file(&temporary);

            return;
        }

        let size = serialized.len() as u64;

        if let Some(old) = files.files.remove(&path) {
            files.total = files.total.saturating_sub(old.size);
        }

        files.total += size;
        files.files.insert(
            path,
            File {
                size,
                used: SystemTime::now(),
            },
        );

        self.trim(&mut files);
    }

    /// Past the limit, what was used longest ago goes, down to nine tenths of the limit, so that
    /// the next store does not trim again.
    fn trim(&self, files: &mut Files) {
        if files.total <= self.limit {
            return;
        }

        let target = self.limit / 10 * 9;
        let mut by_use: Vec<(PathBuf, SystemTime)> = files
            .files
            .iter()
            .map(|(path, file)| (path.clone(), file.used))
            .collect();

        by_use.sort_by_key(|(_, used)| *used);

        for (path, _) in by_use {
            if files.total <= target {
                break;
            }

            Self::discard(files, &path);
        }
    }

    pub fn remove(&self, url: &str) {
        let mut files = self.lock();

        self.index(&mut files);

        let path = self.path_for(url);

        Self::discard(&mut files, &path);
    }

    /// Removes the files of the cache, and only those. What was on its way is not stored.
    pub fn clear(&self) {
        let mut files = self.lock();

        self.generation.fetch_add(1, Ordering::SeqCst);

        if let Ok(buckets) = fs::read_dir(&self.directory) {
            for bucket in buckets.flatten() {
                if bucket.file_name().len() != 2 || !bucket.path().is_dir() {
                    continue;
                }

                if let Ok(entries) = fs::read_dir(bucket.path()) {
                    for file in entries.flatten() {
                        let name = file.file_name().to_string_lossy().into_owned();
                        let stem = if name.ends_with(".tmp") {
                            name.split('.').next().unwrap_or(&name)
                        } else {
                            name.as_str()
                        };

                        if is_hex_name(stem) {
                            let _ = fs::remove_file(file.path());
                        }
                    }
                }

                // Only succeeds when it is empty.
                let _ = fs::remove_dir(bucket.path());
            }
        }

        files.files.clear();
        files.total = 0;
        files.indexed = true;
    }

    /// Where an app's pictures are kept unless it says otherwise, if the system has such a place.
    pub fn default_directory(app: &str) -> Option<PathBuf> {
        // Reject empty names, separators, `..`, or rooted paths to prevent cache path traversal.
        let mut components = Path::new(app).components();
        match (components.next(), components.next()) {
            (Some(std::path::Component::Normal(_)), None)
                if !app.contains('/') && !app.contains('\\') => {}
            _ => return None,
        }

        let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());

        let os = elg_core::Os::current();

        if os == elg_core::Os::Windows {
            Some(
                PathBuf::from(var("LOCALAPPDATA")?)
                    .join("Elegance")
                    .join(app)
                    .join("Images"),
            )
        } else if os == elg_core::Os::MacOs {
            Some(
                PathBuf::from(var("HOME")?)
                    .join("Library/Caches/Elegance")
                    .join(app)
                    .join("Images"),
            )
        } else {
            let base = var("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .or_else(|| var("HOME").map(|home| PathBuf::from(home).join(".cache")))?;

            Some(base.join("elegance").join(app).join("images"))
        }
    }
}
