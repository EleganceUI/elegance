//! Cookies as a browser writes them: what `document.cookie` takes for one and gives for all.

use super::{Cookie, Expiry, SameSite};
use std::fmt::Write;
use std::time::{SystemTime, UNIX_EPOCH};

/// The last second of the year 9999, which is the last that the date of a cookie can say.
const LAST_SECOND: u64 = 253_402_300_799;
const DAY: u64 = 24 * 60 * 60;

/// Writes `cookie` as `document.cookie` and `Set-Cookie` take it. It was checked to hold nothing that they would take
/// for something else.
pub fn cookie_to_header(cookie: &Cookie) -> String {
    let mut text = format!(
        "{}={}; Path={}",
        cookie.name,
        encode(&cookie.value),
        cookie.path
    );

    if let Some(domain) = &cookie.domain {
        let _ = write!(text, "; Domain={domain}");
    }

    match cookie.expiry {
        Expiry::Session => {}
        Expiry::After(age) => {
            let _ = write!(text, "; Max-Age={}", age.as_secs());
        }
        Expiry::At(time) => {
            let _ = write!(text, "; Expires={}", http_date(time));
        }
    }

    text.push_str(match cookie.same_site {
        SameSite::Strict => "; SameSite=Strict",
        SameSite::Lax => "; SameSite=Lax",
        SameSite::None => "; SameSite=None",
    });

    if cookie.secure {
        text.push_str("; Secure");
    }

    if cookie.partitioned {
        text.push_str("; Partitioned");
    }

    text
}

/// Reads the names and values that `document.cookie` gives (`a=1; b=2`), in its order. A cookie without a name, which
/// a server can set, has an empty one.
pub fn cookies_from_header(text: &str) -> Vec<(String, String)> {
    text.split(';')
        .map(str::trim)
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or(("", pair));

            (name.to_owned(), decode(value))
        })
        .collect()
}

/// Whether a cookie of the path `cookie` is one of the page at the path `page` (RFC 6265, 5.1.4).
pub fn is_sent_to(cookie: &str, page: &str) -> bool {
    page.strip_prefix(cookie)
        .is_some_and(|rest| rest.is_empty() || cookie.ends_with('/') || rest.starts_with('/'))
}

/// Percent-encodes what the value of a cookie cannot hold (RFC 6265, `cookie-octet`), and the percent sign.
pub(super) fn encode(value: &str) -> String {
    let mut text = String::with_capacity(value.len());

    for byte in value.bytes() {
        if byte.is_ascii_graphic() && !b"\",;\\%".contains(&byte) {
            text.push(char::from(byte));
        } else {
            let _ = write!(text, "%{byte:02X}");
        }
    }

    text
}

/// Reads what [`encode`] wrote. The value of a server that encodes nothing stays as it is where it has no percent sign
/// with two digits, and where these make no text.
fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut plain = Vec::with_capacity(bytes.len());
    let mut at = 0;

    while at < bytes.len() {
        let digit = |offset: usize| {
            bytes
                .get(at + offset)
                .and_then(|byte| char::from(*byte).to_digit(16))
        };

        match (bytes[at], digit(1), digit(2)) {
            (b'%', Some(high), Some(low)) => {
                plain.push((high * 16 + low) as u8);
                at += 3;
            }
            (byte, ..) => {
                plain.push(byte);
                at += 1;
            }
        }
    }

    String::from_utf8(plain).unwrap_or_else(|_| value.to_owned())
}

