//! Lightweight, panic-free URL path, query, and hash parser/formatter.
//!
//! Designed for untrusted inputs (browser locations, OS deep links, user-entered URLs): all
//! bounds are checked, invalid percent-escapes are handled safely, NUL bytes are stripped, and
//! path dot-segments (`..`, `.`) are normalized without ever panicking.

use std::fmt;
use std::str::FromStr;

/// Maximum input URL length accepted by [`UrlPath::parse`] (bytes).
pub const MAX_URL_LENGTH: usize = 8192;
/// Maximum number of path segments retained by [`UrlPath::parse`].
pub const MAX_PATH_SEGMENTS: usize = 128;
/// Maximum number of query key-value pairs retained by [`UrlPath::parse`].
pub const MAX_QUERY_PARAMS: usize = 128;

/// What a query parameter is set to: one value (`"date"`), several (`["ui", "gpu"]` or a `Vec`), or one that there may
/// not be (an `Option`), where `None` removes the parameter.
pub trait IntoQueryValues {
    fn into_query_values(self) -> Vec<String>;
}

impl IntoQueryValues for &str {
    fn into_query_values(self) -> Vec<String> {
        vec![self.to_owned()]
    }
}

impl IntoQueryValues for &String {
    fn into_query_values(self) -> Vec<String> {
        vec![self.clone()]
    }
}

impl IntoQueryValues for String {
    fn into_query_values(self) -> Vec<String> {
        vec![self]
    }
}

impl IntoQueryValues for Option<String> {
    fn into_query_values(self) -> Vec<String> {
        self.into_iter().collect()
    }
}

impl<S: Into<String>> IntoQueryValues for Vec<S> {
    fn into_query_values(self) -> Vec<String> {
        self.into_iter().map(Into::into).collect()
    }
}

impl<S: Into<String>, const N: usize> IntoQueryValues for [S; N] {
    fn into_query_values(self) -> Vec<String> {
        self.into_iter().map(Into::into).collect()
    }
}

/// A parsed, normalized application URL consisting of decoded path segments, multi-valued query
/// parameters, and an optional hash fragment.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct UrlPath {
    segments: Vec<String>,
    query: Vec<(String, String)>,
    hash: Option<String>,
}

#[crate::dot_helpers]
impl UrlPath {
    /// The root URL (`/`).
    pub fn root() -> Self {
        Self::default()
    }

    /// Creates a [`UrlPath`] from already-decoded parts.
    pub fn new(segments: Vec<String>, query: Vec<(String, String)>, hash: Option<String>) -> Self {
        Self {
            segments,
            query,
            hash: hash.filter(|h| !h.is_empty()),
        }
    }

