//! Fetching over HTTP: a request on a thread of its own, with limits on what it reads, redirects
//! that it follows itself, a time it may take, and a way to cancel it.

mod cache;
mod sha256;

pub use cache::{
    CacheEntry, CacheHeaders, HttpCache, forbids_storing, format_http_date, is_redirect_status,
    make_cache_entry, parse_http_date, refresh_cache_entry, unix_now,
};
pub use sha256::sha256_hex;

use elg_core::Error;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// What a request may read and how long it may take.
#[derive(Debug, Clone, PartialEq)]
pub struct FetchOptions {
    /// The most that the header section of a response may be.
    pub max_header_bytes: usize,
    /// The most that the body of a response may be.
    pub max_body_bytes: u64,
    /// The most redirects that are followed.
    pub max_redirects: u32,
    /// How long the request takes at most, with its redirects.
    pub timeout: Duration,
}

impl Default for FetchOptions {
    fn default() -> Self {
        Self {
            max_header_bytes: 64 * 1024,
            max_body_bytes: 64 << 20,
            max_redirects: 5,
            timeout: Duration::from_secs(30),
        }
    }
}

/// What a request got: the status is a success, and these are the body and where it came from.
#[derive(Debug, Clone)]
pub struct Response {
    pub body: Vec<u8>,
    /// The URL that returned it, after the redirects.
    pub url: String,
}

/// Fetches `url` and waits for it, on the calling thread.
pub fn fetch_blocking(url: &str, options: &FetchOptions) -> Result<Response, Error> {
    let deadline = Instant::now() + options.timeout;
    let mut current = url.to_owned();

    for _ in 0..=options.max_redirects {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or_else(|| Error::platform("the request took longer than its time limit"))?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .max_response_header_size(options.max_header_bytes)
            .timeout_global(Some(remaining))
            .build()
            .into();
        let mut response = agent.get(&current).call().map_err(describe)?;
        let status = response.status().as_u16();

        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let location = response
                .headers()
                .get("location")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
                .ok_or_else(|| Error::resource("a redirect has no place to go to"))?;

            current = resolve(&current, &location)?;

            continue;
        }

        if !(200..300).contains(&status) {
            return Err(Error::platform(format!("the server answered {status}")));
        }

        let body = response
            .body_mut()
            .with_config()
            .limit(options.max_body_bytes)
            .read_to_vec()
            .map_err(describe)?;

        return Ok(Response { body, url: current });
    }

    Err(Error::resource(format!(
        "the request was redirected more than {} times",
        options.max_redirects
    )))
}

/// Where a `Location` points, from the URL that gave it.
fn resolve(base: &str, location: &str) -> Result<String, Error> {
    if location.contains("://") {
        return Ok(location.to_owned());
    }

    let scheme_end = base
        .find("://")
        .ok_or_else(|| Error::resource("the URL has no scheme"))?
        + 3;
    let origin_end = base[scheme_end..]
        .find('/')
        .map_or(base.len(), |at| scheme_end + at);

    if let Some(rest) = location.strip_prefix("//") {
        return Ok(format!("{}//{rest}", &base[..scheme_end - 2]));
    }

    if location.starts_with('/') {
        return Ok(format!("{}{location}", &base[..origin_end]));
    }

    // Relative to the directory of the URL.
    let path_end = base[origin_end..]
        .find(['?', '#'])
        .map_or(base.len(), |at| origin_end + at);
    let directory_end = base[origin_end..path_end]
        .rfind('/')
        .map_or(origin_end, |at| origin_end + at);

    Ok(format!("{}/{location}", &base[..directory_end]))
}

fn describe(error: ureq::Error) -> Error {
    match error {
        ureq::Error::LargeResponseHeader(..) => {
            Error::resource("the response's header section is larger than 64 KiB")
        }
        ureq::Error::BodyExceedsLimit(limit) => Error::resource(format!(
            "the response's body is larger than the limit of {limit} bytes"
        )),
        ureq::Error::Timeout(..) => Error::platform("the request took longer than its time limit"),
        other => Error::platform(other.to_string()),
    }
}

const WAITING: u8 = 0;
const CANCELLED: u8 = 1;
const STARTED: u8 = 2;

/// A request that is going on, which can be cancelled.
#[derive(Clone)]
pub struct FetchTask {
    state: Arc<AtomicU8>,
}

impl FetchTask {
    /// Once this returns, the completion that was given is not started. One that has started is not
    /// waited for.
    pub fn cancel(&self) {
        let _ =
            self.state
                .compare_exchange(WAITING, CANCELLED, Ordering::AcqRel, Ordering::Acquire);
    }

    /// Whether the completion was cancelled before it started.
    pub fn is_cancelled(&self) -> bool {
        self.state.load(Ordering::Acquire) == CANCELLED
    }
}

type Job = Box<dyn FnOnce() + Send>;

/// A few threads run requests, so that a slow one does not hold up the others.
fn threads() -> &'static Mutex<Sender<Job>> {
    static QUEUE: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();

    QUEUE.get_or_init(|| {
        let (sender, receiver) = channel::<Job>();
        let receiver = Arc::new(Mutex::new(receiver));

        for index in 0..4 {
            let receiver = receiver.clone();

            let _ = std::thread::Builder::new()
                .name(format!("elg-fetch-{index}"))
                .spawn(move || {
                    while let Some(job) = receiver.lock().ok().and_then(|queue| queue.recv().ok()) {
                        job();
                    }
                });
        }

        Mutex::new(sender)
    })
}

/// Fetches `url` on a thread of its own and calls `done`, on that thread, with what came, unless
/// the task was cancelled before it began.
pub fn fetch(
    url: &str,
    options: FetchOptions,
    done: impl FnOnce(Result<Response, Error>) + Send + 'static,
) -> FetchTask {
    let state = Arc::new(AtomicU8::new(WAITING));
    let task = FetchTask {
        state: state.clone(),
    };
    let url = url.to_owned();
    let job: Job = Box::new(move || {
        if state.load(Ordering::Acquire) == CANCELLED {
            return;
        }

        let result = fetch_blocking(&url, &options);

        // Cancelled while it went on: nothing is told. Otherwise it has started, and cancel no
        // longer stops it.
        if state
            .compare_exchange(WAITING, STARTED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            done(result);
        }
    });

    if let Ok(sender) = threads().lock() {
        let _ = sender.send(job);
    }

    task
}