/// The date as HTTP writes it: `Sun, 06 Nov 1994 08:49:37 GMT`. One before 1970 is 1970, which is as much in the past.
fn http_date(time: SystemTime) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];

    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
        .min(LAST_SECOND);
    let (days, rest) = (seconds / DAY, seconds % DAY);
    let (year, month, day) = civil(days);

    format!(
        "{}, {day:02} {} {year} {:02}:{:02}:{:02} GMT",
        DAYS[(days % 7) as usize],
        MONTHS[month],
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// The year, the month from 0 and the day of the month, of a day counted from the first of 1970.
fn civil(mut days: u64) -> (u64, usize, u64) {
    let leap = |year: u64| {
        (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
    };
    let mut year = 1970;

    loop {
        let length = if leap(year) { 366 } else { 365 };

        if days < length {
            break;
        }

        days -= length;
        year += 1;
    }

    let february = if leap(year) { 29 } else { 28 };
    let mut month = 0;

    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < length {
            break;
        }

        days -= length;
        month += 1;
    }

    (year, month, days + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn every_attribute_is_written() {
        let plain = Cookie::new("theme", "dark");
        let full = Cookie::new("__Secure-id", "1")
            .max_age(Duration::from_millis(60_500))
            .path("/app")
            .domain("example.com")
            .same_site(SameSite::None)
            .secure(true)
            .partitioned(true);
        let dated = plain.clone().expires(at(784_111_777));

        assert_eq!(cookie_to_header(&plain), "theme=dark; Path=/; SameSite=Lax");
        assert_eq!(
            cookie_to_header(&full),
            "__Secure-id=1; Path=/app; Domain=example.com; Max-Age=60; SameSite=None; Secure; Partitioned"
        );
        assert_eq!(
            cookie_to_header(&dated),
            "theme=dark; Path=/; Expires=Sun, 06 Nov 1994 08:49:37 GMT; SameSite=Lax"
        );
    }

    #[test]
    fn dates_are_right_at_the_ends_of_years_and_in_leap_years() {
        assert_eq!(http_date(at(0)), "Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(http_date(at(951_782_400)), "Tue, 29 Feb 2000 00:00:00 GMT");
        assert_eq!(
            http_date(at(1_735_689_599)),
            "Tue, 31 Dec 2024 23:59:59 GMT"
        );
        assert_eq!(
            http_date(at(4_107_542_400)),
            "Mon, 01 Mar 2100 00:00:00 GMT"
        );
        assert_eq!(
            http_date(at(LAST_SECOND + 5)),
            "Fri, 31 Dec 9999 23:59:59 GMT"
        );
        assert_eq!(
            http_date(UNIX_EPOCH - Duration::from_secs(1)),
            "Thu, 01 Jan 1970 00:00:00 GMT"
        );
    }

    #[test]
    fn a_value_is_read_back_as_it_was_and_adds_no_attribute() {
        for value in [
            "",
            "dark",
            "a; Secure",
            "a=b,c",
            "100% \"ü\"\\ 🙂\r\n",
            "%41",
        ] {
            let written = cookie_to_header(&Cookie::new("a", value));
            let (pair, attributes) = written.split_once("; ").unwrap();

            assert_eq!(attributes, "Path=/; SameSite=Lax", "{value:?}");
            assert_eq!(
                cookies_from_header(pair),
                [("a".to_owned(), value.to_owned())]
            );
        }
    }

    #[test]
    fn the_cookies_of_a_server_are_read_as_it_wrote_them() {
        let read = cookies_from_header("a=1;b=x=y;  c=\"q\" ; =d; e; f=100%; g=%ff");
        let pairs: Vec<(&str, &str)> = read
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();

        assert_eq!(
            pairs,
            [
                ("a", "1"),
                ("b", "x=y"),
                ("c", "\"q\""),
                ("", "d"),
                ("", "e"),
                ("f", "100%"),
                ("g", "%ff"),
            ]
        );
        assert!(cookies_from_header("").is_empty());
    }

    #[test]
    fn a_cookie_is_one_of_the_pages_under_its_path() {
        for (cookie, page) in [
            ("/", "/"),
            ("/", "/a/b"),
            ("/a", "/a"),
            ("/a", "/a/b"),
            ("/a/", "/a/b"),
        ] {
            assert!(is_sent_to(cookie, page), "{cookie} {page}");
        }

        for (cookie, page) in [("/a", "/"), ("/a", "/ab"), ("/a/", "/a"), ("/b", "/a/b")] {
            assert!(!is_sent_to(cookie, page), "{cookie} {page}");
        }
    }
}
