//! Platform history seam: URL synchronization for the router across Desktop, Web, and tests.
//!
//! All browser History API (`pushState`, `replaceState`, `popstate`, `window.location`) code lives
//! inside `crate::web::browser::history` on `wasm32`; Desktop and headless tests run on
//! [`MemoryHistory`].

use std::cell::RefCell;
use std::rc::Rc;

/// How URLs are represented in the browser address bar on the Web and formatted for external links.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryMode {
    /// Clean URL paths (for example `/channels/general?q=hi#top`), optionally rooted under
    /// `base_path` (for example `"/app"`).
    Path { base_path: String },
    /// Hash-based URLs (`#/channels/general?q=hi`) for static hosts without SPA fallback.
    Hash,
}

impl Default for HistoryMode {
    fn default() -> Self {
        Self::Path {
            base_path: String::new(),
        }
    }
}

impl HistoryMode {
    /// Clean path mode rooted at `/`.
    pub fn path() -> Self {
        Self::default()
    }

    /// Clean path mode rooted under `base_path` (normalized to a leading `/` with no trailing `/`,
    /// or empty when rooted at `/`).
    pub fn with_base_path(base_path: impl Into<String>) -> Self {
        Self::Path {
            base_path: normalize_base_path(&base_path.into()),
        }
    }

    /// Hash mode (`#/...`).
    pub fn hash() -> Self {
        Self::Hash
    }

    /// Converts an application-relative URL (such as `/settings?tab=1`) into the external URL
    /// written to the browser address bar or exposed on links.
    pub fn to_external(&self, app_url: &str) -> String {
        let normalized = normalize_app_url(app_url);

        match self {
            Self::Path { base_path } => {
                let base = normalize_base_path(base_path);

                if base.is_empty() {
                    normalized
                } else {
                    format!("{base}{normalized}")
                }
            }
            Self::Hash => format!("#{normalized}"),
        }
    }

    /// Converts browser `location.pathname`, `location.search`, and `location.hash` into an
    /// application-relative URL always starting with `/`.
    pub fn from_external(&self, pathname: &str, search: &str, hash: &str) -> String {
        match self {
            Self::Path { base_path } => {
                let base = normalize_base_path(base_path);
                let stripped = strip_base_path(pathname, &base);
                let mut combined = normalize_app_url(stripped);

                if !search.is_empty() {
                    if !search.starts_with('?') {
                        combined.push('?');
                    }
                    combined.push_str(search);
                }

                if !hash.is_empty() && hash != "#" {
                    if !hash.starts_with('#') {
                        combined.push('#');
                    }
                    combined.push_str(hash);
                }

                combined
            }
            Self::Hash => {
                let raw = hash.strip_prefix('#').unwrap_or(hash);

                if raw.is_empty() {
                    "/".to_owned()
                } else {
                    normalize_app_url(raw)
                }
            }
        }
    }
}

/// Normalizes a base path to either empty (for root `/`) or `"/segment/..."` with no trailing `/`.
pub fn normalize_base_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('/');

    if trimmed.is_empty() {
        String::new()
    } else {
        format!("/{trimmed}")
    }
}

/// Ensures an application-relative URL starts with `/`.
pub fn normalize_app_url(raw: &str) -> String {
    let trimmed = raw.trim();

    if trimmed.is_empty() {
        "/".to_owned()
    } else if trimmed.starts_with('/') {
        trimmed.to_owned()
    } else {
        format!("/{trimmed}")
    }
}

fn strip_base_path<'a>(pathname: &'a str, base: &str) -> &'a str {
    if base.is_empty() {
        return pathname;
    }

    if let Some(rest) = pathname.strip_prefix(base) {
        if rest.is_empty() {
            return "/";
        }

        if rest.starts_with('/') {
            return rest;
        }
    }

    pathname
}

/// Direction of a history transition reported by a [`HistoryBackend`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistoryDirection {
    /// Pushed a new entry or stepped forward in history.
    Forward,
    /// Stepped backward in history.
    Back,
    /// Replaced the current entry in place.
    #[default]
    Replace,
}

