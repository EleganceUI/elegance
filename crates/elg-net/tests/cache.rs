//! What a response is worth later, and the files that keep it.

use elg_net::{
    CacheEntry, CacheHeaders, HttpCache, forbids_storing, format_http_date, make_cache_entry,
    parse_http_date, refresh_cache_entry, unix_now,
};
use std::path::PathBuf;

/// Sun, 06 Nov 1994 08:49:37 GMT.
const NOV6: i64 = 784_111_777;
const URL: &str = "https://example.com/a.png";

fn headers(set: impl FnOnce(&mut CacheHeaders)) -> CacheHeaders {
    let mut headers = CacheHeaders::default();

    set(&mut headers);

    headers
}

fn entry(headers: CacheHeaders) -> Option<CacheEntry> {
    make_cache_entry(URL, 200, "", &headers, vec![1, 2, 3], NOV6)
}

/// A directory that goes with the test.
struct Temporary(PathBuf);

impl Temporary {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("elg-cache-test-{name}-{}", std::process::id()));

        let _ = std::fs::remove_dir_all(&path);

        Self(path)
    }

    fn files(&self) -> usize {
        fn count(path: &std::path::Path) -> usize {
            std::fs::read_dir(path).map_or(0, |entries| {
                entries
                    .flatten()
                    .map(|entry| {
                        if entry.path().is_dir() {
                            count(&entry.path())
                        } else {
                            usize::from(!entry.path().to_string_lossy().ends_with(".tmp"))
                        }
                    })
                    .sum()
            })
        }

        count(&self.0)
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn http_dates_are_read_in_their_three_forms_and_written_in_one() {
    assert_eq!(parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT"), Some(NOV6));
    assert_eq!(
        parse_http_date("Sunday, 06-Nov-94 08:49:37 GMT"),
        Some(NOV6)
    );
    assert_eq!(parse_http_date("Sun Nov  6 08:49:37 1994"), Some(NOV6));
    assert_eq!(parse_http_date("0"), None);
    assert_eq!(parse_http_date("Sun, 31 Feb 1994 08:49:37 GMT"), None);
    assert_eq!(format_http_date(NOV6), "Sun, 06 Nov 1994 08:49:37 GMT");

    let later = NOV6 + 400 * 86_400 + 5;

    assert_eq!(parse_http_date(&format_http_date(later)), Some(later));
}

#[test]
fn freshness_comes_from_max_age_expires_or_a_tenth_of_the_age_of_the_content() {
    let fresh = entry(headers(|h| h.cache_control = "max-age=60".into())).unwrap();

    assert!(fresh.fresh(NOV6 + 59));
    assert!(!fresh.fresh(NOV6 + 60));

    // Already as old as it may be, with nothing to ask the server with: never used.
    assert!(
        entry(headers(|h| {
            h.cache_control = "max-age=60".into();
            h.age = "60".into();
        }))
        .is_none()
    );
    assert!(entry(headers(|h| h.age = "99999999999999999999".into())).is_none());

    let huge_age = entry(headers(|h| {
        h.cache_control = "max-age=60".into();
        h.age = "9223372036854775807".into();
        h.etag = "e".into();
    }))
    .unwrap();

    assert!(!huge_age.fresh(NOV6 + 1));

    let aged = entry(headers(|h| {
        h.cache_control = "max-age=60".into();
        h.age = "30".into();
        h.etag = "e".into();
    }))
    .unwrap();

    assert!(!aged.fresh(NOV6 + 30));

    let expiring = entry(headers(|h| {
        h.expires = "Sun, 06 Nov 1994 08:59:37 GMT".into();
        h.date = "Sun, 06 Nov 1994 08:49:37 GMT".into();
    }))
    .unwrap();

    assert_eq!(expiring.lifetime, 600);
    assert!(entry(headers(|h| h.expires = "0".into())).is_none());

    let modified = entry(headers(|h| {
        h.date = "Sun, 06 Nov 1994 08:49:37 GMT".into();
        h.last_modified = "Sun, 06 Nov 1994 07:49:37 GMT".into();
    }))
    .unwrap();

    assert_eq!(modified.lifetime, 360);
    assert!(modified.revalidates());

    assert!(
        entry(headers(|h| {
            h.cache_control = "no-store".into();
            h.etag = "e".into();
        }))
        .is_none()
    );
    assert!(
        entry(headers(|h| {
            h.cache_control = "max-age=60".into();
            h.vary = "*".into();
        }))
        .is_none()
    );
    assert!(entry(CacheHeaders::default()).is_none());

    let revalidated = entry(headers(|h| {
        h.cache_control = "no-cache".into();
        h.etag = "e".into();
    }))
    .unwrap();

    assert!(!revalidated.fresh(NOV6));
    assert!(!revalidated.usable_stale());
}

#[test]
fn a_304_updates_the_stored_fields_it_carries_and_age_and_date_are_its_own() {
    let mut stored = entry(headers(|h| {
        h.cache_control = "max-age=600".into();
        h.date = "Sun, 06 Nov 1994 08:49:37 GMT".into();
        h.etag = "e".into();
        h.last_modified = "Sat, 05 Nov 1994 08:49:37 GMT".into();
    }))
    .unwrap();

    refresh_cache_entry(
        &mut stored,
        &headers(|h| h.date = "Sun, 06 Nov 1994 09:49:37 GMT".into()),
        NOV6 + 3600,
    );

    assert_eq!(stored.headers.cache_control, "max-age=600");
    assert_eq!(stored.headers.etag, "e");
    assert!(stored.fresh(NOV6 + 3600 + 599));
    assert!(!stored.fresh(NOV6 + 3600 + 600));

    refresh_cache_entry(
        &mut stored,
        &headers(|h| {
            h.cache_control = "no-cache".into();
            h.etag = "f".into();
        }),
        NOV6 + 4000,
    );

    assert!(stored.no_cache && !stored.fresh(NOV6 + 4000));
    assert_eq!(stored.headers.etag, "f");
    assert_eq!(stored.body, [1, 2, 3]);

    // Without Age the stored one goes; without Date it is dated by when the 304 came.
    let mut aged = entry(headers(|h| {
        h.cache_control = "max-age=600".into();
        h.age = "3000".into();
        h.etag = "a".into();
    }))
    .unwrap();

    assert!(!aged.fresh(NOV6));

    refresh_cache_entry(&mut aged, &headers(|h| h.etag = "a".into()), NOV6 + 10);

    assert!(aged.headers.age.is_empty());
    assert!(aged.fresh(NOV6 + 10 + 599) && !aged.fresh(NOV6 + 10 + 600));
    assert_eq!(aged.headers.date, format_http_date(NOV6 + 10));
}

#[test]
fn what_forbids_storing_and_what_is_made_of_a_redirect() {
    assert!(forbids_storing(&headers(
        |h| h.cache_control = "max-age=60, no-store".into()
    )));
    assert!(!forbids_storing(&headers(
        |h| h.cache_control = "no-cache".into()
    )));
    assert!(forbids_storing(&headers(
        |h| h.vary = "Accept-Encoding, *".into()
    )));
    assert!(!forbids_storing(&headers(
        |h| h.vary = "Accept, Accept-Encoding".into()
    )));

    let redirect = |status, set: &dyn Fn(&mut CacheHeaders), location: &str| {
        make_cache_entry(
            "https://example.com/latest",
            status,
            location,
            &headers(|h| set(h)),
            Vec::new(),
            NOV6,
        )
    };
    let temporary = redirect(302, &|h| h.cache_control = "max-age=60".into(), "/v2.png").unwrap();

    assert!(temporary.redirect() && temporary.location == "/v2.png");
    assert!(temporary.fresh(NOV6 + 59) && !temporary.fresh(NOV6 + 60));
    assert!(redirect(302, &|_| {}, "/v2.png").is_none());
    assert!(
        redirect(
            307,
            &|h| h.last_modified = "Sun, 06 Nov 1994 07:49:37 GMT".into(),
            "/x"
        )
        .is_none()
    );

    for status in [301, 308] {
        let permanent = redirect(status, &|_| {}, "/v2.png").unwrap();

        assert!(permanent.permanent && permanent.fresh(NOV6 + 100 * 365 * 24 * 3600));
    }

    assert!(
        !redirect(301, &|h| h.cache_control = "max-age=10".into(), "/x")
            .unwrap()
            .fresh(NOV6 + 10)
    );
    assert!(
        !redirect(308, &|h| h.cache_control = "no-cache".into(), "/x")
            .unwrap()
            .fresh(NOV6)
    );
    assert!(redirect(301, &|h| h.cache_control = "no-store".into(), "/x").is_none());
    assert!(redirect(301, &|_| {}, "").is_none());
    assert!(
        make_cache_entry(
            URL,
            404,
            "",
            &headers(|h| h.cache_control = "max-age=60".into()),
            vec![],
            NOV6
        )
        .is_none()
    );
}

#[test]
fn cache_files_keep_a_response_and_older_or_damaged_ones_are_a_miss_and_go() {
    let directory = Temporary::new("files");
    let cache = HttpCache::new(&directory.0, 1 << 20);
    let now = unix_now();
    let redirect = make_cache_entry(
        "https://example.com/latest",
        308,
        "https://example.com/v2.png",
        &headers(|h| {
            h.cache_control = "public".into();
            h.etag = "r".into();
        }),
        vec![],
        now,
    )
    .unwrap();
    let image = make_cache_entry(
        URL,
        200,
        "",
        &headers(|h| {
            h.cache_control = "max-age=600".into();
            h.age = "5".into();
            h.etag = "i".into();
            h.vary = "Accept".into();
        }),
        vec![4, 5, 6],
        now,
    )
    .unwrap();

    cache.store(&redirect, cache.generation());
    cache.store(&image, cache.generation());

    let found = cache.find("https://example.com/latest").unwrap();

    assert!(found.status == 308 && found.permanent && found.headers.etag == "r");
    assert_eq!(found.location, "https://example.com/v2.png");

    let found = cache.find(URL).unwrap();

    assert_eq!(found.initial_age, 5);
    assert!(found.fresh(now + 594) && !found.fresh(now + 595));
    assert_eq!(found.body, [4, 5, 6]);
    assert_eq!(found.headers.vary, "Accept");

    // Another version of the format, one that is short, and one that is not a cache file.
    let path = directory
        .0
        .join(&elg_net::sha256_hex(URL.as_bytes())[..2])
        .join(elg_net::sha256_hex(URL.as_bytes()));

    for damage in ["version", "short", "garbage"] {
        cache.store(&image, cache.generation());

        let mut data = std::fs::read(&path).unwrap();

        match damage {
            "version" => data[9] = b'2',
            "short" => {
                data.pop();
            }
            _ => data = b"not a cache file".to_vec(),
        }

        std::fs::write(&path, data).unwrap();

        assert!(cache.find(URL).is_none(), "{damage}");
        assert!(!path.exists(), "{damage}");
    }

    cache.remove("https://example.com/latest");

    assert!(cache.find("https://example.com/latest").is_none());
    assert_eq!(directory.files(), 0);
}

#[test]
fn the_cache_keeps_to_its_limit_and_clears_only_its_own_files() {
    let directory = Temporary::new("limit");

    std::fs::create_dir_all(directory.0.join("ab")).unwrap();
    std::fs::write(directory.0.join("ab/notes.txt"), "mine").unwrap();
    std::fs::write(directory.0.join("keep.txt"), "mine").unwrap();

    let cache = HttpCache::new(&directory.0, 16 * 1024);
    let now = unix_now();
    let make = |name: &str| {
        make_cache_entry(
            &format!("https://example.com/{name}.png"),
            200,
            "",
            &headers(|h| h.cache_control = "max-age=600".into()),
            vec![7; 1500],
            now,
        )
        .unwrap()
    };

    for i in 0..12 {
        cache.store(&make(&i.to_string()), cache.generation());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    assert!(
        cache.find("https://example.com/0.png").is_none(),
        "the oldest went"
    );
    assert!(cache.find("https://example.com/11.png").is_some());

    let before = cache.generation();

    cache.clear();
    cache.store(&make("late"), before);

    assert!(cache.find("https://example.com/11.png").is_none());
    assert!(
        cache.find("https://example.com/late.png").is_none(),
        "what was on its way is dropped"
    );
    assert!(directory.0.join("ab/notes.txt").exists() && directory.0.join("keep.txt").exists());

    cache.retire();
    cache.store(&make("later"), cache.generation());

    assert!(cache.find("https://example.com/later.png").is_none());
}

#[test]
fn values_that_would_break_the_lines_of_a_file_are_not_written() {
    assert!(
        entry(headers(|h| {
            h.cache_control = "max-age=600".into();
            h.etag = "\"e\"\r\nlifetime 999999999".into();
        }))
        .is_none()
    );
    assert!(
        entry(headers(|h| {
            h.cache_control = "max-age=600".into();
            h.etag = "a\0b".into();
        }))
        .is_none()
    );

    let mut stored = entry(headers(|h| {
        h.cache_control = "max-age=600".into();
        h.etag = "\"e\"".into();
    }))
    .unwrap();

    refresh_cache_entry(
        &mut stored,
        &headers(|h| h.etag = "\"f\"\nlifetime 9".into()),
        NOV6 + 1,
    );

    assert_eq!(stored.headers.etag, "\"e\"");
}

#[test]
fn extreme_dates_do_not_overflow_and_backward_clock_does_not_keep_zero_max_age_fresh() {
    assert_eq!(
        parse_http_date("Sun, 06 Nov 999999999999999 08:49:37 GMT"),
        None
    );
    assert_eq!(parse_http_date("Sun, 06 Nov 12345 08:49:37 GMT"), None);
    assert_eq!(parse_http_date("Sun, 06 Nov 0000 08:49:37 GMT"), None);

    let zero = entry(headers(|h| {
        h.cache_control = "max-age=0".into();
        h.etag = "\"e\"".into();
    }))
    .unwrap();

    assert!(!zero.fresh(NOV6));
    assert!(!zero.fresh(NOV6 - 60));
}