    /// Creates a [`UrlPath`] from decoded path segments with empty query and no hash.
    pub fn from_segments<I, S>(segments: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            segments: segments
                .into_iter()
                .map(Into::into)
                .filter(|s| !s.is_empty())
                .collect(),
            query: Vec::new(),
            hash: None,
        }
    }

    /// Parses any URL or path string without panicking.
    ///
    /// Accepts:
    /// - Relative or rooted paths: `/channels/rust/general?q=hi&tag=a&tag=b#msg-1`
    /// - HTTP(S) URLs: `https://example.com/channels/rust?q=hi` (strips scheme and authority)
    /// - Custom-scheme deep links: `myapp://channels/rust` or `myapp:///channels/rust`
    /// - Malformed or truncated inputs: invalid `%` sequences are preserved safely, NUL bytes are
    ///   removed, and `.` / `..` segments are normalized.
    pub fn parse(input: &str) -> Self {
        let trimmed = input.trim();

        if trimmed.is_empty() {
            return Self::root();
        }

        // Enforce an upper bound on untrusted input while respecting UTF-8 char boundaries.
        let bounded = if trimmed.len() > MAX_URL_LENGTH {
            let end = trimmed.floor_char_boundary(MAX_URL_LENGTH);
            &trimmed[..end]
        } else {
            trimmed
        };

        let after_scheme = strip_scheme_and_authority(bounded);

        let (before_hash, raw_hash) = match after_scheme.split_once('#') {
            Some((before, hash)) => (before, Some(hash)),
            None => (after_scheme, None),
        };

        let (raw_path, raw_query) = match before_hash.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (before_hash, None),
        };

        let mut segments = Vec::new();

        for raw_segment in raw_path.split('/') {
            if raw_segment.is_empty() || raw_segment == "." {
                continue;
            }

            if raw_segment == ".." {
                segments.pop();
                continue;
            }

            if segments.len() >= MAX_PATH_SEGMENTS {
                break;
            }

            let decoded = sanitize_component(percent_decode(raw_segment, false));

            if decoded == "." {
                continue;
            }

            if decoded == ".." {
                segments.pop();
                continue;
            }

            if !decoded.is_empty() {
                segments.push(decoded);
            }
        }

        let mut query = Vec::new();

        if let Some(raw_query) = raw_query {
            for pair in raw_query.split('&') {
                if pair.is_empty() {
                    continue;
                }

                if query.len() >= MAX_QUERY_PARAMS {
                    break;
                }

                let (raw_key, raw_value) = match pair.split_once('=') {
                    Some((key, value)) => (key, value),
                    None => (pair, ""),
                };

                let key = sanitize_component(percent_decode(raw_key, true));

                if key.is_empty() {
                    continue;
                }

                let value = sanitize_component(percent_decode(raw_value, true));
                query.push((key, value));
            }
        }

        let hash = raw_hash
            .map(|raw| sanitize_component(percent_decode(raw, false)))
            .filter(|decoded| !decoded.is_empty());

        Self {
            segments,
            query,
            hash,
        }
    }

    /// Decoded path segments (empty slice for root `/`).
    pub fn segments(&self) -> &[String] {
        &self.segments
    }

    /// Canonical percent-encoded path portion (for example `/channels/general`, or `/` for root).
    pub fn path(&self) -> String {
        if self.segments.is_empty() {
            return "/".to_owned();
        }

        let mut out = String::new();

        for segment in &self.segments {
            out.push('/');
            percent_encode_into(segment, &mut out, false);
        }

        out
    }

    /// All decoded query parameters in order, preserving repeated keys.
    pub fn query_pairs(&self) -> &[(String, String)] {
        &self.query
    }

    /// First value for query parameter `key`, if present.
    pub fn query(&self, key: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// All values for query parameter `key` in order (for repeated params like `?tag=a&tag=b`).
    pub fn query_all(&self, key: &str) -> Vec<&str> {
        self.query
            .iter()
            .filter(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    /// Whether query parameter `key` is present.
    pub fn has_query(&self, key: &str) -> bool {
        self.query.iter().any(|(k, _)| k == key)
    }

    /// Decoded hash fragment (without the leading `#`), if present.
    pub fn hash(&self) -> Option<&str> {
        self.hash.as_deref()
    }

    /// Whether `self` and `other` have identical path segments (ignoring query and hash).
    pub fn same_path(&self, other: &Self) -> bool {
        self.segments == other.segments
    }

    /// Whether this URL is at `target`: it has the same path, and what `target` names of the query and the hash.
    /// What else this URL has does not count.
    pub fn matches(&self, target: &Self) -> bool {
        let has = |pair: &(String, String)| self.query.contains(pair);

        self.same_path(target)
            && target.query.iter().all(has)
            && (target.hash.is_none() || self.hash == target.hash)
    }

    /// Whether the path of this URL is that of `section` with more after it.
    pub fn is_below(&self, section: &Self) -> bool {
        self.segments.len() > section.segments.len() && self.segments.starts_with(&section.segments)
    }

    /// Whether this URL is at `section` ([`matches`](Self::matches)) or [below](Self::is_below) it.
    pub fn is_within(&self, section: &Self) -> bool {
        self.is_below(section) || self.matches(section)
    }

    /// Returns a copy with `key` set to `values`: one, several, or none, which removes it. They take the place of what
    /// `key` was set to before.
    pub fn with_query(mut self, key: impl Into<String>, values: impl IntoQueryValues) -> Self {
        let key = key.into();
        let place = self.query.iter().position(|(k, _)| k == &key);

        self.query.retain(|(k, _)| k != &key);

        // Nothing before the first of them was removed.
        let place = place.unwrap_or(self.query.len());
        let values = values.into_query_values().into_iter();

        self.query
            .splice(place..place, values.map(|value| (key.clone(), value)));

        self
    }

    /// Returns a copy with an additional `(key, value)` query parameter appended (preserving any
    /// existing entries with the same `key`).
    pub fn append_query(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.query.push((key.into(), value.into()));

        self
    }

    /// Returns a copy with all occurrences of `key` removed from the query string.
    pub fn without_query(mut self, key: &str) -> Self {
        self.query.retain(|(k, _)| k != key);

        self
    }

    /// Returns a copy with the hash fragment set (or cleared when `None` or empty).
    pub fn with_hash(mut self, hash: Option<String>) -> Self {
        self.hash = hash.filter(|h| !h.is_empty());

        self
    }

    /// Appends a decoded path segment in place.
    pub fn push_segment(&mut self, segment: impl Into<String>) {
        let segment = segment.into();

        if !segment.is_empty() {
            self.segments.push(segment);
        }
    }

    /// Appends a `(key, value)` query pair in place.
    pub fn push_query_pair(&mut self, key: impl Into<String>, value: impl Into<String>) {
        let key = key.into();

        if !key.is_empty() {
            self.query.push((key, value.into()));
        }
    }

    /// Sets or clears the hash fragment in place.
    pub fn set_hash(&mut self, hash: Option<String>) {
        self.hash = hash.filter(|h| !h.is_empty());
    }

    /// Creates a sub-path by stripping the first `prefix_len` path segments while retaining the
    /// query parameters and hash fragment (used by `#[nest]` + `#[child]` route matching).
    pub fn strip_prefix_segments(&self, prefix_len: usize) -> Self {
        let rest = if prefix_len <= self.segments.len() {
            self.segments[prefix_len..].to_vec()
        } else {
            Vec::new()
        };

        Self {
            segments: rest,
            query: self.query.clone(),
            hash: self.hash.clone(),
        }
    }
}

impl fmt::Display for UrlPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.path())?;

        if !self.query.is_empty() {
            f.write_str("?")?;

            for (index, (key, value)) in self.query.iter().enumerate() {
                if index > 0 {
                    f.write_str("&")?;
                }

                let mut encoded_key = String::new();
                percent_encode_into(key, &mut encoded_key, true);
                f.write_str(&encoded_key)?;

                if !value.is_empty() {
                    let mut encoded_val = String::new();
                    percent_encode_into(value, &mut encoded_val, true);
                    f.write_str("=")?;
                    f.write_str(&encoded_val)?;
                }
            }
        }

        if let Some(hash) = &self.hash
            && !hash.is_empty()
        {
            let mut encoded_hash = String::new();
            percent_encode_into(hash, &mut encoded_hash, false);
            f.write_str("#")?;
            f.write_str(&encoded_hash)?;
        }

        Ok(())
    }
}