/// An external history navigation (for example browser Back/Forward `popstate` or an OS deep link).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEvent {
    pub url: String,
    pub direction: HistoryDirection,
}

/// Callback invoked when external history state changes.
pub type HistoryListener = Rc<dyn Fn(HistoryEvent)>;

/// RAII subscription returned by [`HistoryBackend::subscribe`]. Dropping it unsubscribes.
pub struct HistorySubscription {
    unsubscribe: Option<Box<dyn FnOnce()>>,
}

impl HistorySubscription {
    pub fn new(unsubscribe: impl FnOnce() + 'static) -> Self {
        Self {
            unsubscribe: Some(Box::new(unsubscribe)),
        }
    }

    /// A no-op subscription that holds nothing.
    pub fn empty() -> Self {
        Self { unsubscribe: None }
    }
}

impl Drop for HistorySubscription {
    fn drop(&mut self) {
        if let Some(unsubscribe) = self.unsubscribe.take() {
            unsubscribe();
        }
    }
}

/// Platform history backend consumed by the UI router.
pub trait HistoryBackend {
    /// Returns the current application-relative URL (always starting with `/`).
    fn current(&self) -> String;

    /// Pushes a new entry onto the history stack, discarding any forward entries.
    fn push(&self, url: &str);

    /// Replaces the current entry in place without adding a history step.
    fn replace(&self, url: &str);

    /// Steps backward one entry if possible. Returns `true` if a step occurred or was initiated.
    fn back(&self) -> bool;

    /// Steps forward one entry if possible. Returns `true` if a step occurred or was initiated.
    fn forward(&self) -> bool;

    /// Whether stepping backward is currently possible.
    fn can_go_back(&self) -> bool;

    /// Whether stepping forward is currently possible.
    fn can_go_forward(&self) -> bool;

    /// The place of the current entry among those of the history, which is higher the later the entry is. `None` where
    /// the backend does not know; the router counts the steps it hears of then.
    fn position(&self) -> Option<usize> {
        None
    }

    /// Returns the URL that [`back`](Self::back) would navigate to if known synchronously.
    fn peek_back(&self) -> Option<String> {
        None
    }

    /// Returns the URL that [`forward`](Self::forward) would navigate to if known synchronously.
    fn peek_forward(&self) -> Option<String> {
        None
    }

    /// Formats an application-relative URL into its external URL (including `base_path` or `#`
    /// prefix in hash mode) for links, accessibility metadata, and opening in a new tab.
    fn external_url(&self, app_url: &str) -> String {
        normalize_app_url(app_url)
    }

    /// Subscribes to external history events (such as browser `popstate` / `hashchange` or
    /// deep links). Dropping the returned [`HistorySubscription`] unsubscribes.
    fn subscribe(&self, listener: HistoryListener) -> HistorySubscription;
}

struct MemoryHistoryState {
    entries: Vec<String>,
    index: usize,
    mode: HistoryMode,
    listeners: Vec<(u64, HistoryListener)>,
    next_id: u64,
}

/// In-memory [`HistoryBackend`] used on Desktop and in headless unit/integration tests.
#[derive(Clone)]
pub struct MemoryHistory {
    state: Rc<RefCell<MemoryHistoryState>>,
}

impl std::fmt::Debug for MemoryHistory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.state.borrow();

        f.debug_struct("MemoryHistory")
            .field("entries", &state.entries)
            .field("index", &state.index)
            .field("mode", &state.mode)
            .finish()
    }
}

impl MemoryHistory {
    /// Creates an in-memory history seeded with `initial_url` in [`HistoryMode::Path`] mode.
    pub fn new(initial_url: impl Into<String>) -> Self {
        Self::with_mode(initial_url, HistoryMode::default())
    }

