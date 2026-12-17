//! Fetching over HTTP: a request on a thread of its own, with limits on what it reads, redirects
//! that it follows itself, a time it may take, and a way to cancel it.
//!
//! On the web there are no threads to wait on and no `ureq`: a request is the `fetch` of the
//! browser, run as a task of the page (`web`). The browser follows redirects and keeps its own cache,
//! so on the web `max_redirects`, `max_header_bytes` and `cache` of the options are not used; the
//! limit of the body and the time are.

// What only the requests of other systems use is not used when they are not made.
#![cfg_attr(target_arch = "wasm32", allow(dead_code, unused_imports))]

mod cache;
mod sha256;
#[cfg(target_arch = "wasm32")]
mod web;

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
#[derive(Clone)]
pub struct FetchOptions {
    /// The most that the header section of a response may be.
    pub max_header_bytes: usize,
    /// The most that the body of a response may be.
    pub max_body_bytes: u64,
    /// The most redirects that are followed.
    pub max_redirects: u32,
    /// How long the request takes at most, with its redirects.
    pub timeout: Duration,
    /// Where responses are kept, if they are.
    pub cache: Option<Arc<HttpCache>>,
}

impl Default for FetchOptions {
    fn default() -> Self {
        Self {
            max_header_bytes: 64 * 1024,
            max_body_bytes: 64 << 20,
            max_redirects: 5,
            timeout: Duration::from_secs(30),
            cache: None,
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

/// What one request to a server got.
struct Reply {
    status: u32,
    location: String,
    cache: CacheHeaders,
    body: Vec<u8>,
}

/// What the stored copy lets the server be asked: whether it is still good.
struct Validators {
    etag: String,
    last_modified: String,
}

/// What a request says on the web, where none is made yet.
fn unavailable() -> Error {
    Error::platform("the web build cannot make requests yet: the fetch of the browser is not used")
}

/// All the fields of a name, joined as one.
#[cfg(not(target_arch = "wasm32"))]
fn joined(response: &ureq::http::Response<ureq::Body>, name: &str) -> String {
    response
        .headers()
        .get_all(name)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(not(target_arch = "wasm32"))]
fn first(response: &ureq::http::Response<ureq::Body>, name: &str) -> String {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned()
}

/// What the page fetched before the program started, for `url` as the program would ask for it: on the
/// web the page may have it (a font that the first frame needs), and gives it once; None everywhere else,
/// and for what it did not fetch or could not.
pub fn take_early(url: &str) -> Option<Vec<u8>> {
    #[cfg(target_arch = "wasm32")]
    return web::take_early(url);

    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = url;

        None
    }
}

/// One request, without redirects. On the web it is not made.
#[cfg(target_arch = "wasm32")]
fn attempt(
    _url: &str,
    _options: &FetchOptions,
    _remaining: Duration,
    _validators: Option<&Validators>,
) -> Result<Reply, Error> {
    Err(unavailable())
}

/// One request, without redirects. The body is read for a success.
#[cfg(not(target_arch = "wasm32"))]
fn attempt(
    url: &str,
    options: &FetchOptions,
    remaining: Duration,
    validators: Option<&Validators>,
) -> Result<Reply, Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .max_response_header_size(options.max_header_bytes)
        .timeout_global(Some(remaining))
        .build()
        .into();
    let mut request = agent.get(url);

    if let Some(validators) = validators {
        if !validators.etag.is_empty() {
            request = request.header("If-None-Match", &validators.etag);
        }

        if !validators.last_modified.is_empty() {
            request = request.header("If-Modified-Since", &validators.last_modified);
        }
    }

    let mut response = request.call().map_err(describe)?;
    let status = u32::from(response.status().as_u16());
    let cache = CacheHeaders {
        cache_control: joined(&response, "cache-control"),
        expires: first(&response, "expires"),
        date: first(&response, "date"),
        age: first(&response, "age"),
        etag: first(&response, "etag"),
        last_modified: first(&response, "last-modified"),
        vary: joined(&response, "vary"),
    };
    let location = first(&response, "location");
    let body = if (200..300).contains(&status) {
        response
            .body_mut()
            .with_config()
            .limit(options.max_body_bytes)
            .read_to_vec()
            .map_err(describe)?
    } else {
        Vec::new()
    };

    Ok(Reply {
        status,
        location,
        cache,
        body,
    })
}

/// Fetches `url` and waits for it, on the calling thread.
///
/// With a cache, what is fresh in it is used with no request, what is stale and can be asked about
/// is asked with its validators, and a server that cannot be reached is answered by a stale copy
/// unless the server said not to. A redirect is kept under the URL that returned it and the
/// response under the URL that returned that.
pub fn fetch_blocking(url: &str, options: &FetchOptions) -> Result<Response, Error> {
    // `Instant::now` panics on the web, and nothing is made there to wait for.
    if cfg!(target_arch = "wasm32") {
        return Err(unavailable());
    }

    let deadline = Instant::now() + options.timeout;
    let mut current = url.to_owned();
    let generation = options.cache.as_ref().map_or(0, |cache| cache.generation());
    let keep = |entry: CacheEntry| {
        if let Some(cache) = &options.cache {
            cache.store(&entry, generation);
        }
    };

    for _ in 0..=options.max_redirects {
        let key = current.clone();
        let cached = options.cache.as_ref().and_then(|cache| cache.find(&key));
        let location;

        if let Some(entry) = cached.as_ref().filter(|entry| entry.fresh(unix_now())) {
            if !entry.redirect() {
                return Ok(Response {
                    body: entry.body.clone(),
                    url: key,
                });
            }

            location = entry.location.clone();
        } else {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .filter(|left| !left.is_zero())
                .ok_or_else(|| Error::platform("the request took longer than its time limit"))?;
            let validators = cached
                .as_ref()
                .filter(|entry| entry.revalidates())
                .map(|entry| Validators {
                    etag: entry.headers.etag.clone(),
                    last_modified: entry.headers.last_modified.clone(),
                });

            match attempt(&current, options, remaining, validators.as_ref()) {
                Err(error) => {
                    // No answer at all: what is stored is better than nothing, unless the server
                    // said otherwise.
                    let Some(entry) = cached.filter(CacheEntry::usable_stale) else {
                        return Err(error);
                    };

                    if !entry.redirect() {
                        return Ok(Response {
                            body: entry.body,
                            url: key,
                        });
                    }

                    location = entry.location;
                }
                Ok(reply) if reply.status == 304 && validators.is_some() => {
                    let mut entry = cached.expect("it was asked about");

                    if forbids_storing(&reply.cache) {
                        // It answers this once, and is not kept.
                        if let Some(cache) = &options.cache {
                            cache.remove(&key);
                        }
                    } else {
                        refresh_cache_entry(&mut entry, &reply.cache, unix_now());
                        keep(entry.clone());
                    }

                    if !entry.redirect() {
                        return Ok(Response {
                            body: entry.body,
                            url: key,
                        });
                    }

                    location = entry.location;
                }
                Ok(reply) if is_redirect_status(reply.status) && !reply.location.is_empty() => {
                    if let Some(entry) = make_cache_entry(
                        &key,
                        reply.status,
                        &reply.location,
                        &reply.cache,
                        Vec::new(),
                        unix_now(),
                    ) {
                        keep(entry);
                    }

                    location = reply.location;
                }
                Ok(reply) if !(200..300).contains(&reply.status) => {
                    return Err(Error::platform(format!(
                        "the server answered {}",
                        reply.status
                    )));
                }
                Ok(reply) => {
                    let entry = (reply.status == 200)
                        .then(|| {
                            make_cache_entry(
                                &key,
                                200,
                                "",
                                &reply.cache,
                                reply.body.clone(),
                                unix_now(),
                            )
                        })
                        .flatten();

                    match entry {
                        Some(entry) => keep(entry),
                        // What is stored is of an older response that this one replaced.
                        None if cached.is_some() => {
                            if let Some(cache) = &options.cache {
                                cache.remove(&key);
                            }
                        }
                        None => {}
                    }

                    return Ok(Response {
                        body: reply.body,
                        url: key,
                    });
                }
            }
        }

        current = resolve(&current, &location)?;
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

#[cfg(not(target_arch = "wasm32"))]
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
#[cfg(not(target_arch = "wasm32"))]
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
    // The web has no threads to run it on: the request is a task of the page.
    #[cfg(target_arch = "wasm32")]
    web::start(url, options, state, done);

    #[cfg(not(target_arch = "wasm32"))]
    start(url, options, state, done);

    task
}

#[cfg(not(target_arch = "wasm32"))]
fn start(
    url: &str,
    options: FetchOptions,
    state: Arc<AtomicU8>,
    done: impl FnOnce(Result<Response, Error>) + Send + 'static,
) {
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
}