impl From<&str> for UrlPath {
    fn from(value: &str) -> Self {
        Self::parse(value)
    }
}

impl From<String> for UrlPath {
    fn from(value: String) -> Self {
        Self::parse(&value)
    }
}

impl FromStr for UrlPath {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self::parse(s))
    }
}

/// Strips `scheme://authority` from full URLs (`https://host/a/b`) and `scheme://` from custom
/// app deep links (`myapp://channels/123` -> `channels/123`, `myapp:///channels/123` -> `/channels/123`).
fn strip_scheme_and_authority(input: &str) -> &str {
    let Some(colon) = input.find("://") else {
        return input;
    };

    let scheme = &input[..colon];
    let valid_scheme = !scheme.is_empty()
        && scheme.bytes().enumerate().all(|(i, b)| {
            b.is_ascii_alphabetic()
                || (i > 0 && (b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.')))
        });

    if !valid_scheme {
        return input;
    }

    let rest = &input[colon + 3..];

    if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") {
        // Strip authority (`host[:port]`) up to the first `/`, `?`, or `#`.
        match rest.find(['/', '?', '#']) {
            Some(pos) => &rest[pos..],
            None => "/",
        }
    } else {
        // Custom deep-link scheme (for example `myapp://channels/123` or `myapp:///channels/123`).
        rest
    }
}

fn sanitize_component(mut text: String) -> String {
    if text.contains('\0') {
        text = text.replace('\0', "");
    }

    text
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Percent-decodes `input`, optionally treating `+` as space (for query strings).
/// Invalid `%` sequences are kept verbatim and invalid UTF-8 sequences are replaced lossily.
pub(crate) fn percent_decode(input: &str, plus_as_space: bool) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;

    while i < bytes.len() {
        match bytes[i] {
            b'+' if plus_as_space => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_value(bytes[i + 1]), hex_value(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }

    String::from_utf8(out)
        .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned())
}

fn percent_encode_into(input: &str, out: &mut String, query_mode: bool) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";

    for byte in input.bytes() {
        let unreserved = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');

        if unreserved {
            out.push(byte as char);
        } else if query_mode && byte == b' ' {
            out.push('+');
        } else {
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0F) as usize] as char);
        }
    }
}