    /// Creates an in-memory history seeded with `initial_url` and `mode`.
    pub fn with_mode(initial_url: impl Into<String>, mode: HistoryMode) -> Self {
        let initial = normalize_app_url(&initial_url.into());

        Self {
            state: Rc::new(RefCell::new(MemoryHistoryState {
                entries: vec![initial],
                index: 0,
                mode,
                listeners: Vec::new(),
                next_id: 1,
            })),
        }
    }

    /// Returns a snapshot of all entries currently in the history stack.
    pub fn entries(&self) -> Vec<String> {
        self.state.borrow().entries.clone()
    }

    /// Returns the index of the active entry within [`entries`](Self::entries).
    pub fn index(&self) -> usize {
        self.state.borrow().index
    }

    /// Returns the active [`HistoryMode`].
    pub fn mode(&self) -> HistoryMode {
        self.state.borrow().mode.clone()
    }

    /// Simulates an external navigation (such as browser `popstate` or an OS deep link) and
    /// notifies all active subscribers.
    pub fn simulate_external(&self, url: impl Into<String>, direction: HistoryDirection) {
        let url = normalize_app_url(&url.into());

        {
            let mut state = self.state.borrow_mut();

            match direction {
                HistoryDirection::Forward => {
                    let next = state.index + 1;
                    state.entries.truncate(next);
                    state.entries.push(url.clone());
                    state.index = next;
                }
                HistoryDirection::Back => {
                    if state.index > 0 {
                        state.index -= 1;
                        let index = state.index;
                        state.entries[index] = url.clone();
                    } else {
                        state.entries[0] = url.clone();
                    }
                }
                HistoryDirection::Replace => {
                    let index = state.index;
                    state.entries[index] = url.clone();
                }
            }
        }

        self.notify(HistoryEvent { url, direction });
    }

    fn notify(&self, event: HistoryEvent) {
        let listeners: Vec<HistoryListener> = self
            .state
            .borrow()
            .listeners
            .iter()
            .map(|(_, listener)| listener.clone())
            .collect();

        for listener in listeners {
            listener(event.clone());
        }
    }
}

impl Default for MemoryHistory {
    fn default() -> Self {
        Self::new("/")
    }
}

impl HistoryBackend for MemoryHistory {
    fn current(&self) -> String {
        let state = self.state.borrow();

        state
            .entries
            .get(state.index)
            .cloned()
            .unwrap_or_else(|| "/".to_owned())
    }

    fn push(&self, url: &str) {
        let url = normalize_app_url(url);
        let mut state = self.state.borrow_mut();
        let next = state.index + 1;

        state.entries.truncate(next);
        state.entries.push(url);
        state.index = next;
    }

    fn replace(&self, url: &str) {
        let url = normalize_app_url(url);
        let mut state = self.state.borrow_mut();
        let index = state.index;

        if let Some(slot) = state.entries.get_mut(index) {
            *slot = url;
        }
    }

    fn back(&self) -> bool {
        let event = {
            let mut state = self.state.borrow_mut();

            if state.index == 0 {
                return false;
            }

            state.index -= 1;

            HistoryEvent {
                url: state.entries[state.index].clone(),
                direction: HistoryDirection::Back,
            }
        };

        self.notify(event);

        true
    }

    fn forward(&self) -> bool {
        let event = {
            let mut state = self.state.borrow_mut();

            if state.index + 1 >= state.entries.len() {
                return false;
            }

            state.index += 1;

            HistoryEvent {
                url: state.entries[state.index].clone(),
                direction: HistoryDirection::Forward,
            }
        };

        self.notify(event);

        true
    }

    fn can_go_back(&self) -> bool {
        self.state.borrow().index > 0
    }

    fn can_go_forward(&self) -> bool {
        let state = self.state.borrow();

        state.index + 1 < state.entries.len()
    }

    fn position(&self) -> Option<usize> {
        Some(self.index())
    }

    fn peek_back(&self) -> Option<String> {
        let state = self.state.borrow();

        state
            .index
            .checked_sub(1)
            .and_then(|idx| state.entries.get(idx).cloned())
    }

    fn peek_forward(&self) -> Option<String> {
        let state = self.state.borrow();

        state.entries.get(state.index + 1).cloned()
    }

    fn external_url(&self, app_url: &str) -> String {
        self.state.borrow().mode.to_external(app_url)
    }

    fn subscribe(&self, listener: HistoryListener) -> HistorySubscription {
        let id = {
            let mut state = self.state.borrow_mut();
            let id = state.next_id;

            state.next_id += 1;
            state.listeners.push((id, listener));

            id
        };

        let weak = Rc::downgrade(&self.state);

        HistorySubscription::new(move || {
            if let Some(state) = weak.upgrade() {
                state
                    .borrow_mut()
                    .listeners
                    .retain(|(entry_id, _)| *entry_id != id);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_mode_path_and_base_path_round_trip_cleanly() {
        let root = HistoryMode::path();
        assert_eq!(
            root.to_external("/channels/general?q=hi#top"),
            "/channels/general?q=hi#top"
        );
        assert_eq!(
            root.from_external("/channels/general", "?q=hi", "#top"),
            "/channels/general?q=hi#top"
        );

        let sub = HistoryMode::with_base_path("/app/");
        assert_eq!(sub.to_external("/"), "/app/");
        assert_eq!(sub.to_external("/settings?tab=2"), "/app/settings?tab=2");
        assert_eq!(sub.from_external("/app", "", ""), "/");
        assert_eq!(sub.from_external("/app/", "", ""), "/");
        assert_eq!(
            sub.from_external("/app/settings", "?tab=2", "#security"),
            "/settings?tab=2#security"
        );
        // Must not strip a partial segment match like `/application`.
        assert_eq!(sub.from_external("/application", "", ""), "/application");
    }

    #[test]
    fn history_mode_hash_formats_and_parses_hash_routes() {
        let hash = HistoryMode::hash();

        assert_eq!(hash.to_external("/"), "#/");
        assert_eq!(
            hash.to_external("/users/42?sort=asc"),
            "#/users/42?sort=asc"
        );
        assert_eq!(hash.from_external("/index.html", "", ""), "/");
        assert_eq!(
            hash.from_external("/index.html", "", "#/users/42?sort=asc"),
            "/users/42?sort=asc"
        );
        assert_eq!(hash.from_external("/", "", "#settings"), "/settings");
    }

    #[test]
    fn memory_history_tracks_stack_truncation_and_notifications() {
        let history = MemoryHistory::new("/home");
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        let sub = history.subscribe(Rc::new(move |event| sink.borrow_mut().push(event)));

        assert_eq!(history.current(), "/home");
        assert!(!history.can_go_back());
        assert!(!history.can_go_forward());

        history.push("/settings");
        history.push("/settings/profile");

        assert_eq!(history.current(), "/settings/profile");
        assert!(history.can_go_back());
        assert!(!history.can_go_forward());
        assert_eq!(history.peek_back().as_deref(), Some("/settings"));

        assert!(history.back());
        assert_eq!(history.current(), "/settings");
        assert!(history.can_go_back());
        assert!(history.can_go_forward());
        assert_eq!(history.peek_forward().as_deref(), Some("/settings/profile"));

        // Pushing after going back truncates forward entries.
        history.push("/billing");
        assert_eq!(history.entries(), vec!["/home", "/settings", "/billing"]);
        assert!(!history.can_go_forward());

        // Replace modifies the current entry without adding a step.
        history.replace("/billing?plan=pro");
        assert_eq!(
            history.entries(),
            vec!["/home", "/settings", "/billing?plan=pro"]
        );

        assert!(history.back());
        assert!(history.forward());
        assert_eq!(events.borrow().len(), 3);
        assert_eq!(events.borrow()[0].direction, HistoryDirection::Back);
        assert_eq!(events.borrow()[1].direction, HistoryDirection::Back);
        assert_eq!(events.borrow()[2].direction, HistoryDirection::Forward);

        // Dropping subscription stops notifications.
        drop(sub);
        assert!(history.back());
        assert_eq!(events.borrow().len(), 3);
    }
}
